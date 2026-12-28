//! Building a case's fixture: patched firmware, SD bundle, state and card.
use crate::{
    address::{Address, Kind},
    cache,
    config::Config,
    hashing::hash_sparse,
    nodes::{Nodes, Tree},
    plan::{Boot, Bundle, Loader, Planned},
};
use l6fw::Model;
use l6max_host::engine::Options;
use serde_json::{Value, json};
use smoke_core::{Scenario, fixture_layout as layout};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

/// What a case's fixture was built from, written to `inputs.json`. The
/// identity record in `results.json` is read from it.
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Inputs {
    pub(crate) fixture: String,
    pub(crate) model: Model,
    /// SHA-256 of every unpacked firmware file, by name.
    pub(crate) firmware: BTreeMap<String, String>,
    pub(crate) package_sha256: Option<String>,
    pub(crate) patches: Vec<String>,
    pub(crate) sd_patches: Option<Vec<String>>,
    pub(crate) effect_replacements: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) firmware_effect_replacements: BTreeMap<String, String>,
    pub(crate) installed_patches: Vec<String>,
    pub(crate) installed_sd_patches: Vec<String>,
    pub(crate) sd_bundle_mode: Option<String>,
    pub(crate) sd_patch_set_sha256: Option<String>,
    pub(crate) update_package_sha256: Option<String>,
    /// Derived update bytes placed on the case-local card, when present.
    pub(crate) update_card_package_sha256: Option<String>,
    pub(crate) update_report_sha256: Option<String>,
    pub(crate) verify_firmware: Option<BTreeMap<String, String>>,
    /// The state spec's hash, resolved form and the report of applying it.
    pub(crate) state_spec: Option<Value>,
    /// The card the fixture built, before case options apply.
    pub(crate) sd_sha256: Option<String>,
    pub(crate) audio_device: String,
    pub(crate) qemu_sha256: String,
    /// What the case actually ran with, once its options apply.
    #[serde(flatten)]
    pub(crate) execution: Option<Execution>,
}

/// The card and state a case runs with after `volatile` and `no_sd` apply.
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Execution {
    #[serde(rename = "execution_spec_state")]
    pub(crate) spec_state: bool,
    #[serde(rename = "execution_volatile")]
    pub(crate) volatile: bool,
    #[serde(rename = "execution_no_sd")]
    pub(crate) no_sd: bool,
    #[serde(rename = "execution_sd_sha256")]
    pub(crate) sd_sha256: Option<String>,
    /// SHA-256 of every state file, by path.
    #[serde(rename = "execution_state_sha256")]
    pub(crate) state_sha256: Option<BTreeMap<String, String>>,
}

/// What one case runs from: the configured firmware and its scenario's declarations.
#[derive(Clone)]
pub(crate) struct Fixture {
    pub(crate) name: String,
    pub(crate) model: Model,
    pub(crate) firmware_package: Option<PathBuf>,
    pub(crate) patches: Vec<String>,
    pub(crate) installed_patches: Vec<String>,
    pub(crate) installed_sd_patches: Vec<String>,
    pub(crate) sd_patches: Option<Vec<String>>,
    /// Effect replacements in the SD bundle.
    pub(crate) effect_replacements: BTreeMap<String, String>,
    /// Effect replacements in the firmware build, with `patches`.
    pub(crate) firmware_effect_replacements: BTreeMap<String, String>,
    pub(crate) sd_bundle_mode: Option<String>,
    pub(crate) state_spec: Option<PathBuf>,
    pub(crate) card_spec: Option<PathBuf>,
    pub(crate) audio_device: Option<String>,
    pub(crate) audio_input: Vec<smoke_core::AudioInput>,
    pub(crate) gdb: bool,
}
pub(crate) fn audio_device_spec(fixture: &Fixture, logs: &Path) -> String {
    fixture
        .audio_device
        .as_deref()
        .unwrap_or("driver=none,id=l6-audio")
        .replace("{logs}", &logs.display().to_string())
}
pub(crate) fn gdb_socket_path(logs: &Path) -> PathBuf {
    smoke_core::devices::gdb_socket_path(logs, "main")
}
/// The fixture for a case, from the configured firmware and the case's scenario.
/// Cases without a scenario boot from the completed-setup state and an empty card.
pub(crate) fn case_fixture(
    config: &Config,
    model: Model,
    case_id: &str,
    scenario: Option<&Scenario>,
) -> Result<Fixture, String> {
    let firmware = config
        .firmware
        .get(&model)
        .ok_or_else(|| format!("no firmware package configured for {model}"))?;
    let (state, card) = match scenario {
        Some(scenario) => (scenario.state.as_deref(), scenario.card.as_deref()),
        None => (Some("setup-complete"), Some("empty")),
    };
    Ok(Fixture {
        name: case_id.into(),
        model,
        firmware_package: Some(firmware.clone()),
        patches: scenario.map_or_else(Vec::new, |s| s.patches.clone()),
        installed_patches: scenario.map_or_else(Vec::new, |s| s.installed_patches.clone()),
        installed_sd_patches: scenario.map_or_else(Vec::new, |s| s.installed_sd_patches.clone()),
        sd_patches: scenario.and_then(|s| s.sd_patches.clone()),
        effect_replacements: scenario.map_or_else(BTreeMap::new, |s| {
            s.sd_effect_replacements().into_iter().collect()
        }),
        firmware_effect_replacements: scenario.map_or_else(BTreeMap::new, |s| {
            s.firmware_effect_replacements().into_iter().collect()
        }),
        sd_bundle_mode: scenario.and_then(|s| s.sd_bundle_mode.clone()),
        state_spec: state.map(|name| crate::catalog::state_spec(model, name)),
        card_spec: card.map(crate::catalog::card_spec),
        audio_device: scenario.and_then(|s| s.audio_device.clone()),
        audio_input: scenario.map_or_else(Vec::new, |s| s.audio_input.clone()),
        gdb: scenario.is_some_and(|s| s.gdb),
    })
}

