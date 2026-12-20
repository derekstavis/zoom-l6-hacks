//! Staging the SD modules the website hosts. Its source is the `website`
//! tool's identity; see [`crate::tools`].
use l6fw::Model;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Stage the hosted modules for a selection into `out/PATCHES`. With an
/// effect bundle, `symbols` is the `l6patch` module build of the same
/// assignments: its symbol report is reused, and the shipped bundle must
/// equal that build byte for byte.
pub(crate) fn stage(
    root: &Path,
    manifest: &Path,
    model: Model,
    patches: &[String],
    effect_replacements: &BTreeMap<String, String>,
    symbols: Option<&Path>,
    out: &Path,
) -> Result<(), String> {
    let staged = stage_modules(
        root,
        manifest,
        model,
        patches,
        effect_replacements,
        &out.join("PATCHES"),
    )?;
    if let (Some(staged), Some(symbols)) = (staged, symbols) {
        // Reuse the functional effect checks with the shipped binary.
        // Rebuild only the symbol report; require byte identity before using it.
        crate::cache::copy_tree(symbols, &out.join("effect-symbols"))?;
        let mut report: Value = serde_json::from_slice(
            &fs::read(symbols.join(smoke_core::fixture_layout::PATCH_REPORT))
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let module = report["patches"][0]["file"]
            .as_str()
            .and_then(|f| Path::new(f).file_name())
            .ok_or("missing rebuilt effect module name")?;
        if crate::hashing::hash(&symbols.join("PATCHES").join(module))?
            != crate::hashing::hash(&staged)?
        {
            return Err("prebuilt effect bytes differ from the symbol-report build".into());
        }
        report["patches"][0]["file"] = json!(staged.file_name().unwrap().to_string_lossy());
        fs::write(
            out.join(smoke_core::fixture_layout::PATCH_REPORT),
            serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Copy the hash-verified files the website offers for a selection into
/// `destination`, named by load order. Returns the effect bundle, if any.
fn stage_modules(
    root: &Path,
    manifest: &Path,
    model: Model,
    patches: &[String],
    effect_replacements: &BTreeMap<String, String>,
    destination: &Path,
) -> Result<Option<PathBuf>, String> {
    let manifest: Value = serde_json::from_slice(&fs::read(manifest).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    let copy_entry = |order: u32, entry: &Value| -> Result<PathBuf, String> {
        let file = Path::new(
            entry["file"]
                .as_str()
                .ok_or("hosted module has no filename")?,
        );
        if !file
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
        {
            return Err("invalid hosted module path".into());
        }
        let source = root.join(file);
        if Some(crate::hashing::hash(&source)?.as_str()) != entry["sha256"].as_str() {
            return Err(format!(
                "hosted module checksum mismatch: {}",
                file.display()
            ));
        }
        let file_name = file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("invalid hosted module filename")?;
        let staged = destination.join(format!("{order:02}-{file_name}"));
        fs::copy(source, &staged).map_err(|e| e.to_string())?;
        Ok(staged)
    };
    let modules = manifest["modules"]
        .as_array()
        .ok_or("missing hosted modules list")?;
    for name in patches {
        let order = patch_core::patch_package(name)
            .ok_or_else(|| format!("unknown hosted patch {name}"))?
            .order;
        copy_entry(
            order,
            modules
                .iter()
                .find(|entry| entry["id"] == *name && entry["model"] == model.label())
                .ok_or_else(|| format!("no hosted module {name} for {}", model.label()))?,
        )?;
    }
    if !effect_replacements.is_empty() {
        let slot = |name| {
            effect_replacements
                .get(name)
                .map_or("stock", String::as_str)
        };
        let order = patch_core::patch_package(patch_core::EFFECT_REPLACEMENT_ROUTER_PACKAGE)
            .ok_or("effect replacement router is not in the catalog")?
            .order;
        return copy_entry(
            order,
            manifest["effect_replacements"]
                .as_array()
                .ok_or("missing effect bundles list")?
                .iter()
                .find(|e| e["room"] == slot("room") && e["spring"] == slot("spring"))
                .ok_or("no hosted effect bundle for those assignments")?,
        )
        .map(Some);
    }
    Ok(None)
}
