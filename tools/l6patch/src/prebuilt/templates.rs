//! Browser templates for `l6patch prebuilt`. Runs locally only: CI has no
//! access to the real Zoom firmware, by design.
//!
//! Produces the static templates the browser-based patcher ships: for each
//! non-empty subset of `patch_core::WASM_PATCHES`, and for each
//! patch within it, the payload `l6patch` would compile at that
//! patch's position — but with every displaced byte copied verbatim by a
//! continuation veneer zeroed out, plus metadata recording which firmware
//! address supplies each removed byte window. Instruction-aware continuations
//! synthesize their control-flow opcodes from guarded hook metadata and decode
//! branch/call targets from the profile firmware.
//! The browser never needs those bytes from us: it fills each window from
//! the firmware the user themselves uploads.
//!
//! How a window is found, per (patch, base): compile the payload twice
//! against the same base — once against the real firmware, once against a
//! copy with every displaced byte copied verbatim replaced by a unique,
//! per-byte sentinel value. CBZ and BL encodings used only to decode
//! instruction-aware continuations are left intact; the generated code
//! relocates them rather than copying them. With the pinned toolchain and
//! identical compilation options, differing payload bytes therefore identify
//! copied firmware bytes. Reversing the sentinel value recovers exactly which
//! firmware address it came from. Each unit's own self-check (below) proves the template plus
//! the real firmware's bytes at the recorded windows reconstructs the real
//! payload exactly, byte for byte — the load-bearing guarantee this whole
//! approach rests on.
use l6fw::Model;
use patch_compile::{
    compile, compile_l6_patch_loader, compile_sentinel, compile_sentinel_l6_patch_loader,
    compile_sentinel_with_continuations, compile_static_composed, compile_with_continuations,
    function_hook_sites, hook_registrations, hook_windows, symbol,
};
use patch_core::{
    Delivery, PackageKind, Plan,
    catalog::{
        builds_in_effect_unit, effect_unit_label, firmware_effect_maps, model_selections,
        package_name,
    },
    patch_catalog,
    plan::browser_profiles,
    verify_firmware_for,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone)]
struct HookRow {
    address: u32,
    symbol: String,
    length: usize,
    continuation_kind: String,
    absolute: bool,
    continuation_site: Option<String>,
    continuation_handler: Option<String>,
    continuation_slot_offset: Option<usize>,
    preserved_instructions: Vec<(usize, usize)>,
}

fn compile_hook_rows(
    source: &Path,
    root: &Path,
    output: &Path,
    name: &str,
    firmware: &[u8],
    firmware_base: u32,
) -> Result<Vec<HookRow>, Box<dyn std::error::Error>> {
    let probe_name = format!("probe-{name}");
    let (_, symbols) = compile(source, root, output, &probe_name, 0)?;
    let sites = function_hook_sites(&output.join(format!("{probe_name}.payload.elf")))?;
    let registrations = hook_registrations(&symbols)?;
    hook_windows(&sites, &registrations)?
        .into_iter()
        .map(|window| {
            let offset = usize::try_from(
                window
                    .address
                    .checked_sub(firmware_base)
                    .ok_or("hook window before firmware")?,
            )?;
            let _bytes = firmware
                .get(
                    offset
                        ..offset
                            .checked_add(window.length)
                            .ok_or("hook window length overflow")?,
                )
                .ok_or_else(|| format!("hook window outside firmware at {:#x}", window.address))?;
            let (chain_site, continuation_handler) = registrations
                .iter()
                .find_map(|registration| match registration {
                    patch_compile::HookRegistration::Entry { site, handler }
                        if handler == &window.name =>
                    {
                        Some((Some(site.clone()), Some(handler.clone())))
                    }
                    patch_compile::HookRegistration::CallPre { function, .. }
                    | patch_compile::HookRegistration::CallPost { function, .. }
                        if window.name == format!("call_dispatch:{function}") =>
                    {
                        Some((Some(function.clone()), None))
                    }
                    _ => None,
                })
                .unwrap_or((None, None));
            let continuation_slot_offset = chain_site
                .as_ref()
                .map(|site| {
                    let slot = patch_compile::continuation_slot_symbol(
                        site,
                        continuation_handler.as_deref(),
                    );
                    symbol(&symbols, &slot)
                })
                .transpose()?
                .map(|address| usize::try_from(address).unwrap());
            let absolute = window.absolute();
            let continuation_kind = match window.continuation {
                0 => "linear".to_owned(),
                1 => "cbz".to_owned(),
                2 => "relocated_bl".to_owned(),
                _ if absolute => "linear".to_owned(),
                strategy => {
                    return Err(format!("unsupported continuation strategy {strategy}").into());
                }
            };
            let mut preserved_instructions = Vec::new();
            if continuation_kind == "cbz" {
                preserved_instructions.push((0, 2));
            }
            if continuation_kind == "relocated_bl" {
                let start = usize::try_from(window.address - firmware_base)?;
                let displaced = &firmware[start..start + window.length];
                let mut offset = 0;
                while offset + 4 <= displaced.len() {
                    let first = u16::from_le_bytes(displaced[offset..offset + 2].try_into()?);
                    let second = u16::from_le_bytes(displaced[offset + 2..offset + 4].try_into()?);
                    if first & 0xf800 == 0xf000 && second & 0xd000 == 0xd000 {
                        preserved_instructions.push((offset, offset + 4));
                        offset += 4;
                    } else {
                        offset += 2;
                    }
                }
            }
            Ok(HookRow {
                address: window.address,
                symbol: window.target_symbol,
                length: window.length,
                continuation_kind,
                absolute,
                continuation_site: chain_site,
                continuation_handler,
                continuation_slot_offset,
                preserved_instructions,
            })
        })
        .collect()
}