/// A case's fixture in its directory, and what `inputs.json` records of it.
pub(crate) struct Materialized {
    pub(crate) options: Options,
    pub(crate) inputs: Inputs,
    /// The card the fixture built and its hash.
    pub(crate) card: Option<(PathBuf, String)>,
    /// The state directory and its files' hashes.
    pub(crate) state: (PathBuf, Arc<BTreeMap<String, String>>),
}

/// Write a planned case's fixture into `dir`: the copies the case's process
/// reads, its own state and card, and its engine options. Hashes come from
/// the plan's node outputs; only what the case builds itself is hashed here.
pub(crate) fn materialize(
    config: &Config,
    nodes: &Nodes,
    planned: &Planned,
    case_no_sd: bool,
    dir: &Path,
    stages: &crate::report::StageRecorder,
) -> Result<Materialized, String> {
    let fixture = &planned.fixture;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let write_log = |name: &str, mode: &str| {
        fs::write(dir.join(name), format!("l6patch {mode} build succeeded\n"))
            .map_err(|e| e.to_string())
    };
    let mut sd_bundle = None;
    if let Some(sd) = &planned.sd {
        let _timer = stages.start(crate::report::Stage::SdPatch);
        // `smoke-core` reads the stock image from the case's `sd-stock-firmware`
        // to locate the loader's edits, so each SD case keeps its own copy.
        cache::copy_tree(&sd.stock.path, &dir.join(layout::SD_STOCK_FIRMWARE))?;
        let loader = dir.join(layout::LOADER_BUILD);
        match &sd.loader {
            Loader::Browser(patched) => {
                fs::create_dir_all(&loader).map_err(|e| e.to_string())?;
                fs::copy(
                    &patched.package.path,
                    loader.join(fixture.model.package_file_name()),
                )
                .map_err(|e| e.to_string())?;
                fs::write(
                    loader.join(layout::PATCH_REPORT),
                    serde_json::to_vec_pretty(&patched.report.value).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
            }
            Loader::Built(built) => {
                cache::copy_tree(&built.dir, &loader)?;
                write_log("patch-loader-build.log", "PatchLoader")?;
            }
        }
        // The case boots the loader build; its report identifies that MAIN.
        fs::copy(
            loader.join(layout::PATCH_REPORT),
            dir.join(layout::FIRMWARE_REPORT),
        )
        .map_err(|e| e.to_string())?;
        if let Some((bundle, _)) = &sd.bundle {
            let target = dir.join(layout::SD_BUNDLE_BUILD);
            match bundle {
                Bundle::Built(built) => {
                    cache::copy_tree(&built.dir, &target)?;
                    write_log("sd-patches-build.log", "Module")?;
                }
                Bundle::Hosted { built, symbols } => {
                    cache::copy_tree(&built.dir, &target)?;
                    if *symbols {
                        write_log("sd-patches-build.log", "Module")?;
                    }
                }
            }
            sd_bundle = Some(target.join("PATCHES"));
        }
    }
    let timer = stages.start(crate::report::Stage::Firmware);
    let (firmware, selected_package) = match &planned.boot {
        Boot::Package if planned.sd.is_some() => (
            planned.unpacked.path.clone(),
            dir.join(layout::LOADER_BUILD)
                .join(fixture.model.package_file_name()),
        ),
        // Stock firmware is booted read-only from the run's shared unpack.
        Boot::Package => (planned.unpacked.path.clone(), planned.package.path.clone()),
        Boot::Browser(_) | Boot::Built(_) => {
            let package = match &planned.boot {
                Boot::Browser(patched) => {
                    let copy = dir.join("patched-firmware.bin");
                    fs::copy(&patched.package.path, &copy).map_err(|e| e.to_string())?;
                    copy
                }
                Boot::Built(built) => {
                    let build = dir.join("firmware-build");
                    cache::copy_tree(&built.dir, &build)?;
                    build.join(fixture.model.package_file_name())
                }
                Boot::Package => unreachable!(),
            };
            let report_bytes =
                serde_json::to_vec_pretty(&planned.report.as_ref().unwrap().value).unwrap();
            fs::write(dir.join(layout::FIRMWARE_REPORT), &report_bytes)
                .map_err(|e| e.to_string())?;
            let output = dir.join("firmware");
            cache::copy_tree(&planned.unpacked.path, &output)?;
            fs::write(output.join("patch.json"), &report_bytes).map_err(|e| e.to_string())?;
            (output, package)
        }
    };
    let booted = Tree {
        path: firmware.clone(),
        files: planned.firmware.clone(),
        digest: planned.booted.digest.clone(),
        node: planned.booted.node.clone().unwrap_or_default(),
        outputs: planned.unpacked.outputs.clone(),
    };
    let update_package = planned
        .update
        .as_ref()
        .map(|_| dir.join(layout::PATCHED_UPDATE));
    if let (Some(patched), Some(update)) = (&planned.update, &update_package) {
        let _timer = stages.start(crate::report::Stage::UpdatePackage);
        fs::copy(&patched.package.path, update).map_err(|e| e.to_string())?;
        // The post-update checks locate the installed hooks from the report
        // that sits beside the package.
        fs::write(
            update.with_extension("json"),
            serde_json::to_vec_pretty(&patched.report.value).unwrap(),
        )
        .map_err(|e| e.to_string())?;
    }
    drop(timer);
    let timer = stages.start(crate::report::Stage::State);
    let state = dir.join("state");
    fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    // A spec edits the disposable copy: seed missing NOR from the selected
    // firmware, commit settings with the firmware's bank protocol, and write
    // the panel RTC/flash it declares.
    // Match the same stock settings across all website profiles. In
    // particular, config-loader changes the settings worker's code guard,
    // but starts from the same stock banks on a real firmware upgrade.
    let mut state_files = Arc::new(BTreeMap::new());
    let state_spec = match &fixture.state_spec {
        None => None,
        Some(path) => {
            let at = |subject: String| Address::artifact(Kind::Flash, fixture.model, subject);
            let name = spec_name(path, fixture.model);
            let seed = if crate::patch_matrix::is_generated(&fixture.name) {
                nodes.unpack(
                    crate::nodes::Mode::Build,
                    &planned.stock,
                    Address::artifact(Kind::Firmware, fixture.model, "stock"),
                )?
            } else {
                booted.clone()
            };
            let spec = crate::nodes::StateSpec::load(nodes, path)?;
            let built = nodes.state(&spec, &seed, at(name.clone()))?;
            let tree = if seed.path != booted.path {
                nodes.reseed(&built.tree, &booted, at(format!("{name}.reseeded")))?
            } else {
                built.tree.clone()
            };
            cache::copy_tree(&tree.path, &state)?;
            state_files = tree.files;
            Some(
                json!({"sha256": spec.sha256, "resolved": spec.resolved, "applied": built.applied}),
            )
        }
    };
    let audio_device = audio_device_spec(fixture, dir);
    let mut args = vec![
        "--no-auto-setup".into(),
        "--qemu".into(),
        config.qemu.clone().into_os_string(),
        "--firmware-dir".into(),
        firmware.clone().into_os_string(),
        "--state-dir".into(),
        state.clone().into_os_string(),
        "--logs".into(),
        dir.as_os_str().to_owned(),
        "--audio-device".into(),
        audio_device.clone().into(),
    ];
    if fixture.gdb {
        args.extend(["--gdb-socket".into(), gdb_socket_path(dir).into_os_string()]);
    }
    if let Some(speed) = config.hle_speed {
        args.extend(["--hle-speed".into(), speed.to_string().into()]);
    }
    drop(timer);
    let fixture = &Fixture {
        card_spec: if case_no_sd {
            None
        } else {
            fixture.card_spec.clone()
        },
        ..fixture.clone()
    };
    let timer = stages.start(crate::report::Stage::Card);
    let card_image = if let Some(spec) = &fixture.card_spec {
        let target = dir.join("card.img");
        let mut card = sd_image::spec::CardSpec::load_for(spec, fixture.model.name())?;
        if let Some(bundle_dir) = &sd_bundle
            && fixture.sd_bundle_mode.as_deref() != Some("absent")
        {
            let mut files = fs::read_dir(bundle_dir)
                .map_err(|e| format!("could not enumerate patch output directory: {e}"))?
                .map(|entry| entry.map_err(|e| e.to_string()))
                .collect::<Result<Vec<_>, _>>()?;
            files.sort_by_key(|entry| entry.file_name());
            if fixture.sd_bundle_mode.as_deref() == Some("ordered-chain") {
                let report: serde_json::Value = serde_json::from_slice(
                    &fs::read(bundle_dir.parent().unwrap().join("patch.json"))
                        .map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let filename = report["patches"][0]["file"]
                    .as_str()
                    .and_then(|path| Path::new(path).file_name())
                    .ok_or("dynamic module report has no output filename")?;
                let original = fs::read(bundle_dir.join(filename)).map_err(|e| e.to_string())?;
                let pass_through = report["patches"][0]["pass_through_entry_offset"]
                    .as_u64()
                    .or_else(|| report["patches"][0]["pass_through_entry_offsets"][0].as_u64())
                    .ok_or("dynamic module report has no pass-through entry")?
                    as u32;
                let pass_through_module = edit_module(&original, |module| {
                    let [hook] = &mut module.hooks[..] else {
                        return Err("ordered-chain fixture expects one dynamic hook".into());
                    };
                    hook.entry_offset = pass_through;
                    // A second package, so the loader chains both copies rather
                    // than keeping one of two identical packages.
                    set_identity(module, Some("chain-first"), None)
                })?;
                let first_path = dir.join(layout::CHAIN_FIRST);
                let second_path = dir.join("sd-chain-second.BIN");
                fs::write(&first_path, pass_through_module).map_err(|e| e.to_string())?;
                fs::write(&second_path, original).map_err(|e| e.to_string())?;
                // Insert in reverse order so the firmware must sort by numeric prefix.
                card.file.push(sd_image::spec::File {
                    path: "PATCHES/10-SECOND.BIN".into(),
                    content: sd_image::spec::Content::Copy(second_path),
                });
                card.file.push(sd_image::spec::File {
                    path: "PATCHES/2-FIRST.BIN".into(),
                    content: sd_image::spec::Content::Copy(first_path),
                });
            } else if let Some(copy) = match fixture.sd_bundle_mode.as_deref() {
                // A second, identical file of the same module; it loads once.
                Some("duplicate-module") => Some(("PATCHES/99-COPY.BIN", None)),
                // An older version that loads first; the newer one wins.
                Some("older-module") => Some(("PATCHES/01-OLD.BIN", Some("0.0.1"))),
                // A multi-package module twice: neither copy loads.
                Some("duplicate-bundle") => Some(("PATCHES/99-COPY.BIN", None)),
                _ => None,
            } {
                let (path, version) = copy;
                let first = files.first().ok_or("empty SD patch directory")?;
                let original = fs::read(first.path()).map_err(|e| e.to_string())?;
                let bytes = if version.is_some() {
                    edit_module(&original, |module| set_identity(module, None, version))?
                } else {
                    original
                };
                let copied = dir.join("sd-duplicate.BIN");
                fs::write(&copied, bytes).map_err(|e| e.to_string())?;
                card.file.push(sd_image::spec::File {
                    path: path.into(),
                    content: sd_image::spec::Content::Copy(copied),
                });
            } else if fixture.sd_bundle_mode.as_deref() == Some("corrupt-first") {
                let first = files.first().ok_or("empty SD patch directory")?;
                let mut bytes = fs::read(first.path()).map_err(|e| e.to_string())?;
                *bytes.last_mut().ok_or("empty SD patch")? ^= 1;
                let corrupt = dir.join("sd-corrupt-first.BIN");
                fs::write(&corrupt, bytes).map_err(|e| e.to_string())?;
                card.file.push(sd_image::spec::File {
                    path: "PATCHES/AAA.BIN".into(),
                    content: sd_image::spec::Content::Copy(corrupt),
                });
            } else if fixture.sd_bundle_mode.as_deref() == Some("composed-module") {
                let report: serde_json::Value = serde_json::from_slice(
                    &fs::read(bundle_dir.parent().unwrap().join("patch.json"))
                        .map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let module = report["patches"]
                    .as_array()
                    .and_then(|patches| patches.first())
                    .ok_or("composed module report has no module")?;
                let members = module["members"]
                    .as_array()
                    .ok_or("composed module report has no members")?;
                if !fixture.effect_replacements.is_empty() {
                    let effect_modules = members
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .filter(|member| *member == "efx-plateau" || *member == "efx-velvet")
                        .count();
                    if !members.iter().any(|member| member == "efx-loader")
                        || !members.iter().any(|member| member == "knob-dialog")
                        || effect_modules == 0
                    {
                        return Err("effect replacement bundle is missing the router, knob dialog, or selected effect modules".into());
                    }
                } else if members.is_empty() {
                    return Err("composed module report has no package members".into());
                }
                let file = module["file"]
                    .as_str()
                    .ok_or("composed module has no output path")?;
                card.file.push(sd_image::spec::File {
                    path: file.into(),
                    content: sd_image::spec::Content::Copy(
                        bundle_dir.join(
                            Path::new(file)
                                .file_name()
                                .ok_or("composed module path has no filename")?,
                        ),
                    ),
                });
            }
            for entry in files {
                if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
                    continue;
                }
                if fixture.sd_bundle_mode.as_deref() == Some("ordered-chain") {
                    continue;
                }
                if fixture.sd_bundle_mode.as_deref() == Some("composed-module") {
                    continue;
                }
                let filename = entry.file_name().to_string_lossy().into_owned();
                let source = if fixture.sd_bundle_mode.as_deref() == Some("corrupt") {
                    let mut bytes = fs::read(entry.path()).map_err(|e| e.to_string())?;
                    *bytes.last_mut().ok_or("empty SD patch")? ^= 1;
                    let corrupt = dir.join(format!("sd-corrupt-{filename}"));
                    fs::write(&corrupt, bytes).map_err(|e| e.to_string())?;
                    corrupt
                } else {
                    entry.path()
                };
                card.file.push(sd_image::spec::File {
                    path: format!("PATCHES/{filename}"),
                    content: sd_image::spec::Content::Copy(source),
                });
            }
        }
        // `copy` paths in a card spec are from the repository root.
        let base = l6max_host::paths::repository_root();
        let hash = if nodes.cache().clones() {
            let name = fixture
                .card_spec
                .as_deref()
                .map_or_else(|| "empty".into(), |path| spec_name(path, fixture.model));
            let built = nodes.card(
                &card,
                base,
                Address::artifact(Kind::Card, fixture.model, name),
            )?;
            fs::copy(&built.path, &target).map_err(|e| e.to_string())?;
            built.sha256
        } else {
            // Elsewhere a copy would not stay sparse: each case builds its own.
            card.build(&target, base).map_err(|e| e.to_string())?;
            let _hash_timer = stages.start(crate::report::Stage::CardHash);
            hash_sparse(&target)?
        };
        args.extend(["--sd-image".into(), target.clone().into_os_string()]);
        Some((target, hash))
    } else {
        if sd_bundle.is_some() {
            return Err("SD patch bundle requires a card spec".into());
        }
        args.push("--no-sd".into());
        None
    };
    drop(timer);
    let timer = stages.start(crate::report::Stage::FixtureInputs);
    args.extend([
        "--firmware-package".into(),
        selected_package.into_os_string(),
    ]);
    if let Some(package) = &update_package {
        args.extend(["--update-package".into(), package.clone().into_os_string()]);
    }
    for patch in &fixture.installed_patches {
        args.extend(["--patch".into(), patch.into()]);
    }
    for patch in &fixture.installed_sd_patches {
        args.extend(["--sd-patch".into(), patch.into()]);
    }
    let options = Options::parse_args(args)?;
    let (patches, sd_patch_set_sha256) = match &planned.sd {
        // The loader replaces the firmware patches of an SD case.
        Some(sd) => (
            Vec::new(),
            sd.bundle.as_ref().map(|(_, digest)| digest.clone()),
        ),
        None => (fixture.patches.clone(), None),
    };
    let inputs = Inputs {
        fixture: fixture.name.clone(),
        model: fixture.model,
        firmware: (*planned.firmware).clone(),
        package_sha256: Some(planned.package.sha256.clone()),
        patches,
        sd_patches: fixture.sd_patches.clone(),
        effect_replacements: fixture.effect_replacements.clone(),
        firmware_effect_replacements: fixture.firmware_effect_replacements.clone(),
        installed_patches: fixture.installed_patches.clone(),
        installed_sd_patches: fixture.installed_sd_patches.clone(),
        sd_bundle_mode: fixture.sd_bundle_mode.clone(),
        sd_patch_set_sha256,
        update_package_sha256: planned.update.as_ref().map(|p| p.package.sha256.clone()),
        update_card_package_sha256: None,
        update_report_sha256: None,
        verify_firmware: None,
        state_spec,
        sd_sha256: card_image.as_ref().map(|(_, hash)| hash.clone()),
        audio_device,
        qemu_sha256: config.qemu_sha256.clone(),
        execution: None,
    };
    drop(timer);
    Ok(Materialized {
        options,
        inputs,
        card: card_image,
        state: (state, state_files),
    })
}

pub(crate) fn engine_args(options: &Options) -> Vec<String> {
    let mut result = vec![
        "--no-auto-setup".into(),
        "--qemu".into(),
        options.qemu.as_ref().unwrap().display().to_string(),
        "--firmware-dir".into(),
        options.firmware_dir.display().to_string(),
        "--logs".into(),
        options.logs.display().to_string(),
        "--audio-device".into(),
        options.audio_device.clone().unwrap(),
    ];
    if let Some(socket) = &options.gdb_socket {
        result.extend(["--gdb-socket".into(), socket.display().to_string()]);
    }
    if let Some(state) = &options.state_dir {
        result.extend(["--state-dir".into(), state.display().to_string()]);
    } else {
        result.push("--volatile".into());
    }
    if let Some(card) = &options.sd_image {
        result.extend(["--sd-image".into(), card.display().to_string()]);
    } else {
        result.push("--no-sd".into());
    }
    if let Some(package) = &options.firmware_package {
        result.extend(["--firmware-package".into(), package.display().to_string()]);
    }
    if let Some(package) = &options.update_package {
        result.extend(["--update-package".into(), package.display().to_string()]);
    }
    for patch in options.patches.iter().flatten() {
        result.extend(["--patch".into(), patch.clone()]);
    }
    for patch in options.sd_patches.iter().flatten() {
        result.extend(["--sd-patch".into(), patch.clone()]);
    }
    if options.update_bootloader {
        result.push("--update-bootloader".into());
    }
    if options.usb_enabled {
        result.push("--usb".into());
    }
    if options.usb_cable_at_start {
        result.push("--usb-cable-at-start".into());
    }
    if options.midi_enabled {
        result.push("--midi".into());
    }
    if options.trace_sd {
        result.push("--trace-sd".into());
    }
    if options.start_paused {
        result.push("--start-paused".into());
    }
    if let Some(speed) = options.hle_speed {
        result.extend(["--hle-speed".into(), speed.to_string()]);
    }
    result
}
/// Build persistent state by running a semantic headless scenario on an isolated device.
pub(crate) fn expand(value: &str, options: &Options) -> String {
    let mut text = value
        .replace(
            "{firmware_dir}",
            &options.firmware_dir.display().to_string(),
        )
        .replace("{logs}", &options.logs.display().to_string())
        .replace(
            "{qemu}",
            &options.qemu.as_ref().unwrap().display().to_string(),
        );
    if let Some(package) = &options.firmware_package {
        text = text.replace("{package}", &package.display().to_string());
    }
    text
}

/// A state or card spec's name from its file, without the model prefix
/// state specs carry, for an address.
fn spec_name(path: &Path, model: Model) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    stem.strip_prefix(&format!("{}-", model.name()))
        .map_or(stem.clone(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env,
        time::{SystemTime, UNIX_EPOCH},
    };
    static NEXT_TEMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    fn temp() -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!(
            "l6test-unit-{}-{stamp}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    #[ignore = "requires L6_SD_TEST_PACKAGE and L6_SD_TEST_MODEL"]
    fn builds_sd_fixture_from_local_firmware() {
        let model: Model = env::var("L6_SD_TEST_MODEL")
            .expect("set L6_SD_TEST_MODEL")
            .parse()
            .unwrap();
        let package =
            PathBuf::from(env::var_os("L6_SD_TEST_PACKAGE").expect("set L6_SD_TEST_PACKAGE"));
        let selected = env::var("L6_SD_TEST_PATCHES")
            .unwrap_or_else(|_| "midi-sync".into())
            .split(',')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let static_patches = env::var("L6_SD_TEST_STATIC")
            .ok()
            .map(|s| s.split(',').map(str::to_owned).collect())
            .unwrap_or_default();
        let dir = temp();
        let fixture = Fixture {
            name: "sd-fixture".into(),
            model,
            firmware_package: Some(package),
            patches: static_patches,
            installed_patches: vec![],
            installed_sd_patches: vec![],
            sd_patches: Some(selected.clone()),
            effect_replacements: BTreeMap::new(),
            firmware_effect_replacements: BTreeMap::new(),
            sd_bundle_mode: None,
            state_spec: None,
            card_spec: Some(crate::catalog::card_spec("empty")),
            audio_device: None,
            audio_input: vec![],
            gdb: false,
        };
        let cache = crate::cache::RunCache::new(dir.join("cache"));
        let pins = crate::pins::Pins::default();
        let tools = crate::tools::Tools::for_tests();
        let nodes = Nodes::new(&cache, &pins, &tools, None, &dir);
        let case = crate::catalog::Case {
            campaign: vec![],
            expected_failure: vec![],
            id: "sd-fixture".into(),
            suites: vec![],
            models: vec![model],
            scenario: None,
            environment: BTreeMap::new(),
            gui: false,
            volatile: false,
            no_sd: false,
            blocked: None,
            wall_timeout_s: 1,
        };
        let planned = crate::plan::plan(&nodes, crate::nodes::Mode::Build, &fixture, &case, None)
            .map_err(|error| error.message)
            .unwrap()
            .unwrap();
        let (Bundle::Built(bundle), _) = planned.sd.as_ref().unwrap().bundle.clone().unwrap()
        else {
            panic!("an l6patch bundle");
        };
        let patch_dir = bundle.dir.join("PATCHES");
        let report: serde_json::Value = serde_json::from_slice(
            &fs::read(patch_dir.parent().unwrap().join("patch.json")).unwrap(),
        )
        .unwrap();
        let filename = report["patches"][0]["file"]
            .as_str()
            .and_then(|path| Path::new(path).file_name())
            .unwrap();
        let patch_file = patch_dir.join(filename);
        let bytes = fs::read(&patch_file).unwrap();
        patch_abi::dynamic::Module::decode(&bytes).unwrap();
        let package = &planned.package.path;
        let unpacked = dir.join("verify-loader");
        l6fw::unpack(package, &unpacked).unwrap();
        let spec = fixture.card_spec.as_ref().unwrap();
        let mut card = sd_image::spec::CardSpec::load_for(spec, fixture.model.name()).unwrap();
        let patch_path = format!("PATCHES/{}", filename.to_string_lossy());
        card.file.push(sd_image::spec::File {
            path: patch_path.clone(),
            content: sd_image::spec::Content::Copy(patch_file),
        });
        let image = dir.join("card.img");
        card.build(&image, spec.parent().unwrap()).unwrap();
        assert!(sd_image::entry_exists(&image, &patch_path).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn fixture_audio_backend_resolves_the_case_artifact_directory() {
        let fixture = Fixture {
            name: "l6-recorder-playback".into(),
            model: Model::L6,
            firmware_package: None,
            patches: vec![],
            installed_patches: vec![],
            installed_sd_patches: vec![],
            sd_patches: None,
            effect_replacements: BTreeMap::new(),
            firmware_effect_replacements: BTreeMap::new(),
            sd_bundle_mode: None,
            state_spec: None,
            card_spec: None,
            audio_device: Some("driver=wav,id=l6-audio,path={logs}/audio.wav".into()),
            audio_input: Vec::new(),
            gdb: true,
        };
        assert_eq!(
            audio_device_spec(&fixture, Path::new("/tmp/case-logs")),
            "driver=wav,id=l6-audio,path=/tmp/case-logs/audio.wav"
        );
        let default_fixture = Fixture {
            audio_device: None,
            audio_input: Vec::new(),
            gdb: false,
            ..fixture
        };
        assert_eq!(
            audio_device_spec(&default_fixture, Path::new("/tmp/case-logs")),
            "driver=none,id=l6-audio"
        );
    }
    #[test]
    fn gdb_socket_path_fits_qemus_unix_socket_limit() {
        assert!(
            gdb_socket_path(Path::new("/tmp/case"))
                .as_os_str()
                .as_encoded_bytes()
                .len()
                < 100
        );
    }
    #[test]
    fn a_case_fixture_comes_from_its_scenario() {
        let config = Config {
            firmware: BTreeMap::from([(Model::L6max, PathBuf::from("L6max.bin"))]),
            qemu: PathBuf::new(),
            qemu_sha256: String::new(),
            app: None,
            hle_speed: None,
        };
        let catalog = crate::catalog::load(&l6max_host::paths::repository_root()).unwrap();
        let scenario = catalog
            .scenarios
            .get("l6max.patches.midi-sync.host-midi-sync")
            .unwrap()
            .unwrap();
        let fixture = case_fixture(
            &config,
            Model::L6max,
            "l6max.patches.midi-sync.host-midi-sync",
            Some(scenario),
        )
        .unwrap();
        assert_eq!(fixture.patches, ["midi-sync"]);
        assert!(fixture.state_spec.unwrap().is_file());
        assert!(
            case_fixture(
                &config,
                Model::L6,
                "l6max.patches.midi-sync.host-midi-sync",
                Some(scenario)
            )
            .err()
            .unwrap()
            .contains("no firmware package")
        );
    }

    #[test]
    fn every_scenario_card_has_a_valid_spec_for_each_model() {
        let catalog = crate::catalog::load(&l6max_host::paths::repository_root()).unwrap();
        let mut cards = 0;
        for (id, scenario) in catalog.scenarios.iter() {
            let scenario = scenario.unwrap();
            for model in &scenario.models {
                let config = Config {
                    firmware: BTreeMap::from([(*model, PathBuf::from("firmware.bin"))]),
                    qemu: PathBuf::new(),
                    qemu_sha256: String::new(),
                    app: None,
                    hle_speed: None,
                };
                let fixture = case_fixture(&config, *model, id, Some(scenario)).unwrap();
                if let Some(spec_path) = &fixture.card_spec {
                    let spec = sd_image::spec::CardSpec::load_for(spec_path, model.name()).unwrap();
                    assert_eq!(spec.model, model.name(), "{}", spec_path.display());
                    cards += 1;
                }
                if let Some(spec_path) = &fixture.state_spec {
                    let spec = l6nor::StateSpec::load(spec_path).unwrap();
                    assert_eq!(spec.model, model.name(), "{}", spec_path.display());
                }
            }
        }
        assert!(cards > 0);
    }

    #[test]
    fn package_placeholder_uses_the_selected_generated_package() {
        let dir = temp();
        let args = vec![
            "--qemu".into(),
            dir.join("qemu").into_os_string(),
            "--firmware-dir".into(),
            dir.join("firmware").into_os_string(),
            "--firmware-package".into(),
            dir.join("patched.bin").into_os_string(),
        ];
        let options = Options::parse_args(args).unwrap();
        assert_eq!(
            expand("{package}", &options),
            dir.join("patched.bin").display().to_string()
        );
        fs::remove_dir_all(dir).unwrap();
    }
}

/// Decode an SD module, edit it and encode it again.
fn edit_module(
    bytes: &[u8],
    edit: impl FnOnce(&mut patch_abi::dynamic::Module) -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    let mut module = patch_abi::dynamic::Module::decode(bytes)
        .map_err(|e| format!("invalid SD module fixture: {e:?}"))?;
    edit(&mut module)?;
    Ok(module.encode()?)
}

/// Rename the module's first package record or change its version. The
/// module's identity record is at the start of its code; it points at the
/// records by their offset in the code.
fn set_identity(
    module: &mut patch_abi::dynamic::Module,
    name: Option<&str>,
    version: Option<&str>,
) -> Result<(), String> {
    let code = &mut module.code;
    let word = |code: &[u8], offset: usize| {
        code.get(offset..offset + 4)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
            .ok_or("SD module too short for its identity record")
    };
    if word(code, 0)? != 0x4950_364c {
        return Err("SD module has no identity record".into());
    }
    let record = word(code, 8)? as usize;
    for (field, offset, len) in [(name, 0, 32), (version, 32, 16)] {
        if let Some(text) = field {
            if text.len() >= len {
                return Err(format!("identity text {text} is too long"));
            }
            let target = code
                .get_mut(record + offset..record + offset + len)
                .ok_or("SD module identity record is outside the module")?;
            target.fill(0);
            target[..text.len()].copy_from_slice(text.as_bytes());
        }
    }
    Ok(())
}
