//! Runs the patches selected for a model. A device boots from its saved MAIN NOR
//! rather than the selected package, so a change of selection also installs the
//! resulting application there, as a firmware update would.
use crate::engine::Options;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

/// Keep explicit choices in configuration; omit dependencies only while their
/// consumers are installed, since the composed payload already includes them.
pub fn installation_patches(
    selected: &[String],
    sd_selected: &[String],
    replacements: &BTreeMap<String, String>,
) -> Result<(Vec<String>, Vec<String>), String> {
    let entries = replacements
        .iter()
        .map(|(slot, effect)| (slot.clone(), effect.clone()))
        .collect::<Vec<_>>();
    let mut roots = selected
        .iter()
        .chain(sd_selected)
        .cloned()
        .collect::<Vec<_>>();
    roots.extend(patch_core::effect_replacement_packages(
        &entries,
        patch_core::patch_catalog(),
    )?);
    let mut required = BTreeSet::new();
    for root in roots {
        let root = patch_core::catalog::normalized_selection(patch_core::patch_catalog(), &root)?;
        for name in patch_core::resolve_patch_dependencies(std::slice::from_ref(&root))? {
            if name != root {
                required.insert(name);
            }
        }
    }
    Ok((
        selected
            .iter()
            .filter(|name| name.contains('+') || !required.contains(*name))
            .cloned()
            .collect(),
        sd_selected
            .iter()
            .filter(|name| name.contains('+') || !required.contains(*name))
            .cloned()
            .collect(),
    ))
}

/// The SHA-256 of the patched MAIN image installed on a device. A device without
/// this file runs whatever it has installed.
const INSTALLED: &str = "installed-patches.sha256";
/// Present while this device's card holds patches the emulator copied there.
/// Without it the card is left alone, so a card's own modules stay even when
/// they match the hosted ones byte for byte.
const SD_INSTALLED: &str = "installed-sd-patches";

fn stock_package(options: &Options, stock: &Path, model: l6fw::Model) -> Result<Vec<u8>, String> {
    let name = match model {
        l6fw::Model::L6 => "L6.bin",
        l6fw::Model::L6max => "L6max.bin",
    };
    let imported = stock.join(name);
    let package = if imported.is_file() {
        &imported
    } else {
        options
            .firmware_package
            .as_ref()
            .ok_or("patching firmware requires an update package, not only an unpacked directory")?
    };
    let bytes = fs::read(package).map_err(|e| format!("{}: {e}", package.display()))?;
    if l6fw::model_from_package(&bytes)? != model {
        return Err(format!(
            "{} belongs to a different model than this device",
            package.display()
        ));
    }
    Ok(bytes)
}

/// The patches that apply to the selected firmware.
pub fn available(options: &Options, model: l6fw::Model) -> Result<Vec<&'static str>, String> {
    let package = stock_package(options, &options.firmware_dir, model)?;
    patch_wasm::available_patches(&package)
}

/// The size shown for a selected firmware patch and its dependencies.
pub fn payload_size(model: l6fw::Model, selection: &str) -> Result<usize, String> {
    patch_wasm::firmware_payload_size(model, &[selection.to_owned()], false)
}

/// Check that a selection can apply, before stopping a running guest for it.
pub fn check(
    options: &Options,
    model: l6fw::Model,
    selected: &[String],
    sd_selected: &[String],
) -> Result<(), String> {
    let effect_replacements = options.selected_effect_replacements(model);
    crate::sd_patches::check_effect_replacements(model, &effect_replacements)?;
    if let Some(patch) = selected.iter().find(|patch| sd_selected.contains(patch)) {
        return Err(format!(
            "{patch} is selected both in the firmware and on the SD card"
        ));
    }
    let (selected, sd_selected) =
        installation_patches(selected, sd_selected, &effect_replacements)?;
    crate::sd_patches::check(model, &sd_selected)?;
    if (!sd_selected.is_empty() || !effect_replacements.is_empty()) && options.no_sd {
        return Err("SD card patches need an SD card".into());
    }
    if selected.is_empty() && sd_selected.is_empty() && effect_replacements.is_empty() {
        return Ok(());
    }
    let package = stock_package(options, &options.firmware_dir, model)?;
    let names: Vec<&str> = selected.iter().map(String::as_str).collect();
    patch_wasm::apply_patches_with_loader(
        &package,
        &names,
        !sd_selected.is_empty() || !effect_replacements.is_empty(),
    )
    .map(|_| ())
}