/// Builds a copy with displaced bytes replaced by unique sentinels. Keep the
/// CBZ and BL instructions used for continuation relocation intact so the
/// compiler can decode their original control flow; their derived branch
/// targets are fixed by the profile's exact hook guard. Returns the sentinel
/// firmware and a reverse lookup from sentinel value to firmware address.
fn build_sentinel_firmware(
    firmware: &[u8],
    rows: &[HookRow],
    firmware_base: u32,
) -> (Vec<u8>, HashMap<u8, u32>) {
    let mut sentinel = firmware.to_vec();
    let mut value_to_address = HashMap::new();
    let mut candidate: u16 = 1;
    for row in rows {
        let mut preserved = row.preserved_instructions.clone();
        if let Some(offset) = row.continuation_kind.strip_prefix("call@") {
            let offset: usize = offset
                .parse()
                .expect("validated call offset in hook metadata");
            preserved.push((offset, offset + 4));
        }
        for i in 0..row.length as u32 {
            let byte_index = i as usize;
            if preserved
                .iter()
                .any(|(start, end)| (*start..*end).contains(&byte_index))
            {
                continue;
            }
            let address = row.address + i;
            let offset = (address - firmware_base) as usize;
            let real_byte = firmware[offset];
            while candidate <= 0xfe
                && (value_to_address.contains_key(&(candidate as u8))
                    || candidate as u8 == real_byte)
            {
                candidate += 1;
            }
            assert!(candidate <= 0xfe, "ran out of sentinel byte values");
            let value = candidate as u8;
            value_to_address.insert(value, address);
            sentinel[offset] = value;
            candidate += 1;
        }
    }
    (sentinel, value_to_address)
}

/// One zeroed-out range in a template payload, and where its real bytes come
/// from in the firmware the browser's user uploads.
struct Window {
    payload_offset: usize,
    firmware_address: u32,
    length: usize,
}

/// Diffs two equal-length, otherwise-identical compiles and resolves every
/// differing byte back to a firmware address via `value_to_address`. Errors
/// if a differing byte isn't a known sentinel value — that would mean the
/// two compiles differed for some reason other than the firmware bytes we
/// deliberately changed, invalidating this whole approach.
fn find_windows(
    real_payload: &[u8],
    sentinel_payload: &[u8],
    value_to_address: &HashMap<u8, u32>,
) -> Result<Vec<Window>, String> {
    if real_payload.len() != sentinel_payload.len() {
        return Err("real and sentinel compiles produced different lengths".into());
    }
    let mut windows: Vec<Window> = Vec::new();
    for (offset, (&real_byte, &sentinel_byte)) in
        real_payload.iter().zip(sentinel_payload).enumerate()
    {
        if real_byte == sentinel_byte {
            continue;
        }
        let address = *value_to_address.get(&sentinel_byte).ok_or_else(|| {
            format!(
                "payload byte at offset {offset:#x} changed (sentinel build gave {sentinel_byte:#04x}) \
                 but that isn't a sentinel value we assigned — compilation isn't as deterministic as assumed"
            )
        })?;
        if let Some(last) = windows.last_mut()
            && last.payload_offset + last.length == offset
            && last.firmware_address + last.length as u32 == address
        {
            last.length += 1;
            continue;
        }
        windows.push(Window {
            payload_offset: offset,
            firmware_address: address,
            length: 1,
        });
    }
    Ok(windows)
}

