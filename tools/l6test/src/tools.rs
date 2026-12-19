//! Tool identities: what a node's key says about the code that built it.
//!
//! Every builder runs in this process, so a tool is identified by the
//! sources it is compiled from, never by a binary's hash: the workspace
//! crates it depends on (their files), the registry crates by name, version
//! and source, and the pinned `rust-toolchain.toml`. Byte-identical sources
//! give one identity on every platform, so macOS and Linux keys agree; see
//! `docs/development/testing.md#artifacts`.
//!
//! `l6patch` also reads the patch sources at build time; its identity is the
//! prebuilt fingerprint, which covers them. Steps implemented here name the
//! source file that implements them. Digest-only compositions carry a version
//! that must be bumped when they change; a verifying run catches a missed
//! bump as a digest mismatch.
use l6patch::prebuilt::Package;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Each tool: the workspace crates it runs and the files of this crate that
/// implement it.
const TOOLS: &[(&str, &[&str], &[&str])] = &[
    ("l6fw", &["l6fw"], &[]),
    ("l6nor", &["l6nor"], &[]),
    ("patch-wasm", &["patch-wasm"], &[]),
    ("sd-image", &["sd-image"], &[]),
    ("website", &["patch-core"], &["tools/l6test/src/website.rs"]),
    (
        "update",
        &["l6fw", "l6max-host"],
        &["tools/l6test/src/update.rs"],
    ),
];

/// Steps that only combine digests, by version.
const COMPOSITIONS: &[(&str, &str)] = &[("compose", "1")];

/// The identity of every tool a node may name in `built_by`.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Tools(BTreeMap<String, String>);

impl Tools {
    pub(crate) fn load(root: &Path) -> Result<Self, String> {
        let toolchain = fs::read(root.join("rust-toolchain.toml"))
            .map_err(|e| format!("rust-toolchain.toml: {e}"))?;
        let crates = TOOLS
            .iter()
            .flat_map(|(_, crates, _)| crates.iter().copied())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let closures = l6patch::prebuilt::closures(root, &crates)?;
        let mut ids = BTreeMap::new();
        for (tool, crates, files) in TOOLS {
            let mut hash = Sha256::new();
            hash.update(&toolchain);
            let mut paths = files.iter().map(|file| root.join(file)).collect::<Vec<_>>();
            let mut registry = Vec::new();
            for name in *crates {
                for package in &closures[*name] {
                    match package {
                        Package::Local(directory) => collect(directory, &mut paths)?,
                        Package::Registry(version) => registry.push(version.clone()),
                    }
                }
            }
            paths.sort();
            paths.dedup();
            registry.sort();
            registry.dedup();
            for path in paths {
                feed(&mut hash, root, &path)?;
            }
            for version in registry {
                hash.update(version.as_bytes());
                hash.update([0]);
            }
            ids.insert((*tool).to_owned(), format!("{:x}", hash.finalize()));
        }
        ids.insert(
            "l6patch".into(),
            l6patch::prebuilt::source_fingerprint(root)?,
        );
        for (name, version) in COMPOSITIONS {
            ids.insert((*name).to_owned(), (*version).to_owned());
        }
        ids.insert("source".into(), String::new());
        Ok(Self(ids))
    }

    /// A tool's identity.
    pub(crate) fn id(&self, tool: &str) -> Result<&str, String> {
        self.0
            .get(tool)
            .map(String::as_str)
            .ok_or_else(|| format!("unknown tool {tool}"))
    }

    /// Every tool, with a placeholder identity.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self(
            TOOLS
                .iter()
                .map(|(tool, _, _)| *tool)
                .chain(COMPOSITIONS.iter().map(|(tool, _)| *tool))
                .chain(["l6patch", "source"])
                .map(|tool| (tool.to_owned(), format!("{tool}-test")))
                .collect(),
        )
    }
}

/// Hash a file by its path from the repository, with `/` separators, and
/// its bytes.
fn feed(hash: &mut Sha256, root: &Path, path: &Path) -> Result<(), String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| format!("{} is outside the repository", path.display()))?;
    let name = relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    hash.update(name.as_bytes());
    hash.update([0]);
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
    Ok(())
}

/// Every file a crate is compiled from: its directory, without build
/// output, tests or hidden files.
fn collect(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|e| format!("{}: {e}", directory.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if !matches!(name.as_ref(), "target" | "tests" | "benches" | "examples") {
                collect(&path, files)?;
            }
        } else {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_identified_by_its_sources() {
        let root = l6max_host::paths::repository_root();
        let tools = Tools::load(root).unwrap();
        for tool in [
            "l6fw",
            "l6nor",
            "l6patch",
            "patch-wasm",
            "sd-image",
            "website",
            "update",
        ] {
            assert_eq!(tools.id(tool).unwrap().len(), 64, "{tool}");
        }
        assert_ne!(tools.id("l6fw").unwrap(), tools.id("l6nor").unwrap());
        assert_eq!(tools.id("l6fw"), Tools::load(root).unwrap().id("l6fw"));
        assert!(tools.id("nothing").is_err());
    }
}