fn read_segments(directory: &Path) -> Result<[Vec<u8>; 3], String> {
    let read =
        |name: &str| fs::read(directory.join(name)).map_err(|e| format!("cannot read {name}: {e}"));
    Ok([
        read("main_firmware.bin")?,
        read("main_trailer.bin")?,
        read("package_footer.bin")?,
    ])
}

fn install(state: &Path, directory: &Path) -> Result<(), String> {
    let [main, trailer, footer] = read_segments(directory)?;
    crate::update_bootloader::install_application(state, &main, &trailer, &footer)
        .map_err(|e| format!("cannot install patched firmware: {e}"))
}

/// The stock package with `selected` and, if `loader`, the SD Patch loader.
fn patched_package(
    options: &Options,
    stock: &Path,
    model: l6fw::Model,
    selected: &[String],
    loader: bool,
) -> Result<Vec<u8>, String> {
    let package = stock_package(options, stock, model)?;
    let names: Vec<&str> = selected.iter().map(String::as_str).collect();
    patch_wasm::apply_patches_with_loader(&package, &names, loader)
        .map(|(patched, _)| patched)
        .map_err(|e| {
            let mut all = selected.to_vec();
            if loader {
                all.push("the SD Patch loader".into());
            }
            format!("cannot apply {}: {e}", all.join(", "))
        })
}

