//! Applies precompiled, Zoom-byte-free patch templates (see
//! `l6patch prebuilt`, embedded at build time from `templates/`)
//! to a user-uploaded Zoom update package, entirely in memory. Compiles for
//! `wasm32-unknown-unknown` (the browser) and for the host (native tests,
//! which check this crate's output against the native `l6patch` CLI's
//! own output byte-for-byte). No filesystem access, no network, no
//! cross-compilation: every byte this crate needs is either embedded at
//! build time (our own code, verified Zoom-byte-free) or supplied by the
//! caller (the uploaded package).
include!(concat!(env!("OUT_DIR"), "/templates_generated.rs"));

use l6fw::Model;
use patch_core::{
    Delivery, HookEdit, Plan, WASM_PATCHES,
    compose::{self, Continuation, Image, Loader, LoaderHook, UnitHook, compose},
    layout::{Layout, UnitLayout},
    supports_wasm_patch, verify_firmware_for,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use wasm_bindgen::prelude::*;

struct Window {
    payload_offset: usize,
    firmware_address: u32,
    length: usize,
}

struct Unit {
    model: Model,
    base: u32,
    template: Vec<u8>,
    windows: Vec<Window>,
    hooks: Vec<HookEdit>,
    hook_symbols: Vec<String>,
    continuation_slots: Vec<Option<ContinuationSlot>>,
    /// Offset of the payload's identity record from `base`.
    patch_info_offset: u32,
    knob_callback_offset: Option<u32>,
    workspaces: Vec<patch_core::startup::Workspace>,
    layout: UnitLayout,
}

#[derive(Clone)]
struct ContinuationSlot {
    site: String,
    offset: usize,
}

struct LoaderSite {
    address: u32,
    length: usize,
    guard_sha256: String,
    target_offset: u32,
    /// A dynamic dispatch site rather than one of the loader's static hooks.
    dynamic_dispatch: bool,
}

struct LoaderUnit {
    model: Model,
    base: u32,
    resident_limit: u32,
    reserve_end: u32,
    static_patches: Vec<String>,
    template: Vec<u8>,
    windows: Vec<Window>,
    sites: Vec<LoaderSite>,
    patch_info_offset: u32,
    layout: UnitLayout,
}

fn parse_hex(value: &Value) -> Result<u32, String> {
    let text = value.as_str().ok_or("expected a hex string")?;
    u32::from_str_radix(text.trim_start_matches("0x"), 16).map_err(|e| e.to_string())
}

fn parse_unit(payload: &[u8], metadata_json: &str) -> Result<Unit, String> {
    let meta: Value = serde_json::from_str(metadata_json).map_err(|e| e.to_string())?;
    let model_name = meta["model"]
        .as_str()
        .ok_or("template metadata missing model")?;
    let model = Model::from_label(model_name)
        .ok_or_else(|| format!("unknown firmware model in template: {model_name}"))?;
    let base = parse_hex(&meta["base"])?;
    let knob_callback_offset = match meta["knob_callback_offset"].as_u64() {
        Some(value) => Some(u32::try_from(value).map_err(|_| "invalid knob callback offset")?),
        None if meta["name"].as_str() == Some("knob-dialog") => {
            return Err("knob template missing callback offset".into());
        }
        None => None,
    };
    if knob_callback_offset.is_some_and(|offset| {
        offset & 1 != 0
            || offset
                .checked_add(32)
                .is_none_or(|end| end as usize > payload.len())
    }) {
        return Err("knob callback offset outside template".into());
    }
    let windows = meta["windows"]
        .as_array()
        .ok_or("metadata missing windows")?
        .iter()
        .map(|w| {
            Ok(Window {
                payload_offset: w["payload_offset"]
                    .as_u64()
                    .ok_or("window missing payload_offset")?
                    as usize,
                firmware_address: parse_hex(&w["firmware_address"])?,
                length: w["length"].as_u64().ok_or("window missing length")? as usize,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let hooks = meta["hooks"]
        .as_array()
        .ok_or("metadata missing hooks")?
        .iter()
        .map(|h| {
            Ok(HookEdit {
                address: parse_hex(&h["address"])?,
                target: parse_hex(&h["target"])?,
                length: h["length"].as_u64().ok_or("hook missing length")? as usize,
                absolute: h["absolute"].as_bool().unwrap_or(false),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let hook_symbols = meta["hooks"]
        .as_array()
        .ok_or("metadata missing hooks")?
        .iter()
        .map(|h| {
            h["symbol"]
                .as_str()
                .map(str::to_owned)
                .ok_or("hook missing symbol".to_owned())
        })
        .collect::<Result<Vec<_>, String>>()?;
    let continuation_slots = meta["hooks"]
        .as_array()
        .ok_or("metadata missing hooks")?
        .iter()
        .map(|hook| {
            let site = hook["continuation_site"].as_str();
            let offset = hook["continuation_slot_offset"].as_u64();
            match (site, offset) {
                (Some(site), Some(offset)) => Ok(Some(ContinuationSlot {
                    site: site.to_owned(),
                    offset: offset as usize,
                })),
                (None, None) => Ok(None),
                _ => Err("incomplete static continuation slot metadata".to_owned()),
            }
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Unit {
        model,
        base,
        template: payload.to_vec(),
        windows,
        hooks,
        hook_symbols,
        continuation_slots,
        patch_info_offset: patch_info_offset(&meta)?,
        knob_callback_offset,
        workspaces: if meta["workspaces"].is_null() {
            Vec::new()
        } else {
            serde_json::from_value(meta["workspaces"].clone()).map_err(|e| e.to_string())?
        },
        layout: unit_layout(&meta)?,
    })
}

/// Where the unit meets the stock firmware, for the high-level emulator.
fn unit_layout(meta: &Value) -> Result<UnitLayout, String> {
    serde_json::from_value(meta["layout"].clone())
        .map_err(|error| format!("template metadata layout: {error}"))
}

fn patch_info_offset(meta: &Value) -> Result<u32, String> {
    meta["patch_info_offset"]
        .as_u64()
        .and_then(|offset| u32::try_from(offset).ok())
        .ok_or_else(|| "template metadata missing patch_info_offset".to_owned())
}

/// Finds the one embedded unit for `name` at exactly `base` — every
/// non-empty subset of `WASM_PATCHES` resolves to an embedded unit, so
/// this only fails if the embedded templates are stale or corrupt.
fn find_unit(name: &str, model: Model, base: u32) -> Result<Unit, String> {
    for (unit_name, payload, metadata) in EMBEDDED_UNITS {
        if *unit_name == name {
            let unit = parse_unit(payload, metadata)?;
            if unit.model == model && unit.base == base {
                return Ok(unit);
            }
        }
    }
    Err(format!(
        "no precompiled template for {name} at base {base:#x} (stale or corrupt embedded templates)"
    ))
}

fn parse_loader(payload: &[u8], metadata_json: &str) -> Result<LoaderUnit, String> {
    let meta: Value = serde_json::from_str(metadata_json).map_err(|e| e.to_string())?;
    let label = meta["model"]
        .as_str()
        .ok_or("loader metadata missing model")?;
    let model = match Model::from_label(label) {
        Some(model) => model,
        None => {
            return Err(format!(
                "unknown firmware model in loader template: {label}"
            ));
        }
    };
    let windows = meta["windows"]
        .as_array()
        .ok_or("loader metadata missing windows")?
        .iter()
        .map(|w| {
            Ok(Window {
                payload_offset: w["payload_offset"]
                    .as_u64()
                    .ok_or("loader window missing payload_offset")?
                    as usize,
                firmware_address: parse_hex(&w["firmware_address"])?,
                length: w["length"].as_u64().ok_or("loader window missing length")? as usize,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let sites = meta["sites"]
        .as_array()
        .ok_or("loader metadata missing sites")?
        .iter()
        .map(|s| {
            Ok(LoaderSite {
                address: parse_hex(&s["address"])?,
                length: s["length"].as_u64().ok_or("loader site missing length")? as usize,
                guard_sha256: s["guard_sha256"]
                    .as_str()
                    .ok_or("loader site missing guard hash")?
                    .to_owned(),
                target_offset: s["target_offset"]
                    .as_u64()
                    .ok_or("loader site missing target offset")?
                    as u32,
                dynamic_dispatch: s["dynamic_dispatch"].as_bool().unwrap_or(false),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(LoaderUnit {
        model,
        base: parse_hex(&meta["base"])?,
        resident_limit: parse_hex(&meta["resident_limit"])?,
        reserve_end: parse_hex(&meta["reserve_end"])?,
        static_patches: meta["static_patches"]
            .as_array()
            .ok_or("loader metadata missing static patches")?
            .iter()
            .map(|name| {
                name.as_str()
                    .map(str::to_owned)
                    .ok_or("invalid loader patch name".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()?,
        template: payload.to_vec(),
        windows,
        sites,
        patch_info_offset: patch_info_offset(&meta)?,
        layout: unit_layout(&meta)?,
    })
}

fn find_loader(model: Model, base: u32, selected: &[&str]) -> Result<LoaderUnit, String> {
    for (loader_model, payload, metadata) in EMBEDDED_LOADERS {
        if *loader_model == model.label() {
            let loader = parse_loader(payload, metadata)?;
            if loader.model == model
                && loader.base == base
                && loader
                    .static_patches
                    .iter()
                    .map(String::as_str)
                    .eq(selected.iter().copied())
            {
                return Ok(loader);
            }
        }
    }
    Err(format!(
        "no Patch loader template for {model:?} at {base:#x}"
    ))
}

fn stock_payload_base(model: Model) -> Result<u32, String> {
    let (_, _, metadata) = EMBEDDED_LOADERS
        .iter()
        .find(|(label, _, _)| *label == model.label())
        .ok_or_else(|| format!("missing firmware templates for {}", model.label()))?;
    let meta: Value = serde_json::from_str(metadata).map_err(|e| e.to_string())?;
    parse_hex(&meta["base"])
}

/// Firmware payload bytes for this selection, without applying it to an image.
/// Uses the same plan and embedded units as the browser and emulator patchers.
pub fn firmware_payload_size(
    model: Model,
    selected: &[String],
    with_loader: bool,
) -> Result<usize, String> {
    firmware_payload_layout(model, selected, with_loader).map(|(size, _)| size)
}

/// Whether the browser's exact payload placement fits alongside the resident loader.
pub fn firmware_fits_loader(model: Model, selected: &[String]) -> Result<bool, String> {
    firmware_payload_layout(model, selected, true).map(|(_, fits)| fits)
}

/// Whether `l6patch` can place this firmware selection after the Patch
/// loader. Unlike [`firmware_fits_loader`], this covers selections the browser
/// does not offer: it adds the recorded payload length of each selection,
/// which does not depend on where the payload is placed. An effect map is
/// one composed unit, placed where its first member would be.
pub fn native_firmware_fits_loader(
    model: Model,
    selected: &[String],
    effects: &[(String, String)],
) -> Result<bool, String> {
    let plan = Plan::new(model, Delivery::Firmware, selected, effects)?;
    let unit = plan.effect_unit()?;
    let unit_label = patch_core::catalog::effect_unit_label(effects);
    let mut placed_unit = false;
    let (_, payload, metadata) = EMBEDDED_LOADERS
        .iter()
        .find(|(label, _, _)| *label == model.label())
        .ok_or_else(|| format!("missing firmware templates for {}", model.label()))?;
    let loader = parse_loader(payload, metadata)?;
    // Align each start. The last payload may end at the unaligned slot boundary.
    let mut end = loader.base + loader.template.len() as u32;
    for name in &plan.patches {
        let name = if unit.contains(name) {
            if std::mem::replace(&mut placed_unit, true) {
                continue;
            }
            &unit_label
        } else {
            name
        };
        let length = PAYLOAD_LENGTHS
            .iter()
            .find(|(label, patch, _)| *label == model.label() && patch == name)
            .map(|(_, _, length)| *length)
            .ok_or_else(|| {
                format!(
                    "no recorded payload length for {name} on {}; regenerate with `cargo l6patch prebuilt`",
                    model.label()
                )
            })?;
        end = ((end + 15) & !15) + length as u32;
    }
    Ok(end <= loader.resident_limit.min(model.resident_limit()))
}

fn firmware_payload_layout(
    model: Model,
    selected: &[String],
    with_loader: bool,
) -> Result<(usize, bool), String> {
    let plan = Plan::new(model, Delivery::Browser, selected, &[])?;
    let mut end = stock_payload_base(model)?;
    let mut size = 0;
    let mut limit = model.resident_limit();
    if with_loader {
        let selected: Vec<_> = plan.patches.iter().map(String::as_str).collect();
        let loader = find_loader(model, end, &selected)?;
        size += loader.template.len();
        end += loader.template.len() as u32;
        limit = limit.min(loader.resident_limit);
    }
    for name in &plan.patches {
        let base = (end + 15) & !15;
        let unit = find_unit(name, model, base)?;
        size += unit.template.len();
        end = base + unit.template.len() as u32;
    }
    Ok((size, end <= limit))
}

#[wasm_bindgen(js_name = featureSelection)]
pub fn feature_selection_wasm(
    selection: &str,
    feature: &str,
    enabled: bool,
) -> Result<String, JsError> {
    let name = patch_core::catalog::package_name(selection);
    let package = patch_core::patch_package(name).ok_or_else(|| JsError::new("unknown patch"))?;
    patch_core::catalog::choose_feature(package, selection, feature, enabled)
        .map_err(|e| JsError::new(&e))
}

/// The patches that apply to `package`, or why none do.
pub fn available_patches(package: &[u8]) -> Result<Vec<&'static str>, String> {
    let model = l6fw::model_from_package(package)?;
    let (_, segments) = l6fw::unpack_bytes(package)?;
    let firmware = segments
        .get("main_firmware.bin")
        .ok_or("package has no main_firmware.bin segment")?;
    verify_firmware_for(model, firmware)?;
    Ok(WASM_PATCHES
        .into_iter()
        .filter(|name| supports_wasm_patch(name, model))
        .collect())
}

/// Applies `selected` (a non-empty subset of `patch_core::WASM_PATCHES`,
/// any order) to `package` — a full Zoom update package, byte for byte what
/// `l6fw::unpack`/`repack` round-trip — and returns the patched package plus
/// a small JSON report. `package` is the only untrusted input: every other
/// byte comes from the embedded, Zoom-byte-free templates.
pub fn apply_patches(package: &[u8], selected: &[&str]) -> Result<(Vec<u8>, Value), String> {
    apply_patches_with_loader(package, selected, false)
}

/// Applies static feature patches and optionally installs the persistent SD
/// loader. When enabled, the loader is written first so feature payloads can
/// follow it in the same image, matching the native builder's layout.
pub fn apply_patches_with_loader(
    package: &[u8],
    selected: &[&str],
    install_patch_loader: bool,
) -> Result<(Vec<u8>, Value), String> {
    let model = l6fw::model_from_package(package)?;
    let requested = selected
        .iter()
        .map(|name| (*name).to_owned())
        .collect::<Vec<_>>();
    let plan = Plan::new(model, Delivery::Browser, &requested, &[])?;
    let dependencies = plan.patches;
    let ordered: Vec<&str> = dependencies.iter().map(String::as_str).collect();
    if ordered.is_empty() && !install_patch_loader {
        return Err("select at least one patch".into());
    }

    let (mut manifest, mut segments) = l6fw::unpack_bytes(package)?;
    let original_firmware = segments
        .get("main_firmware.bin")
        .ok_or("package has no main_firmware.bin segment")?
        .clone();
    verify_firmware_for(model, &original_firmware)?;
    let original_length = original_firmware.len();
    let padding = segments
        .get("padding_before_secondary.bin")
        .ok_or("package has no padding_before_secondary.bin segment")?
        .clone();

    let mut firmware = original_firmware.clone();
    let (firmware_base, slot_end) = (model.main_base(), model.slot_end());
    let mut base = model.first_payload(original_length);
    let mut applied_report = Vec::new();
    let mut diagnostic_hooks = Vec::new();
    let mut loader = None;
    let mut loader_layout = None;
    if install_patch_loader {
        let loader_base = base;
        let unit = find_loader(model, loader_base, &ordered)?;
        let mut payload = unit.template.clone();
        for window in &unit.windows {
            let offset = window
                .firmware_address
                .checked_sub(firmware_base)
                .ok_or("loader window precedes firmware image")? as usize;
            let end = offset
                .checked_add(window.length)
                .ok_or("loader window overflow")?;
            let payload_end = window
                .payload_offset
                .checked_add(window.length)
                .ok_or("loader payload window overflow")?;
            if end > original_firmware.len() || payload_end > payload.len() {
                return Err("loader template window exceeds the firmware or payload".into());
            }
            payload[window.payload_offset..payload_end]
                .copy_from_slice(&original_firmware[offset..end]);
        }
        for site in &unit.sites {
            let offset = site
                .address
                .checked_sub(firmware_base)
                .ok_or("loader edit precedes firmware image")? as usize;
            let end = offset
                .checked_add(site.length)
                .ok_or("loader edit range overflow")?;
            if end > original_firmware.len() {
                return Err("loader edit exceeds firmware image".into());
            }
            let actual = format!("{:x}", Sha256::digest(&original_firmware[offset..end]));
            if actual != site.guard_sha256 {
                return Err(format!("Patch loader guard failed at {:#x}", site.address));
            }
        }
        let payload_end = loader_base
            .checked_add(payload.len() as u32)
            .ok_or("loader payload address overflow")?;
        let hooks = unit
            .sites
            .iter()
            .map(|site| {
                Ok(LoaderHook {
                    address: site.address,
                    target: loader_base
                        .checked_add(site.target_offset)
                        .ok_or("loader branch target overflow")?,
                    length: site.length,
                    dispatch: site.dynamic_dispatch,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        applied_report.push(serde_json::json!({
            "name": "patch-loader",
            "payload_address": format!("{loader_base:#x}"),
            "payload_length": payload.len(),
            "reserved_end": format!("{:#x}", unit.reserve_end),
        }));
        base = (payload_end + 15) & !15;
        loader_layout = Some(unit.layout.clone());
        loader = Some(Loader {
            base: loader_base,
            payload,
            hooks,
            identity: loader_base + unit.patch_info_offset,
            resident_limit: unit.resident_limit,
            reserve_end: unit.reserve_end,
        });
    }
    let mut units = Vec::new();
    let mut knob_callbacks = Vec::new();
    let mut unit_layouts = Vec::new();
    let mut unit_heads = Vec::new();
    for &name in &ordered {
        let unit = find_unit(name, model, base)?;
        knob_callbacks.push(unit.knob_callback_offset.map(|offset| unit.base + offset));
        diagnostic_hooks.extend(unit.hooks.iter().zip(&unit.hook_symbols).map(|(hook, symbol)| {
            serde_json::json!({"address": hook.address, "target": hook.target, "symbol": symbol, "displaced_length": hook.length})
        }));
        let mut payload = unit.template.clone();
        for window in &unit.windows {
            let start = (window.firmware_address - firmware_base) as usize;
            payload[window.payload_offset..window.payload_offset + window.length]
                .copy_from_slice(&original_firmware[start..start + window.length]);
        }
        let hooks = unit
            .hooks
            .iter()
            .zip(&unit.continuation_slots)
            .map(|(hook, slot)| UnitHook {
                address: hook.address,
                target: hook.target,
                length: hook.length,
                absolute: hook.absolute,
                continuation: slot.as_ref().map(|slot| Continuation {
                    site: slot.site.clone(),
                    slot: slot.offset,
                }),
            })
            .collect();
        unit_heads.extend(
            unit.hooks
                .iter()
                .zip(&unit.continuation_slots)
                .filter(|(_, slot)| slot.is_some())
                .map(|(hook, _)| (hook.address, hook.target)),
        );
        unit_layouts.push((base + unit.patch_info_offset, unit.layout.clone()));
        let next = (base + payload.len() as u32 + 15) & !15;
        units.push(compose::Unit {
            name: name.to_owned(),
            base,
            payload,
            hooks,
            identity: base + unit.patch_info_offset,
            workspaces: unit.workspaces.clone(),
        });
        base = next;
    }
    let image = Image {
        model,
        firmware: &mut firmware,
        original_length,
        padding: &padding,
        firmware_base,
        slot_end,
    };
    let composition = compose(image, loader.as_ref(), units)?;
    let mut layout = Layout::default();
    let mut loader_heads = Vec::new();
    if let (Some(loader), Some(part)) = (&loader, &loader_layout) {
        layout.add(patch_core::layout::Unit::loader(loader), part);
        loader_heads = loader
            .hooks
            .iter()
            .map(|hook| (hook.address, hook.target))
            .collect();
    }
    for ((name, placed), (identity, part)) in
        ordered.iter().zip(&composition.placed).zip(&unit_layouts)
    {
        let unit =
            patch_core::layout::Unit::placed(name, vec![(*name).to_owned()], placed, *identity);
        layout.add(unit, part);
    }
    layout.set_heads(&loader_heads, &unit_heads);
    for ((name, placed), callback) in ordered.iter().zip(composition.placed).zip(knob_callbacks) {
        let mut entry = serde_json::json!({
            "name": name,
            "payload_address": format!("{:#x}", placed.base),
            "payload_length": placed.payload_len,
        });
        if let Some(callback) = callback {
            entry["knob_callback"] = serde_json::json!(callback);
        }
        if !placed.workspaces.is_empty() {
            entry["workspaces"] = serde_json::json!(placed.workspaces);
        }
        applied_report.push(entry);
    }

    let patched_sha256 = format!("{:x}", Sha256::digest(&firmware));
    let image_length = firmware.len();
    l6fw::replace_main(
        &mut manifest,
        &mut segments,
        firmware,
        model.patched_version(),
    )?;
    let packed = l6fw::repack_modified(&manifest, &segments)?;

    let report = serde_json::json!({
        "patched_sha256": patched_sha256,
        "model": model.label(),
        "image_length": image_length,
        "resident_free_bytes": composition.resident_free_bytes,
        "patches": applied_report,
        "hooks": diagnostic_hooks,
        "update_sha256": format!("{:x}", Sha256::digest(&packed)),
        "version": std::str::from_utf8(&model.patched_version()).unwrap(),
        "usage": "Patched in your browser from your own upload. Verified in emulation only; physical bootloader acceptance is unverified.",
        patch_core::layout::REPORT_KEY: layout,
    });
    Ok((packed, report))
}

/// Identifies the supported model from an uploaded firmware update package.
#[wasm_bindgen(js_name = detectModel)]
pub fn detect_firmware_model(package: &[u8]) -> Result<String, JsError> {
    let model = l6fw::model_from_package(package).map_err(|message| JsError::new(&message))?;
    Ok(model.label().into())
}

/// Generator source fingerprint of the templates compiled into this binary.
pub fn template_source_sha256() -> &'static str {
    TEMPLATE_FINGERPRINT
}

pub fn stock_resident_free_bytes(model: Model, main_length: u32, padding: &[u8]) -> u32 {
    compose::resident_free_bytes(
        model.main_base() + main_length,
        padding,
        model.resident_limit(),
        model.first_payload(main_length as usize),
    )
}

/// Identify a supported MAIN and its actual stock size for capacity display.
#[wasm_bindgen(js_name = stockFirmwareCapacity)]
pub fn stock_firmware_capacity_wasm(package: &[u8]) -> Result<String, JsError> {
    let inspect = || -> Result<String, String> {
        let model = l6fw::model_from_package(package)?;
        let (_, segments) = l6fw::unpack_bytes(package)?;
        let firmware = segments
            .get("main_firmware.bin")
            .ok_or("missing MAIN image")?;
        verify_firmware_for(model, firmware)?;
        let padding = segments
            .get("padding_before_secondary.bin")
            .ok_or("package has no padding_before_secondary.bin segment")?;
        Ok(serde_json::json!({
            "resident_free_bytes": stock_resident_free_bytes(model, firmware.len() as u32, padding),
            "source": TEMPLATE_FINGERPRINT,
        })
        .to_string())
    };
    inspect().map_err(|error| JsError::new(&error))
}

/// Everything `apply_patches_wasm` hands back to JS: the patched package
/// bytes (as a `Uint8Array`) and the report, as JSON text for the caller to
/// `JSON.parse`.
#[wasm_bindgen]
pub struct PatchResult {
    package: Vec<u8>,
    report_json: String,
}

#[wasm_bindgen]
impl PatchResult {
    #[wasm_bindgen(getter)]
    pub fn package(&self) -> Vec<u8> {
        self.package.clone()
    }
    #[wasm_bindgen(getter, js_name = reportJson)]
    pub fn report_json(&self) -> String {
        self.report_json.clone()
    }
}

/// JS entry point for browser-supported patch selections. Non-default
/// features are appended to a package name, as in `rate-44k1hz+selectable-native`.
#[wasm_bindgen(js_name = applyPatches)]
pub fn apply_patches_wasm(
    package: &[u8],
    selected: Vec<String>,
    install_patch_loader: bool,
) -> Result<PatchResult, JsError> {
    let selected_refs: Vec<&str> = selected.iter().map(String::as_str).collect();
    let (package, report) =
        apply_patches_with_loader(package, &selected_refs, install_patch_loader)
            .map_err(|message| JsError::new(&message))?;
    Ok(PatchResult {
        package,
        report_json: report.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        EMBEDDED_UNITS, PAYLOAD_LENGTHS, find_unit, firmware_payload_size,
        native_firmware_fits_loader, parse_unit, stock_payload_base,
    };
    use l6fw::Model;

    /// The case generator lays out selections from recorded lengths, which
    /// holds only while a payload's length does not depend on its base.
    #[test]
    fn recorded_payload_lengths_cover_firmware_selections_and_match_every_template() {
        let recorded = |model: Model, name: &str| {
            PAYLOAD_LENGTHS
                .iter()
                .find(|(label, patch, _)| *label == model.label() && *patch == name)
                .map(|(_, _, length)| *length)
        };
        for (name, payload, metadata) in EMBEDDED_UNITS {
            let unit = parse_unit(payload, metadata).unwrap();
            assert_eq!(
                recorded(unit.model, name),
                Some(unit.template.len()),
                "{name} at {:#x}",
                unit.base
            );
        }
        for model in Model::ALL {
            let catalog = patch_core::patch_catalog();
            for package in catalog.iter().filter(|package| {
                package.kind == patch_core::PackageKind::Patch
                    && package.firmware_models.contains(&model)
                    && !patch_core::catalog::builds_in_effect_unit(package)
            }) {
                for name in patch_core::catalog::model_selections(package, model) {
                    assert!(recorded(model, &name).is_some(), "{name} on {model:?}");
                }
            }
            for effects in patch_core::catalog::firmware_effect_maps(catalog, model) {
                let label = patch_core::catalog::effect_unit_label(&effects);
                assert!(recorded(model, &label).is_some(), "{label} on {model:?}");
                native_firmware_fits_loader(model, &[], &effects).unwrap();
            }
            assert!(native_firmware_fits_loader(model, &[], &[]).unwrap());
        }
    }

    #[test]
    fn audio_payload_preview_includes_only_the_selected_mode_and_dependencies() {
        let fixed = ["rate-44k1hz".to_owned()];
        let selectable = ["rate-44k1hz+selectable-native".to_owned()];
        for model in Model::ALL {
            assert_eq!(
                firmware_payload_size(model, &fixed, false).unwrap(),
                find_unit(&fixed[0], model, stock_payload_base(model).unwrap())
                    .unwrap()
                    .template
                    .len()
            );
        }
        assert!(firmware_payload_size(Model::L6, &selectable, false).is_err());
        let mut base = stock_payload_base(Model::L6max).unwrap();
        let mut expected = 0;
        for unit in ["menu-loader", "config-loader", selectable[0].as_str()] {
            let bytes = find_unit(unit, Model::L6max, base).unwrap().template.len();
            expected += bytes;
            base = (base + bytes as u32 + 15) & !15;
        }
        assert_eq!(
            firmware_payload_size(Model::L6max, &selectable, false).unwrap(),
            expected
        );
    }

    #[test]
    fn usb_host_is_exclusive_and_uses_only_its_own_payload_on_both_models() {
        let usb = "rate-44k1hz+usb-host";
        for model in Model::ALL {
            let base = stock_payload_base(model).unwrap();
            let unit = find_unit(usb, model, base).unwrap();
            let mut hooks = unit.hook_symbols.clone();
            hooks.sort();
            assert_eq!(
                hooks,
                [
                    "__l6_offset_veneer_usb_prepare_converter",
                    "usb_capture_convert",
                    "usb_playback_convert"
                ]
            );
            assert_eq!(
                firmware_payload_size(model, &[usb.into()], false).unwrap(),
                unit.template.len()
            );
            assert_eq!(
                firmware_payload_size(model, &["usb-audio-sample-rate".into()], false).unwrap(),
                unit.template.len()
            );
            for other in ["fixed-native", "selectable-native"] {
                assert!(firmware_payload_size(model, &[format!("{usb}+{other}")], false).is_err());
            }
        }
    }

    #[test]
    fn embedded_template_metadata_requires_an_explicit_model() {
        let metadata = r#"{
            "base": "0x80000000",
            "windows": [],
            "hooks": []
        }"#;
        assert_eq!(
            parse_unit(&[], metadata).err().unwrap(),
            "template metadata missing model"
        );
    }

    #[test]
    fn embedded_template_metadata_rejects_unknown_models() {
        let metadata = r#"{
            "model": "L6mini",
            "base": "0x80000000",
            "windows": [],
            "hooks": []
        }"#;
        assert_eq!(
            parse_unit(&[], metadata).err().unwrap(),
            "unknown firmware model in template: L6mini"
        );
    }

    #[test]
    fn knob_template_has_well_formed_hook_metadata() {
        let unit = find_unit("knob-dialog", Model::L6max, Model::L6max.first_payload(0)).unwrap();
        assert_eq!(unit.hooks.len(), unit.hook_symbols.len());
        assert!(unit.hooks.iter().all(|hook| hook.length >= 4));
        assert!(unit.knob_callback_offset.is_some());
    }

    #[test]
    fn knob_template_requires_bounded_even_callback() {
        let missing = r#"{"name":"knob-dialog","model":"L6max","base":"0x80108000","windows":[],"hooks":[],"patch_info_offset":0}"#;
        assert!(parse_unit(&[0; 64], missing).is_err());
        let outside = r#"{"name":"knob-dialog","model":"L6max","base":"0x80108000","windows":[],"hooks":[],"patch_info_offset":0,"knob_callback_offset":40}"#;
        assert!(parse_unit(&[0; 64], outside).is_err());
        let odd = r#"{"name":"knob-dialog","model":"L6max","base":"0x80108000","windows":[],"hooks":[],"patch_info_offset":0,"knob_callback_offset":1}"#;
        assert!(parse_unit(&[0; 64], odd).is_err());
    }

    #[test]
    fn metadata_requires_hook_symbols() {
        let metadata = r#"{"model":"L6", "base":"0x80000000", "windows":[], "hooks":[{"address":"0x80000000", "target":"0x80001000", "length":4}]}"#;
        assert!(parse_unit(&[], metadata).err().unwrap().contains("symbol"));
    }
}