fn loader_site(
    firmware: &[u8],
    firmware_base: u32,
    loader_base: u32,
    address: u32,
    length: usize,
    target_name: &str,
    symbols: &str,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let start = usize::try_from(
        address
            .checked_sub(firmware_base)
            .ok_or("site before image")?,
    )?;
    let end = start.checked_add(length).ok_or("loader site overflow")?;
    let guard = firmware
        .get(start..end)
        .ok_or("loader site outside firmware")?;
    let target = symbol(symbols, target_name)?;
    let target_offset = target
        .checked_sub(loader_base)
        .ok_or("loader symbol before payload")?;
    Ok(serde_json::json!({
        "address": format!("{address:#x}"),
        "length": length,
        "guard_sha256": format!("{:x}", Sha256::digest(guard)),
        "target_offset": target_offset,
        "dynamic_dispatch": false,
    }))
}

/// Build a browser template for the standalone persistent loader. Firmware
/// bytes copied into generated continuations or `.incbin` trampolines are
/// sentinel-substituted, then removed from the shipped template and restored
/// only from the user's verified upload.
fn build_loader_template(
    model: Model,
    source: &Path,
    firmware: &[u8],
    scratch: &Path,
    loader_base: u32,
) -> Result<(Vec<u8>, Vec<Window>, serde_json::Value), Box<dyn std::error::Error>> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let patches = repo.join("patches");
    let loader_root = patches.join("patch-loader").canonicalize()?;
    let midi_root = patches
        .join("midi-sync")
        .join(model.name())
        .canonicalize()?;
    let firmware_base = model.main_base();
    let (resident_limit, reserve_end) = model.sd_loader_limits();

    let sentinel_source = scratch.join(if model == Model::L6 {
        "loader-l6-sentinel"
    } else {
        "loader-l6max-sentinel"
    });
    fs::create_dir_all(&sentinel_source)?;
    let midi_profile = [midi_root.as_path()];
    let continuation_roots: Vec<&Path> = midi_profile.to_vec();
    let output = scratch.join(if model == Model::L6 {
        "loader-compile-out-l6"
    } else {
        "loader-compile-out-l6max"
    });
    fs::create_dir_all(&output)?;
    let name = "patch-loader";
    let compile_one =
        |input: &Path, sentinel: bool| -> Result<(Vec<u8>, String), Box<dyn std::error::Error>> {
            if model == Model::L6 {
                if sentinel {
                    compile_sentinel_l6_patch_loader(
                        input,
                        &loader_root,
                        &output,
                        name,
                        loader_base,
                        &continuation_roots,
                    )
                } else {
                    compile_l6_patch_loader(
                        input,
                        &loader_root,
                        &output,
                        name,
                        loader_base,
                        &continuation_roots,
                    )
                }
            } else if sentinel {
                compile_sentinel_with_continuations(
                    input,
                    &loader_root,
                    &continuation_roots,
                    &output,
                    name,
                    loader_base,
                )
            } else {
                compile_with_continuations(
                    input,
                    &loader_root,
                    &continuation_roots,
                    &output,
                    name,
                    loader_base,
                )
            }
        };
    let (real, symbols) = compile_one(source, false)?;
    let loader_elf = output.join("patch-loader.payload.elf");
    let loader_hook_sites = function_hook_sites(&loader_elf)?;
    let loader_registrations = hook_registrations(&symbols)?;
    let loader_windows = hook_windows(&loader_hook_sites, &loader_registrations)?;

    // The loader payload contains stock bytes for its own hook windows and
    // for every cataloged dynamic dispatcher fallback. Derive the sentinel
    // mask from those same metadata sources so templates cannot drift from
    // the hook attributes or catalog.
    let mut rows = Vec::new();
    for site in loader_hook_sites
        .iter()
        .filter(|site| site.dynamic_dispatch)
    {
        rows.push(HookRow {
            address: site.address,
            symbol: format!("original_{}", site.name),
            length: usize::from(site.displaced_len),
            continuation_kind: match site.continuation {
                1 => "cbz",
                2 => "relocated_bl",
                _ => "linear",
            }
            .to_owned(),
            absolute: false,
            continuation_site: None,
            continuation_handler: None,
            continuation_slot_offset: None,
            preserved_instructions: preserved_instructions(
                firmware,
                firmware_base,
                site.address,
                usize::from(site.displaced_len),
                site.continuation,
            )?,
        });
    }
    for window in &loader_windows {
        if !rows
            .iter()
            .any(|row| row.address == window.address && row.length == window.length)
        {
            rows.push(HookRow {
                address: window.address,
                symbol: window.target_symbol.clone(),
                length: window.length,
                continuation_kind: if window.continuation == 1 {
                    "cbz".to_owned()
                } else {
                    "linear".to_owned()
                },
                absolute: false,
                continuation_site: None,
                continuation_handler: None,
                continuation_slot_offset: None,
                preserved_instructions: Vec::new(),
            });
        }
    }
    let (sentinel, value_to_address) = build_sentinel_firmware(firmware, &rows, firmware_base);
    fs::write(sentinel_source.join("main_firmware.bin"), &sentinel)?;
    let (masked, _) = compile_one(&sentinel_source, true)?;
    let windows = find_windows(&real, &masked, &value_to_address)?;
    let mut template = real.clone();
    for window in &windows {
        template[window.payload_offset..window.payload_offset + window.length].fill(0);
    }
    let mut reconstructed = template.clone();
    for window in &windows {
        let offset = usize::try_from(window.firmware_address - firmware_base)?;
        reconstructed[window.payload_offset..window.payload_offset + window.length]
            .copy_from_slice(&firmware[offset..offset + window.length]);
    }
    if reconstructed != real {
        return Err("Patch loader template windows do not reconstruct the linked payload".into());
    }
    if loader_base + template.len() as u32 > resident_limit {
        return Err("Patch loader payload exceeds its resident limit".into());
    }

    let mut sites = Vec::new();
    for window in &loader_windows {
        sites.push(loader_site(
            firmware,
            firmware_base,
            loader_base,
            window.address,
            window.length,
            &window.target_symbol,
            &symbols,
        )?);
    }
    for site in loader_hook_sites
        .iter()
        .filter(|site| site.dynamic_dispatch)
    {
        let dispatcher = format!("dispatch_{}", site.name);
        let mut dispatch = loader_site(
            firmware,
            firmware_base,
            loader_base,
            site.address,
            usize::from(site.displaced_len),
            &dispatcher,
            &symbols,
        )?;
        dispatch["dynamic_dispatch"] = serde_json::json!(true);
        sites.push(dispatch);
    }
    let metadata = serde_json::json!({
        "model": model.label(),
        "base": format!("{loader_base:#x}"),
        "reserve_end": format!("{reserve_end:#x}"),
        "resident_limit": format!("{resident_limit:#x}"),
        "payload_length": template.len(),
        "patch_info_offset": symbol(&symbols, patch_compile::PATCH_INFO_SYMBOL)?
            .checked_sub(loader_base)
            .ok_or("identity record precedes the loader")?,
        "windows": windows.iter().map(|window| serde_json::json!({"payload_offset":window.payload_offset,"firmware_address":format!("{:#x}",window.firmware_address),"length":window.length})).collect::<Vec<_>>(),
        "sites": sites,
        "layout": crate::layout::unit_layout(
            &loader_hook_sites,
            &loader_registrations,
            &symbols,
            loader_base,
            true,
        )?,
    });
    Ok((template, windows, metadata))
}