/// The bytes [`prepare`] installs for the selected patches, computed without
/// a guest: the patched package, when the firmware changes, and the SD
/// modules by file name.
pub struct Installation {
    pub package: Option<Vec<u8>>,
    pub sd_modules: Vec<(String, &'static [u8])>,
}

pub fn installation(
    options: &Options,
    stock: &Path,
    model: l6fw::Model,
) -> Result<Installation, String> {
    let effect_replacements = options.selected_effect_replacements(model);
    let (selected, sd_selected) = installation_patches(
        &options.selected_patches(model),
        &options.selected_sd_patches(model),
        &effect_replacements,
    )?;
    let loader = !sd_selected.is_empty() || !effect_replacements.is_empty();
    Ok(Installation {
        package: if selected.is_empty() && !loader {
            None
        } else {
            Some(patched_package(options, stock, model, &selected, loader)?)
        },
        sd_modules: crate::sd_patches::modules(model, &sd_selected, &effect_replacements)?,
    })
}

/// Bring a device to the selected patches. Returns the directory to boot from.
/// Patches selected for the SD card install the Patch loader in the firmware
/// and their modules on `card`. Runs while no guest owns the device's storage.
pub fn prepare(
    options: &Options,
    stock: &Path,
    model: l6fw::Model,
    card: Option<&Path>,
) -> Result<PathBuf, String> {
    let effect_replacements = options.selected_effect_replacements(model);
    let (selected, sd_selected) = installation_patches(
        &options.selected_patches(model),
        &options.selected_sd_patches(model),
        &effect_replacements,
    )?;
    let state = options.state_dir.as_deref();
    match card {
        Some(card) if !sd_selected.is_empty() || !effect_replacements.is_empty() => {
            crate::sd_patches::install(card, model, &sd_selected, &effect_replacements)?;
            if let Some(state) = state {
                fs::write(state.join(SD_INSTALLED), "hosted\n").map_err(|e| e.to_string())?;
            }
        }
        Some(card) => {
            if let Some(marker) = state.map(|state| state.join(SD_INSTALLED))
                && marker.is_file()
            {
                crate::sd_patches::install(card, model, &[], &Default::default())?;
                fs::remove_file(marker).map_err(|e| e.to_string())?;
            }
        }
        None if !sd_selected.is_empty() || !effect_replacements.is_empty() => {
            return Err(format!("SD card patches or custom effects need an SD card"));
        }
        None => {}
    }
    let directory = state.unwrap_or(&options.logs).join("patched-firmware");
    if directory.exists() {
        fs::remove_dir_all(&directory).map_err(|e| e.to_string())?;
    }
    let installed = state.map(|state| state.join(INSTALLED));
    if selected.is_empty() && sd_selected.is_empty() && effect_replacements.is_empty() {
        if let (Some(state), Some(installed)) = (state, installed.filter(|path| path.is_file())) {
            install(state, stock)?;
            fs::remove_file(installed).map_err(|e| e.to_string())?;
        }
        return Ok(stock.to_path_buf());
    }
    let loader = !sd_selected.is_empty() || !effect_replacements.is_empty();
    let patched = patched_package(options, stock, model, &selected, loader)?;
    let parent = directory.parent().unwrap();
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let file = parent.join("patched-firmware.partial");
    fs::write(&file, patched).map_err(|e| e.to_string())?;
    let unpacked = l6fw::unpack(&file, &directory);
    let _ = fs::remove_file(&file);
    unpacked?;
    if let (Some(state), Some(installed)) = (state, installed) {
        let main = fs::read(directory.join("main_firmware.bin")).map_err(|e| e.to_string())?;
        let hash = format!("{:x}", Sha256::digest(&main));
        match fs::read_to_string(&installed) {
            Ok(current) if current == hash => {}
            Ok(_) => install(state, &directory)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => install(state, &directory)?,
            Err(error) => return Err(error.to_string()),
        }
        fs::write(installed, hash).map_err(|e| e.to_string())?;
    }
    Ok(directory)
}

/// An update replaced the application, so what was installed no longer applies.
pub fn forget_installed(state: &Path) -> Result<(), String> {
    match fs::remove_file(state.join(INSTALLED)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_dependency_survives_effect_assignment_and_removal() {
        for on_sd in [false, true] {
            let firmware = if on_sd {
                vec![]
            } else {
                vec!["knob-dialog".to_owned()]
            };
            let sd = if on_sd {
                vec!["knob-dialog".to_owned()]
            } else {
                vec![]
            };
            let effects = BTreeMap::from([("room".to_owned(), "velvet".to_owned())]);
            assert_eq!(
                installation_patches(&firmware, &sd, &effects).unwrap(),
                (vec![], vec![])
            );
            assert_eq!(
                installation_patches(&firmware, &sd, &BTreeMap::new()).unwrap(),
                (firmware, sd)
            );
        }
    }

    #[test]
    fn saved_selection_retains_explicit_dependency_while_effect_is_active() {
        let path =
            std::env::temp_dir().join(format!("l6-patch-preferences-{}.toml", std::process::id()));
        std::fs::write(&path, "version = 1\n").unwrap();
        let selected = vec!["knob-dialog".to_owned()];
        let effects = BTreeMap::from([("room".to_owned(), "velvet".to_owned())]);
        crate::config::save_patches(&path, l6fw::Model::L6max, &selected, &[], &effects).unwrap();
        let config = crate::config::Config::load(&path).unwrap();
        assert_eq!(config.patches(l6fw::Model::L6max), selected);
        let active = installation_patches(
            config.patches(l6fw::Model::L6max),
            config.sd_patches(l6fw::Model::L6max),
            config.effect_replacements(l6fw::Model::L6max),
        )
        .unwrap();
        assert!(active.0.is_empty());
        let restored = installation_patches(
            config.patches(l6fw::Model::L6max),
            config.sd_patches(l6fw::Model::L6max),
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(restored.0, selected);
    }
}
