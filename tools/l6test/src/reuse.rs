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
//! - for cases whose child installs patches, the patched package and SD
//!   modules it will install, composed by the same host code ahead of time;
//! - for the patch-parity case, which tests the composer itself, the prebuilt
//!   patch assets digest that also checks `accounting.json`;
//! - whether the run measured resources. A run that does not measure also
//!   accepts a result that did ([`crate::case`] looks up both keys).
//!
//! The harness and the QEMU executable are not keyed; see
//! `docs/development/testing.md#reusing-results`.
use crate::{
    hashing::digest,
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
const KEY_VERSION: u32 = 3;

/// Whether the case child installs patches into the guest itself.
pub(crate) fn child_installs_patches(scenario: &Scenario) -> bool {
    !scenario.installed_patches.is_empty() || !scenario.installed_sd_patches.is_empty()
}

/// Whether the case tests the patch composer rather than its output.
pub(crate) fn tests_composer(scenario: &Scenario) -> bool {
    scenario
        .step
        .iter()
        .any(|step| matches!(step.action, smoke_core::Action::PatchParityPrepare))
}

/// How a run keys its results, and the earlier results it may reuse.
pub(crate) struct Keys {
    /// The prebuilt patch assets digest; see [`KeyInputs::patch_assets`].
    pub(crate) patch_assets: String,
    /// Passing results from `--reuse` reports, if any were given.
    pub(crate) earlier: Option<Index>,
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
    /// What the case child installs; see [`installed`].
    pub(crate) installed: Option<&'a str>,
    /// The prebuilt patch assets, for a case that tests the composer.
    pub(crate) patch_assets: Option<&'a str>,
    pub(crate) resources: bool,
}

/// The reuse key, and the values it digests, which a report keeps so a
/// later plan can say which input changed.
pub(crate) fn key(inputs: &KeyInputs) -> (String, Value) {
    let values = json!({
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
        "patch_assets": inputs.patch_assets,
        "resources": inputs.resources,
    });
    (digest(&values), values)
}

/// The first key input that differs from an earlier result's, in key order.
pub(crate) fn changed(now: &Value, earlier: &Value) -> &'static str {
    [
        "version",
        "definition",
        "firmware",
        "sd_modules",
        "update_package",
        "update_card_package",
        "installed",
        "patch_assets",
        "resources",
    ]
    .into_iter()
    .find(|field| now[field] != earlier[field])
    .unwrap_or("none")
}

/// A passing result available for reuse.
#[derive(Clone, Debug)]
pub(crate) struct Reusable {
    /// Where the result was measured: its report and case directory.
    pub(crate) origin: String,
    pub(crate) resources: Option<crate::accounting::Resources>,
    /// What the guest ran there, recorded as the reused result's identity.
    pub(crate) identity: Option<Value>,
}

/// Passing results by reuse key, from earlier reports.
#[derive(Debug, Default)]
pub(crate) struct Index {
    results: BTreeMap<String, Reusable>,
    /// The key inputs of each case, model and backend's earliest listed
    /// passing result, for explaining a key that matches none.
    inputs: BTreeMap<(String, String, String), Value>,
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
        if let Some(inputs) = row.get("reuse_inputs").filter(|value| !value.is_null()) {
            let name = |field: &str| row[field].as_str().unwrap_or_default().to_owned();
            self.inputs
                .entry((name("case"), name("model"), name("backend")))
                .or_insert_with(|| inputs.clone());
        }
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
        self.results.entry(key.to_owned()).or_insert(Reusable {
            origin,
            resources,
            identity: row
                .get("identity")
                .filter(|value| !value.is_null())
                .cloned(),
        });
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Reusable> {
        self.results.get(key)
    }

    /// The key inputs of an earlier result for the same row.
    pub(crate) fn inputs(&self, case: &str, model: &str, backend: &str) -> Option<&Value> {
        self.inputs
            .get(&(case.to_owned(), model.to_owned(), backend.to_owned()))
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
            patch_assets: None,
            resources: false,
        }
    }

    #[test]
    fn every_input_changes_the_key() {
        let base = key(&inputs()).0;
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
                patch_assets: Some("a"),
                ..inputs()
            },
            KeyInputs {
                resources: true,
                ..inputs()
            },
        ];
        for variant in variants {
            assert_ne!(key(&variant).0, base);
        }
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
