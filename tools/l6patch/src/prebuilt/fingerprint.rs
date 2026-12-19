//! Source fingerprint for the prebuilt files. Each generated manifest records
//! it, so CI can find stale prebuilt files without Zoom firmware.
//!
//! The inputs are what can change a prebuilt file: the patch sources, the
//! pinned toolchain, and the crates `l6patch` is built from. Local crates
//! contribute their sources and registry crates their exact versions, so a
//! dependency change elsewhere in the workspace leaves the prebuilt files
//! fresh.
use super::package_inputs;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// The manifests that record the fingerprint, relative to the repository.
pub(crate) const MANIFESTS: [&str; 2] = [
    "tools/patch-wasm/templates/manifest.json",
    "web/public/loadable-patches/manifest.json",
];

pub fn source_fingerprint(root: &Path) -> Result<String, String> {
    let root = &normalize(root);
    let mut files = vec![root.join("rust-toolchain.toml")];
    files.extend(payload_files(root, &root.join("patches"))?);
    let mut versions = BTreeSet::new();
    let mut closures = closures(root, &["l6patch"])?;
    for package in closures.remove("l6patch").unwrap_or_default() {
        match package {
            Package::Local(directory) => files.extend(payload_files(root, &directory)?),
            Package::Registry(version) => {
                versions.insert(version);
            }
        }
    }
    let mut hash = Sha256::new();
    feed(&mut hash, root, files)?;
    for version in versions {
        hash.update(version.as_bytes());
        hash.update([0]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// What `l6patch` builds read, so one build can be keyed by the patches it
/// compiles rather than by every patch. Every build shares the toolchain,
/// the crates `l6patch` is built from with the files they include,
/// `patches/api` and every package manifest (the catalog embeds them all).
/// A build adds the packages [`crate::compiled_packages`] names: each one's
/// payload sources and the files they include from elsewhere.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Sources {
    shared: String,
    packages: BTreeMap<String, String>,
}

impl Sources {
    /// Hash the sources once; `closure` is `l6patch`'s, from [`closures`].
    pub fn load(root: &Path, closure: &[Package]) -> Result<Self, String> {
        let root = &normalize(root);
        let patches = root.join("patches");
        let mut files = vec![root.join("rust-toolchain.toml")];
        files.extend(payload_files(root, &patches.join("api"))?);
        let mut versions = BTreeSet::new();
        for package in closure {
            match package {
                Package::Local(directory) => files.extend(payload_files(root, directory)?),
                Package::Registry(version) => {
                    versions.insert(version.clone());
                }
            }
        }
        let mut packages = BTreeMap::new();
        for entry in fs::read_dir(&patches).map_err(|e| format!("{}: {e}", patches.display()))? {
            let directory = entry.map_err(|e| e.to_string())?.path();
            let manifest = directory.join("package.toml");
            if !manifest.is_file() {
                continue;
            }
            files.push(manifest);
            let mut hash = Sha256::new();
            feed(&mut hash, root, payload_files(root, &directory)?)?;
            let name = directory.file_name().unwrap_or_default().to_string_lossy();
            packages.insert(name.into_owned(), format!("{:x}", hash.finalize()));
        }
        let mut hash = Sha256::new();
        feed(&mut hash, root, files)?;
        for version in versions {
            hash.update(version.as_bytes());
            hash.update([0]);
        }
        Ok(Self {
            shared: format!("{:x}", hash.finalize()),
            packages,
        })
    }

    /// The identity of a build that compiles `packages`.
    pub fn identity(&self, packages: &[String]) -> Result<String, String> {
        let mut hash = Sha256::new();
        hash.update(self.shared.as_bytes());
        for name in packages.iter().collect::<BTreeSet<_>>() {
            let digest = self
                .packages
                .get(name)
                .ok_or_else(|| format!("no patch package {name}"))?;
            hash.update([0]);
            hash.update(name.as_bytes());
            hash.update([0]);
            hash.update(digest.as_bytes());
        }
        Ok(format!("{:x}", hash.finalize()))
    }
}

/// Hash files, sorted and once each, by their path from the repository with
/// `/` separators and their contents, so every platform agrees.
fn feed(hash: &mut Sha256, root: &Path, mut files: Vec<PathBuf>) -> Result<(), String> {
    files.sort();
    files.dedup();
    for path in files {
        let relative = path
            .strip_prefix(root)
            .map_err(|_| format!("{} is outside the repository", path.display()))?;
        // The catalog exporter adapts package information for display. The
        // prebuilt generator does not use it.
        if relative == Path::new("tools/l6patch/src/catalog_output.rs") {
            continue;
        }
        let contents = if package_inputs::is_manifest(relative) {
            package_inputs::read(&path, true)?
        } else {
            fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?
        };
        let relative = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        hash.update(relative.as_bytes());
        hash.update([0]);
        hash.update((contents.len() as u64).to_le_bytes());
        hash.update(contents);
    }
    Ok(())
}

/// The sources under `directory` that can reach a payload, with every file
/// they include by a relative path (`#[path]`, `include!`, `include_str!`,
/// `include_bytes!`), wherever it lives.
fn payload_files(root: &Path, directory: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    collect_sources(directory, &mut files)?;
    let mut seen = files.iter().cloned().collect::<BTreeSet<_>>();
    let mut pending = files.clone();
    while let Some(file) = pending.pop() {
        if file.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        for included in includes(&file, &text) {
            if !included.starts_with(root) {
                return Err(format!(
                    "{} includes {}, outside the repository",
                    file.display(),
                    included.display()
                ));
            }
            if included.is_file() && seen.insert(included.clone()) {
                files.push(included.clone());
                pending.push(included);
            }
        }
    }
    Ok(files)
}

/// The files a Rust source names in `#[path]` or an include macro, relative
/// to its directory.
fn includes(file: &Path, text: &str) -> Vec<PathBuf> {
    let directory = file.parent().unwrap_or(Path::new(""));
    let mut found = Vec::new();
    for marker in [
        "#[path = \"",
        "include!(\"",
        "include_str!(\"",
        "include_bytes!(\"",
    ] {
        for (start, _) in text.match_indices(marker) {
            let rest = &text[start + marker.len()..];
            if let Some(end) = rest.find('"') {
                found.push(normalize(&directory.join(&rest[..end])));
            }
        }
    }
    found
}

/// `path` without `.` and `..` components.
fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normal.pop();
            }
            other => normal.push(other),
        }
    }
    normal
}