fn preserved_instructions(
    firmware: &[u8],
    firmware_base: u32,
    address: u32,
    length: usize,
    strategy: u8,
) -> Result<Vec<(usize, usize)>, Box<dyn std::error::Error>> {
    if strategy == 1 {
        return Ok(vec![(0, 2)]);
    }
    if strategy == 3 {
        // PushCbz relocation decodes the opening PUSH and CBZ/CBNZ as a pair.
        // Keep both instructions intact in sentinel firmware so the
        // continuation generator sees the same prologue as the real build.
        return Ok(vec![(0, 4)]);
    }
    if strategy != 2 {
        return Ok(Vec::new());
    }
    let start = usize::try_from(
        address
            .checked_sub(firmware_base)
            .ok_or("site before image")?,
    )?;
    let displaced = firmware
        .get(start..start.checked_add(length).ok_or("site length overflow")?)
        .ok_or("site outside firmware")?;
    let mut preserved = Vec::new();
    let mut offset = 0;
    while offset + 4 <= displaced.len() {
        let first = u16::from_le_bytes(displaced[offset..offset + 2].try_into()?);
        let second = u16::from_le_bytes(displaced[offset + 2..offset + 4].try_into()?);
        if first & 0xf800 == 0xf000 && second & 0xd000 == 0xd000 {
            preserved.push((offset, offset + 4));
            offset += 4;
        } else {
            offset += 2;
        }
    }
    Ok(preserved)
}

