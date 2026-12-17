//! Reuse a passing result whose inputs have not changed.
//!
//! A result is keyed by what the case does and the binaries the guest runs,
//! never by the sources or tools that produced them: a change that leaves
//! the binaries identical reruns nothing.
//!
//! - the case, model and backend;
//! - the case definition, from the case matrix;
//! - the firmware the guest boots, patched or stock;
//! - the SD modules the driver puts on the card;
//! - for update cases, the update package and the bytes staged on the card;
//! - for cases whose child installs patches itself, the committed prebuilt
//!   templates and modules it installs from;
//! - whether the run measured resources.
//!
//! The harness and the QEMU executable are not keyed; see
//! `docs/development/testing.md#reusing-results`.
use crate::{
    hashing::{digest, files},
    report::{CaseResult, Outcome, Phase},
};
use serde_json::{Value, json};
use smoke_core::Scenario;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Bumped when the key's meaning changes, so older keys never match.
const KEY_VERSION: u32 = 2;

/// Committed binaries a case child installs patches from.
const INSTALLED: [(&str, &[&str]); 2] = [
    ("tools/patch-wasm/templates", &["bin", "json"]),
    ("web/public/loadable-patches", &["bin"]),
];

/// Whether the case child builds or installs patches from the prebuilt
/// assets, rather than booting binaries the driver built.
pub(crate) fn child_installs_patches(scenario: &Scenario) -> bool {
    !scenario.installed_patches.is_empty()
        || !scenario.installed_sd_patches.is_empty()
        || !scenario.update_patches.is_empty()
        || scenario.update_fixture.is_some()
        || scenario
            .step
            .iter()
            .any(|step| matches!(step.action, smoke_core::Action::PatchParityPrepare))
}

/// Digest of the committed templates and modules, without their manifests,
/// which record generator sources rather than bytes the guest runs.
pub(crate) fn installed_binaries(root: &Path) -> Result<String, String> {
    let mut all = BTreeMap::new();
    for (dir, extensions) in INSTALLED {
        let listed = files(&root.join(dir))?
            .into_iter()
            .filter(|(name, _)| {
                Path::new(name)
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extensions.contains(&extension))
                    && !name.ends_with("manifest.json")
            })
            .collect::<BTreeMap<_, _>>();
        all.insert(dir, listed);
    }
    Ok(digest(&json!(all)))
}

/// Everything a result depends on.
pub(crate) struct KeyInputs<'a> {
    pub(crate) case: &'a str,
    pub(crate) model: l6fw::Model,
    pub(crate) backend: smoke_core::Backend,
    pub(crate) definition: &'a str,
    pub(crate) firmware: &'a str,
    pub(crate) sd_modules: Option<&'a str>,
    pub(crate) update_package: Option<&'a str>,
    pub(crate) update_card_package: Option<&'a str>,
    pub(crate) installed: Option<&'a str>,
    pub(crate) resources: bool,
}

pub(crate) fn key(inputs: &KeyInputs) -> String {
    digest(&json!({
        "version": KEY_VERSION,
        "case": inputs.case,
        "model": inputs.model,
        "backend": inputs.backend,
        "definition": inputs.definition,
        "firmware": inputs.firmware,
        "sd_modules": inputs.sd_modules,
        "update_package": inputs.update_package,
        "update_card_package": inputs.update_card_package,
        "installed": inputs.installed,
        "resources": inputs.resources,
    }))
}

/// A passing result available for reuse.
#[derive(Clone, Debug)]
pub(crate) struct Reusable {
    /// Where the result was measured: its report and case directory.
    pub(crate) origin: String,
    pub(crate) resources: Option<crate::accounting::Resources>,
}

/// Passing results by reuse key, from earlier reports.
#[derive(Debug, Default)]
pub(crate) struct Index {
    results: BTreeMap<String, Reusable>,
}

impl Index {
    /// Read `report.json` files, run directories holding one, or published
    /// `accounting.json` files.
    pub(crate) fn load(paths: &[PathBuf]) -> Result<Self, String> {
        let mut index = Self::default();
        for path in paths {
            let file = if path.is_dir() {
                path.join("report.json")
            } else {
                path.clone()
            };
            let data: Value = serde_json::from_slice(
                &fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?,
            )
            .map_err(|e| format!("{}: {e}", file.display()))?;
            let rows = data["results"]
                .as_array()
                .or_else(|| data["cases"].as_array())
                .ok_or_else(|| format!("{} has no results", file.display()))?;
            for row in rows {
                index.add(row, &file);
            }
        }
        Ok(index)
    }