/// Check every committed manifest against the current sources and the
/// supported stock firmware.
pub(crate) fn check(root: &Path) -> Result<(), String> {
    let expected = source_fingerprint(root)?;
    for relative in MANIFESTS {
        let manifest: Value = serde_json::from_slice(
            &fs::read(root.join(relative)).map_err(|e| format!("{relative}: {e}"))?,
        )
        .map_err(|e| format!("{relative}: {e}"))?;
        if manifest["generator_source_sha256"].as_str() != Some(expected.as_str()) {
            return Err(format!(
                "{relative} is stale; regenerate it with `cargo l6patch prebuilt`"
            ));
        }
        for (key, supported) in [
            (
                "source_firmware_sha256",
                l6fw::Model::L6max.stock_main_sha256(),
            ),
            (
                "l6_source_firmware_sha256",
                l6fw::Model::L6.stock_main_sha256(),
            ),
        ] {
            if manifest[key].as_str() != Some(supported) {
                return Err(format!(
                    "{relative} was generated from unsupported stock firmware ({key})"
                ));
            }
        }
    }
    Ok(())
}

/// A package a crate is built from.
pub enum Package {
    /// A workspace crate, by its directory.
    Local(PathBuf),
    /// A registry crate: its name, version and source.
    Registry(String),
}