/// One precompiled build unit: a patch's payload at one specific base
/// address, with verbatim displaced bytes removed, plus everything `patch-core::apply_patch`
/// needs once the browser fills in `windows` from the user's own upload.
struct Unit<'a> {
    name: &'a str,
    base: u32,
    template: Vec<u8>,
    windows: Vec<Window>,
    hooks: Vec<(u32, u32, usize)>, // (address, target, length)
    /// Offset of the payload's identity record from `base`.
    patch_info_offset: u32,
    knob_callback_offset: Option<u32>,
    workspaces: Vec<patch_core::startup::Workspace>,
    layout: patch_core::layout::UnitLayout,
}

/// Ties a unit builder's input and output lifetimes, which a closure
/// signature cannot name.
fn unit_builder<'a, F>(build: F) -> F
where
    F: Fn(&(&'a str, u32)) -> Result<Unit<'a>, Box<dyn std::error::Error>>,
{
    build
}

/// A patch's sources: its model folder when it has one.
fn patch_root(patches_dir: &Path, name: &str, model: Model) -> std::io::Result<PathBuf> {
    let root = patches_dir.join(package_name(name));
    let model_root = root.join(model.name());
    if model_root.join("src/payload.rs").is_file() {
        model_root
    } else {
        root
    }
    .canonicalize()
}

/// The payload length of every selection `l6patch` can install in this
/// model's firmware, and of the effect unit of every firmware effect map
/// (see [`effect_unit_label`]). A payload's length does not depend on its
/// base, so the case generator can lay out any firmware selection without
/// firmware.
fn payload_lengths(
    model: Model,
    source: &Path,
    patches_dir: &Path,
    output: &Path,
    base: u32,
) -> Result<BTreeMap<String, usize>, Box<dyn std::error::Error>> {
    let selections = patch_catalog()
        .iter()
        .filter(|package| {
            package.kind == PackageKind::Patch
                && package.firmware_models.contains(&model)
                && !builds_in_effect_unit(package)
        })
        .flat_map(|package| model_selections(package, model))
        .collect::<Vec<_>>();
    let mut lengths = super::parallel_map(&selections, |name| {
        let root = patch_root(patches_dir, name, model)?;
        let output = output.join(format!("length-{name}"));
        fs::create_dir_all(&output)?;
        let (payload, _) = compile(source, &root, &output, name, base)?;
        Ok((name.clone(), payload.len()))
    })?;
    let maps = firmware_effect_maps(patch_catalog(), model);
    lengths.extend(super::parallel_map(&maps, |effects| {
        let label = effect_unit_label(effects);
        let members = Plan::new(model, Delivery::Firmware, &[], effects)?.effect_unit()?;
        let roots = members
            .iter()
            .map(|name| Ok((name.as_str(), patch_root(patches_dir, name, model)?)))
            .collect::<Result<Vec<_>, std::io::Error>>()?;
        let roots = roots
            .iter()
            .map(|(name, root)| (*name, root.as_path()))
            .collect::<Vec<_>>();
        let output = output.join(format!("length-{}", label.replace([' ', '='], "-")));
        fs::create_dir_all(&output)?;
        let (payload, _) = compile_static_composed(
            source,
            &roots,
            effects,
            &output,
            crate::EFFECT_UNIT_NAME,
            base,
        )?;
        Ok((label, payload.len()))
    })?);
    Ok(lengths.into_iter().collect())
}

/// One model's templates and the payload length of each firmware selection.
type ModelTemplates = (
    Vec<serde_json::Value>,
    Vec<serde_json::Value>,
    BTreeMap<String, usize>,
);

/// Build all combinations the browser offers for one model, both with and
/// without the SD loader. Only the catalog differs between the models.
fn model_templates(
    model: Model,
    source: &Path,
    firmware: &[u8],
    patches_dir: &Path,
    scratch: &Path,
    templates_dir: &Path,
) -> Result<ModelTemplates, Box<dyn std::error::Error>> {
    struct PerPatch {
        root: PathBuf,
        rows: Vec<HookRow>,
        sentinel_source: PathBuf,
        value_to_address: HashMap<u8, u32>,
    }

    let output = scratch.join("compile-out");
    fs::create_dir_all(&output)?;
    let resolved_profiles = browser_profiles(model)?
        .iter()
        .map(|profile| Plan::new(model, Delivery::Browser, profile, &[]).map(|plan| plan.patches))
        .collect::<Result<Vec<_>, _>>()?;
    let supported: std::collections::BTreeSet<_> = resolved_profiles
        .iter()
        .flatten()
        .map(String::as_str)
        .collect();
    let firmware_base = model.main_base();
    let first_base = model.first_payload(firmware.len());
    // Each patch's hook rows and sentinel firmware are independent.
    let names = supported.iter().copied().collect::<Vec<_>>();
    let prepared = super::parallel_map(&names, |&name| {
        let root = patch_root(patches_dir, name, model)?;
        let output = output.join(format!("hooks-{name}"));
        fs::create_dir_all(&output)?;
        let rows = compile_hook_rows(source, &root, &output, name, firmware, firmware_base)?;
        let (sentinel, value_to_address) = build_sentinel_firmware(firmware, &rows, firmware_base);
        let sentinel_source = scratch.join(format!("{name}-sentinel"));
        fs::create_dir_all(&sentinel_source)?;
        fs::write(sentinel_source.join("main_firmware.bin"), &sentinel)?;
        Ok((
            name,
            PerPatch {
                root,
                rows,
                sentinel_source,
                value_to_address,
            },
        ))
    })?;
    let patches = prepared.into_iter().collect::<HashMap<_, _>>();

    // The resident loader's code does not depend on the set of static
    // features. Each loader profile still records its exact static selection.
    let (loader, _, loader_metadata) =
        build_loader_template(model, source, firmware, scratch, first_base)?;
    let loader_base = (first_base + loader.len() as u32 + 15) & !15;
    let mut units: HashMap<(&str, u32), Unit> = HashMap::new();
    let mut loader_manifest = Vec::new();
    for (mask, profile) in resolved_profiles.iter().enumerate() {
        let selected: Vec<_> = profile.iter().map(String::as_str).collect();
        let stem = format!("patch-loader-{}-{mask:03}-{first_base:08x}", model.label());
        let payload_file = format!("{stem}.bin");
        let metadata_file = format!("{stem}.json");
        fs::write(templates_dir.join(&payload_file), &loader)?;
        let mut meta = loader_metadata.clone();
        meta["name"] = serde_json::json!("patch-loader");
        meta["payload_file"] = serde_json::json!(payload_file);
        meta["static_patches"] = serde_json::json!(selected);
        fs::write(
            templates_dir.join(&metadata_file),
            serde_json::to_string_pretty(&meta)?,
        )?;
        loader_manifest.push(serde_json::json!({
            "model": model.label(),
            "base": format!("{first_base:#x}"),
            "metadata_file": metadata_file,
        }));
    }

    // A unit is one patch compiled at one base. Each profile is a chain: a
    // unit's base follows the unit before it, so chains advance in waves, and
    // each wave compiles every distinct unit whose base is known, in parallel.
    let build_unit = unit_builder(|&(name, base)| {
        let patch = &patches[name];
        let output = output.join(format!("{name}-{base:08x}"));
        fs::create_dir_all(&output)?;
        let (real, symbols) = compile(source, &patch.root, &output, name, base)?;
        let elf = output.join(format!("{name}.payload.elf"));
        let workspaces = patch_compile::startup_workspaces(&elf, base)?;
        let layout = crate::layout::unit_layout(
            &function_hook_sites(&elf)?,
            &hook_registrations(&symbols)?,
            &symbols,
            base,
            false,
        )?;
        let (sentinel, _) =
            compile_sentinel(&patch.sentinel_source, &patch.root, &output, name, base)?;
        let windows = find_windows(&real, &sentinel, &patch.value_to_address)?;
        let mut template = real.clone();
        for window in &windows {
            template[window.payload_offset..window.payload_offset + window.length].fill(0);
        }
        // Never ship original firmware bytes. Verify the template can
        // be reconstructed exactly from the user's verified upload.
        let mut reconstructed = template.clone();
        for window in &windows {
            let start = (window.firmware_address - firmware_base) as usize;
            reconstructed[window.payload_offset..window.payload_offset + window.length]
                .copy_from_slice(&firmware[start..start + window.length]);
        }
        if reconstructed != real {
            return Err(format!(
                "{model:?} {name} at {base:#x}: template does not reconstruct payload"
            )
            .into());
        }
        let hooks = patch
            .rows
            .iter()
            .map(|row| Ok((row.address, symbol(&symbols, &row.symbol)?, row.length)))
            .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
        let patch_info_offset = symbol(&symbols, patch_compile::PATCH_INFO_SYMBOL)?
            .checked_sub(base)
            .ok_or("identity record precedes the payload")?;
        let knob_callback_offset = if name == "knob-dialog" {
            Some(
                symbol(&symbols, "knob_dialog_display_tick")?
                    .checked_sub(base)
                    .ok_or("knob callback precedes payload")?,
            )
        } else {
            None
        };
        Ok(Unit {
            name,
            base,
            template,
            windows,
            hooks,
            patch_info_offset,
            knob_callback_offset,
            workspaces,
            layout,
        })
    });
    let mut chains = resolved_profiles
        .iter()
        .flat_map(|profile| {
            [first_base, loader_base].map(|base| (profile.iter().map(String::as_str), base))
        })
        .map(|(names, base)| (names.collect::<Vec<_>>(), 0, base))
        .collect::<Vec<_>>();
    loop {
        for (names, next, base) in &mut chains {
            while let Some(unit) = names.get(*next).and_then(|name| units.get(&(*name, *base))) {
                *base = (*base + unit.template.len() as u32 + 15) & !15;
                *next += 1;
            }
        }
        let wanted = chains
            .iter()
            .filter_map(|(names, next, base)| names.get(*next).map(|name| (*name, *base)))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if wanted.is_empty() {
            break;
        }
        for unit in super::parallel_map(&wanted, build_unit)? {
            units.insert((unit.name, unit.base), unit);
        }
    }

    let lengths = payload_lengths(model, source, patches_dir, &output, first_base)?;
    let mut units: Vec<_> = units.into_values().collect();
    units.sort_by_key(|unit| (unit.name, unit.base));
    for unit in &units {
        if lengths.get(unit.name) != Some(&unit.template.len()) {
            return Err(format!(
                "{model:?} {name} at {base:#x} is {len} bytes, not its recorded {recorded:?}",
                name = unit.name,
                base = unit.base,
                len = unit.template.len(),
                recorded = lengths.get(unit.name),
            )
            .into());
        }
    }
    let mut unit_manifest = Vec::new();
    for unit in units {
        let stem = match model {
            Model::L6 => format!("{}-l6-{:08x}", unit.name, unit.base),
            Model::L6max => format!("{}-{:08x}", unit.name, unit.base),
        };
        let payload_file = format!("{stem}.bin");
        let metadata_file = format!("{stem}.json");
        let windows: Vec<_> = unit
            .windows
            .iter()
            .map(|window| {
                serde_json::json!({
                    "payload_offset": window.payload_offset,
                    "firmware_address": format!("{:#x}", window.firmware_address),
                    "length": window.length,
                })
            })
            .collect();
        let hooks: Vec<_> = unit
            .hooks
            .iter()
            .zip(&patches[unit.name].rows)
            .map(|((address, target, length), row)| {
                let mut hook = serde_json::json!({
                    "address": format!("{address:#x}"),
                    "target": format!("{target:#x}"),
                    "length": length,
                    "symbol": row.symbol,
                    "continuation_site": row.continuation_site,
                    "continuation_handler": row.continuation_handler,
                    "continuation_slot_offset": row.continuation_slot_offset,
                });
                if row.absolute {
                    hook["absolute"] = serde_json::json!(true);
                }
                hook
            })
            .collect();
        let mut metadata = serde_json::json!({
            "name": unit.name,
            "model": model.label(),
            "base": format!("{:#x}", unit.base),
            "payload_file": payload_file,
            "payload_length": unit.template.len(),
            "windows": windows,
            "hooks": hooks,
            "patch_info_offset": unit.patch_info_offset,
            "window_byte_total": unit.windows.iter().map(|window| window.length).sum::<usize>(),
        });
        if !unit.workspaces.is_empty() {
            metadata["workspaces"] = serde_json::json!(unit.workspaces);
        }
        if let Some(offset) = unit.knob_callback_offset {
            metadata["knob_callback_offset"] = serde_json::json!(offset);
        }
        metadata["layout"] = serde_json::to_value(&unit.layout)?;
        fs::write(templates_dir.join(&payload_file), &unit.template)?;
        fs::write(
            templates_dir.join(&metadata_file),
            serde_json::to_string_pretty(&metadata)?,
        )?;
        unit_manifest.push(serde_json::json!({
            "name": unit.name, "model": model.label(), "base": format!("{:#x}", unit.base),
            "metadata_file": metadata_file,
        }));
        println!("{stem}: {} payload bytes", unit.template.len());
    }
    Ok((unit_manifest, loader_manifest, lengths))
}

/// Regenerate the browser templates from locally supplied stock firmware.
pub(crate) fn generate(
    l6max_source: &Path,
    l6_source: &Path,
    fingerprint: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let patches_dir = root.join("../../patches");
    let templates_dir = root.join("../patch-wasm/templates");
    let scratch =
        std::env::temp_dir().join(format!("l6patch-prebuilt-templates-{}", std::process::id()));
    let staged = scratch.join("templates");
    fs::create_dir_all(&staged)?;
    let mut units = Vec::new();
    let mut loaders = Vec::new();
    let mut digests = Vec::new();
    let mut lengths = BTreeMap::new();
    for (model, source) in [(Model::L6max, l6max_source), (Model::L6, l6_source)] {
        let source = source.canonicalize()?;
        let firmware = fs::read(source.join("main_firmware.bin"))?;
        verify_firmware_for(model, &firmware)?;
        digests.push(format!("{:x}", Sha256::digest(&firmware)));
        let (model_units, model_loaders, model_lengths) = model_templates(
            model,
            &source,
            &firmware,
            &patches_dir,
            &scratch.join(model.name()),
            &staged,
        )?;
        units.extend(model_units);
        loaders.extend(model_loaders);
        lengths.insert(model.label(), model_lengths);
    }
    fs::write(
        staged.join("manifest.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "source_firmware_sha256": digests[0],
            "l6_source_firmware_sha256": digests[1],
            "generator_source_sha256": fingerprint,
            "units": units,
            "loaders": loaders,
            "payload_lengths": lengths,
        }))?,
    )?;
    // Keep the last set intact if a model fails to compile or verify.
    fs::create_dir_all(&templates_dir)?;
    for entry in fs::read_dir(&templates_dir)? {
        let entry = entry?;
        if entry
            .path()
            .extension()
            .is_some_and(|ext| ext == "bin" || ext == "json")
            && !staged.join(entry.file_name()).is_file()
        {
            fs::remove_file(entry.path())?;
        }
    }
    for entry in fs::read_dir(&staged)? {
        let entry = entry?;
        fs::copy(entry.path(), templates_dir.join(entry.file_name()))?;
    }
    fs::remove_dir_all(&scratch)?;
    println!(
        "Wrote {} feature units and {} loader templates (Zoom-byte-free) to {}",
        units.len(),
        loaders.len(),
        templates_dir.display()
    );
    Ok(())
}
