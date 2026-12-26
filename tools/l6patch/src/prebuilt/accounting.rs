//! Check that published measurements belong to these exact patch artifacts.
use super::package_inputs;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) const FILE: &str = "accounting.json";
pub const SCHEMA: u64 = 2;
pub(crate) const MANIFEST_KEY: &str = "accounting_assets_sha256";
const TEMPLATES: &str = "tools/patch-wasm/templates";
/// The l6fw sources the composer runs. The rest of l6fw (its CLI, and
/// tools that read firmware for other uses) cannot change a composed patch.
const L6FW_PACKAGING: [&str; 2] = ["tools/l6fw/src/package.rs", "tools/l6fw/src/update.rs"];

fn read_json(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))
}

fn visit(
    directory: &Path,
    files: &mut Vec<PathBuf>,
    include: &impl Fn(&Path) -> bool,
) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            visit(&path, files, include)?;
        } else if include(&path) {
            files.push(path);
        }
    }
    Ok(())
}

/// Identify patch bytes, recipe metadata, and the composer which interprets
/// it. Packager-only source changes must not invalidate measured guest data.
pub fn assets(root: &Path) -> Result<String, String> {
    let mut hash = Sha256::new();
    let mut feed = |path: &Path, bytes: &[u8]| {
        let name = path.strip_prefix(root).expect("artifact is inside repo");
        hash.update(name.to_string_lossy().as_bytes());
        hash.update([0]);
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    let mut files = Vec::new();
    for (dir, extensions) in [
        (TEMPLATES, &["json", "bin"][..]),
        (super::modules::DIR, &["bin"][..]),
        ("tools/patch-core/src", &["rs"][..]),
        ("tools/patch-wasm/src", &["rs"][..]),
    ] {
        let directory = root.join(dir);
        visit(&directory, &mut files, &|path| {
            path.file_name().is_none_or(|name| name != "manifest.json")
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| extensions.contains(&ext))
        })
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    }
    files.extend(L6FW_PACKAGING.iter().map(|path| root.join(path)));
    files.sort();
    for path in files {
        feed(
            &path,
            &fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?,
        );
    }
    let mut packages = package_inputs::manifests(root).map_err(|error| error.to_string())?;
    packages.sort();
    for path in packages {
        feed(&path, &package_inputs::read(&path, false)?);
    }
    for dir in [TEMPLATES, super::modules::DIR] {
        let path = root.join(dir).join("manifest.json");
        feed(&path, &manifest_bytes(read_json(&path)?)?);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn manifest_bytes(mut manifest: Value) -> Result<Vec<u8>, String> {
    let fields = manifest
        .as_object_mut()
        .ok_or("invalid prebuilt manifest")?;
    fields.remove("generator_source_sha256");
    fields.remove(MANIFEST_KEY);
    // Workspace builds can enable serde_json's preserve_order feature.
    // Hash the same bytes regardless of map order or feature configuration.
    manifest.sort_all_objects();
    serde_json::to_vec(&manifest).map_err(|error| error.to_string())
}

pub(crate) fn stamp_manifest(root: &Path) -> Result<(), String> {
    let digest = assets(root)?;
    let path = root.join(super::modules::DIR).join("manifest.json");
    let mut manifest = read_json(&path)?;
    manifest[MANIFEST_KEY] = Value::String(digest);
    let text = serde_json::to_string_pretty(&manifest).map_err(|error| error.to_string())?;
    fs::write(&path, text + "\n").map_err(|error| format!("{}: {error}", path.display()))
}

pub(crate) fn check(root: &Path) -> Result<(), String> {
    let directory = root.join(super::modules::DIR);
    let digest = assets(root)?;
    let manifest = read_json(&directory.join("manifest.json"))?;
    if manifest[MANIFEST_KEY].as_str() != Some(&digest) {
        return Err(
            "prebuilt patch asset fingerprint is stale; rerun `cargo l6patch prebuilt`".into(),
        );
    }
    check_published(&directory.join(FILE), &digest)
}

fn check_published(path: &Path, digest: &str) -> Result<(), String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        // The expanded matrix will add the first shipped measurements and
        // make this file mandatory. A supplied report is never optional to check.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let data =
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    validate(&data, digest).map_err(|error| format!("{}: {error}", path.display()))
}

fn validate(data: &Value, digest: &str) -> Result<(), String> {
    if data["schema"].as_u64() != Some(SCHEMA) || data["sources"]["assets"].as_str() != Some(digest)
    {
        return Err("accounting does not match the prebuilt patch assets; rerun the prebuilt cases with --resource-accounting DIRECTORY".into());
    }
    if data["outcome"] != "PASS" {
        return Err("published accounting must come from a passing run".into());
    }
    let cases = data["cases"].as_array().ok_or("accounting has no cases")?;
    if !cases.iter().any(|case| {
        case["case"]
            .as_str()
            .is_some_and(|id| id.contains(".matrix.prebuilt."))
            && case["outcome"] == "PASS"
            && case["resources"]["boots"].as_array().is_some_and(|boots| {
                boots.iter().any(|boot| {
                    boot["heap"]["peak_used_bytes"].as_u64().is_some()
                        && boot["main_fixture_bytes"].as_u64().is_some()
                })
            })
    }) {
        return Err("published accounting contains no measured prebuilt cases".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn manifest_bytes_ignore_key_order_and_generated_fingerprints() {
        let first = serde_json::from_str(
            r#"{"units":[{"payload":"p","metadata":"m"}],"generator_source_sha256":"g","schema":1}"#,
        )
        .unwrap();
        let second = serde_json::from_str(
            r#"{"accounting_assets_sha256":"a","schema":1,"units":[{"metadata":"m","payload":"p"}]}"#,
        )
        .unwrap();
        let expected = br#"{"schema":1,"units":[{"metadata":"m","payload":"p"}]}"#;
        assert_eq!(manifest_bytes(first).unwrap(), expected);
        assert_eq!(manifest_bytes(second).unwrap(), expected);
    }

    #[test]
    fn rejects_stale_failed_and_empty_accounting() {
        let valid = json!({
            "schema": SCHEMA, "sources": {"assets": "current"}, "outcome": "PASS",
            "cases": [{"case":"l6max.matrix.prebuilt.sd-midi-sync","outcome":"PASS","resources":{"boots":[
                {"heap":{"peak_used_bytes":400}, "main_fixture_bytes":1234}
            ]}}]
        });
        assert!(validate(&valid, "current").is_ok());
        assert!(validate(&valid, "changed").is_err());
        assert!(validate(&Value::Null, "current").is_err());
        let mut failed = valid.clone();
        failed["outcome"] = json!("FAIL");
        assert!(validate(&failed, "current").is_err());
        let mut empty = valid;
        empty["cases"] = json!([]);
        assert!(validate(&empty, "current").is_err());
    }
}