/// Each named workspace crate with its normal and build dependencies, from
/// one `cargo metadata` call.
pub fn closures(root: &Path, names: &[&str]) -> Result<BTreeMap<String, Vec<Package>>, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--offline", "--locked"])
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let metadata: Value =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata has no packages")?
        .iter()
        .map(|package| (package["id"].as_str().unwrap_or_default(), package))
        .collect::<BTreeMap<_, _>>();
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("cargo metadata has no resolve graph")?
        .iter()
        .map(|node| (node["id"].as_str().unwrap_or_default(), node))
        .collect::<BTreeMap<_, _>>();
    names
        .iter()
        .map(|name| {
            let start = packages
                .iter()
                .find(|(_, package)| package["name"] == *name && package["source"].is_null())
                .map(|(id, _)| *id)
                .ok_or_else(|| format!("cargo metadata has no {name} package"))?;
            Ok((name.to_string(), closure(&packages, &nodes, start)?))
        })
        .collect()
}

fn closure(
    packages: &BTreeMap<&str, &Value>,
    nodes: &BTreeMap<&str, &Value>,
    start: &str,
) -> Result<Vec<Package>, String> {
    let mut seen = BTreeSet::from([start]);
    let mut pending = vec![start];
    while let Some(id) = pending.pop() {
        let node = nodes.get(id).ok_or("cargo metadata node missing")?;
        for dependency in node["deps"].as_array().into_iter().flatten() {
            let used = dependency["dep_kinds"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|kind| kind["kind"].is_null() || kind["kind"] == "build");
            let target = dependency["pkg"].as_str().unwrap_or_default();
            if used && seen.insert(target) {
                pending.push(target);
            }
        }
    }
    seen.into_iter()
        .map(|id| {
            let package = packages.get(id).ok_or("cargo metadata package missing")?;
            Ok(if package["source"].is_null() {
                let manifest = package["manifest_path"]
                    .as_str()
                    .ok_or("package without manifest path")?;
                Package::Local(Path::new(manifest).parent().unwrap().to_path_buf())
            } else {
                Package::Registry(format!(
                    "{} {} {}",
                    package["name"].as_str().unwrap_or_default(),
                    package["version"].as_str().unwrap_or_default(),
                    package["source"].as_str().unwrap_or_default()
                ))
            })
        })
        .collect()
}

fn collect_sources(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(directory).map_err(|e| format!("{}: {e}", directory.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            // Host test harnesses and build output never reach a payload.
            if path
                .file_name()
                .is_some_and(|name| name == "tests" || name == "target")
            {
                continue;
            }
            collect_sources(&path, files)?;
        } else if matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("rs" | "toml" | "ld" | "s")
        ) {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_prebuilt_files_match_current_sources() {
        super::super::check().unwrap();
    }

    #[test]
    fn payload_sources_include_what_they_include() {
        let root = normalize(&super::super::repository());
        let rate = payload_files(&root, &root.join("patches/rate-44k1hz")).unwrap();
        assert!(
            rate.contains(&root.join("patches/rate-44k1hz/src/usb_host/capture-coefficients.q15"))
        );
        assert!(
            !rate
                .iter()
                .any(|file| file.starts_with(root.join("patches/rate-44k1hz/tools")))
        );
        let loader = payload_files(&root, &root.join("patches/patch-loader")).unwrap();
        assert!(loader.contains(&root.join("tools/patch-abi/src/lib.rs")));
    }

    #[test]
    fn a_build_is_identified_by_the_patches_it_compiles() {
        let root = super::super::repository();
        let mut closures = closures(&root, &["l6patch"]).unwrap();
        let sources = Sources::load(&root, &closures.remove("l6patch").unwrap()).unwrap();
        let id = |names: &[&str]| {
            sources.identity(
                &names
                    .iter()
                    .map(|name| name.to_string())
                    .collect::<Vec<_>>(),
            )
        };
        assert_ne!(id(&["midi-sync"]).unwrap(), id(&["knob-dialog"]).unwrap());
        assert_eq!(
            id(&["midi-sync", "knob-dialog"]).unwrap(),
            id(&["knob-dialog", "midi-sync"]).unwrap()
        );
        assert!(id(&["api"]).is_err());
        assert!(id(&["nothing"]).is_err());
    }
}