    fn add(&mut self, row: &Value, file: &Path) {
        let Some(key) = row["reuse_key"].as_str() else {
            return;
        };
        // Only a clean single-attempt pass that executed. FLAKY, XFAIL and
        // fixture-only results are never reused.
        if row["outcome"] != json!(Outcome::Pass) || row["phase"] != json!(Phase::Execute) {
            return;
        }
        let resources = match row.get("resources").filter(|value| !value.is_null()) {
            Some(value) => match serde_json::from_value(value.clone()) {
                Ok(resources) => Some(resources),
                Err(_) => return,
            },
            None => None,
        };
        let origin = row["reused_from"].as_str().map_or_else(
            || {
                format!(
                    "{} ({})",
                    file.display(),
                    row["artifacts"].as_str().unwrap_or("published accounting")
                )
            },
            str::to_owned,
        );
        self.results
            .entry(key.to_owned())
            .or_insert(Reusable { origin, resources });
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Reusable> {
        self.results.get(key)
    }

    pub(crate) fn len(&self) -> usize {
        self.results.len()
    }
}

/// Whether a run may reuse an earlier result for this case.
pub(crate) fn eligible(result: &CaseResult, needs_resources: bool, reusable: &Reusable) -> bool {
    result.backend == smoke_core::Backend::Headless
        && (!needs_resources
            || reusable
                .resources
                .as_ref()
                .is_some_and(|resources| !resources.boots.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> KeyInputs<'static> {
        KeyInputs {
            case: "case",
            model: l6fw::Model::L6max,
            backend: smoke_core::Backend::Headless,
            definition: "definition",
            firmware: "firmware",
            sd_modules: None,
            update_package: None,
            update_card_package: None,
            installed: None,
            resources: false,
        }
    }

    #[test]
    fn every_input_changes_the_key() {
        let base = key(&inputs());
        let variants = [
            KeyInputs {
                case: "other",
                ..inputs()
            },
            KeyInputs {
                model: l6fw::Model::L6,
                ..inputs()
            },
            KeyInputs {
                backend: smoke_core::Backend::Gui,
                ..inputs()
            },
            KeyInputs {
                definition: "other",
                ..inputs()
            },
            KeyInputs {
                firmware: "other",
                ..inputs()
            },
            KeyInputs {
                sd_modules: Some("m"),
                ..inputs()
            },
            KeyInputs {
                update_package: Some("u"),
                ..inputs()
            },
            KeyInputs {
                update_card_package: Some("u"),
                ..inputs()
            },
            KeyInputs {
                installed: Some("i"),
                ..inputs()
            },
            KeyInputs {
                resources: true,
                ..inputs()
            },
        ];
        for variant in variants {
            assert_ne!(key(&variant), base);
        }
    }

    #[test]
    fn installed_binaries_ignore_manifests_and_other_files() {
        let root = std::env::temp_dir().join(format!("l6test-installed-{}", std::process::id()));
        for (dir, _) in INSTALLED {
            fs::create_dir_all(root.join(dir).join("L6max")).unwrap();
            fs::write(root.join(dir).join("L6max/a.bin"), b"a").unwrap();
            fs::write(root.join(dir).join("manifest.json"), b"1").unwrap();
        }
        let modules = root.join(INSTALLED[1].0);
        fs::write(modules.join("accounting.json"), b"1").unwrap();
        let base = installed_binaries(&root).unwrap();
        fs::write(modules.join("manifest.json"), b"2").unwrap();
        fs::write(modules.join("accounting.json"), b"2").unwrap();
        assert_eq!(installed_binaries(&root).unwrap(), base);
        fs::write(modules.join("L6max/a.bin"), b"b").unwrap();
        assert_ne!(installed_binaries(&root).unwrap(), base);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_clean_executed_passes_are_indexed() {
        let dir = std::env::temp_dir().join(format!("l6test-reuse-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("report.json");
        let row = |key: &str, outcome: &str, phase: &str| {
            json!({"case": key, "reuse_key": key, "outcome": outcome, "phase": phase,
                   "artifacts": "/run/case"})
        };
        fs::write(
            &file,
            serde_json::to_vec(&json!({"results": [
                row("pass", "PASS", "execute"),
                row("flaky", "FLAKY", "execute"),
                row("fixture", "PASS", "fixture"),
                row("fail", "FAIL", "execute"),
                {"case": "old", "outcome": "PASS", "phase": "execute"},
                {"case": "chained", "reuse_key": "chained", "outcome": "PASS",
                 "phase": "execute", "reused_from": "first run"},
            ]}))
            .unwrap(),
        )
        .unwrap();
        let index = Index::load(std::slice::from_ref(&dir)).unwrap();
        assert_eq!(index.len(), 2);
        assert!(index.get("pass").unwrap().origin.contains("/run/case"));
        assert_eq!(index.get("chained").unwrap().origin, "first run");
        assert!(index.get("flaky").is_none() && index.get("fixture").is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
