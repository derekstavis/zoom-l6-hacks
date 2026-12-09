//! Consumer-neutral resource accounting. No website or emulator UI paths.
use crate::report::{CaseResult, Outcome};
use l6fw::Model;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use smoke_core::{Scenario, resources::Boot};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Selection {
    pub(crate) firmware: Vec<String>,
    pub(crate) installed_firmware: Vec<String>,
    pub(crate) installed_sd: Vec<String>,
    pub(crate) sd_bundle: Option<Vec<String>>,
    pub(crate) sd_bundle_mode: Option<String>,
    pub(crate) effects: BTreeMap<String, String>,
    pub(crate) update_firmware: Vec<String>,
    /// A firmware update can change the composition between boots.
    pub(crate) update_lifecycle: bool,
}

impl Selection {
    pub fn new(scenario: &Scenario, model: Model) -> Self {
        let sorted = |mut patches: Vec<String>| {
            patches.sort();
            patches
        };
        Self {
            firmware: sorted(scenario.patches.clone()),
            installed_firmware: sorted(scenario.installed_patches.clone()),
            installed_sd: sorted(scenario.installed_sd_patches.clone()),
            sd_bundle: scenario.sd_patches.clone().map(sorted),
            sd_bundle_mode: scenario.sd_bundle_mode.clone(),
            effects: scenario.effect_replacements.clone(),
            update_firmware: sorted(
                scenario
                    .update_patches
                    .get(&model)
                    .cloned()
                    .unwrap_or_default(),
            ),
            update_lifecycle: scenario.update_fixture.is_some(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Resources {
    pub selection: Option<Selection>,
    pub workload_sha256: Option<String>,
    pub boots: Vec<Boot>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub members: BTreeMap<String, Resources>,
}

fn case_row(case: &CaseResult) -> Value {
    json!({
        "case": case.case,
        "model": case.model,
        "backend": case.backend,
        "outcome": case.outcome,
        "phase": case.phase,
        "identity": case.identity,
        "resources": case.resources,
        "attempts": case.attempts.iter().map(|attempt| json!({
            "outcome": attempt.outcome, "phase": attempt.phase,
            "identity": attempt.identity, "resources": attempt.resources,
        })).collect::<Vec<_>>(),
    })
}

fn encode(outcome: &str, cases: &[CaseResult], assets: Option<&str>) -> Result<Vec<u8>, String> {
    let mut data = json!({
        "schema": 1,
        "method": "guarded-heap-low-water",
        "outcome": outcome,
        "cases": cases.iter().map(case_row).collect::<Vec<_>>(),
    });
    if let Some(assets) = assets {
        data["sources"] = json!({"assets": assets});
    }
    serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())
}

pub fn write(directory: &Path, outcome: &str, cases: &[CaseResult]) -> Result<(), String> {
    write_json(directory, &encode(outcome, cases, None)?)
}

fn write_json(directory: &Path, data: &[u8]) -> Result<(), String> {
    let path = directory.join("accounting.json");
    let temp = directory.join(format!(".accounting-{}.tmp", std::process::id()));
    fs::write(&temp, data)
        .and_then(|()| fs::rename(&temp, &path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Keep evidence for every run locally. Only replace the caller's output
/// file when the run passes.
pub fn write_run(
    directory: &Path,
    copy_to: Option<&Path>,
    outcome: Outcome,
    cases: &[CaseResult],
    assets: Option<&str>,
) -> Result<(), String> {
    let data = encode(&outcome.to_string(), cases, assets)?;
    write_json(directory, &data)?;
    if let Some(target) = copy_to {
        if outcome == Outcome::Pass {
            write_json(target, &data)?;
        } else {
            tracing::warn!(directory = %target.display(), "accounting output left unchanged because the run did not pass");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use smoke_core::Backend;

    #[test]
    fn only_passing_runs_replace_the_external_copy() {
        let base = std::env::temp_dir().join(format!("l6-accounting-test-{}", std::process::id()));
        let run = base.join("run");
        let target = base.join("target");
        fs::create_dir_all(&run).unwrap();
        fs::create_dir_all(&target).unwrap();
        let file = "accounting.json";
        fs::write(target.join(file), "previous").unwrap();

        write_run(&run, Some(&target), Outcome::Fail, &[], None).unwrap();
        assert_eq!(fs::read(target.join(file)).unwrap(), b"previous");
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(run.join(file)).unwrap()).unwrap()["outcome"],
            "FAIL"
        );

        write_run(&run, Some(&target), Outcome::Pass, &[], Some("measured")).unwrap();
        assert_eq!(
            fs::read(target.join(file)).unwrap(),
            fs::read(run.join(file)).unwrap()
        );
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn index_reports_unmeasured_cases_without_fabricating_heap() {
        let mut case =
            CaseResult::new("case", Model::L6, Backend::Headless, Path::new("/run/case"));
        case.resources = Some(Resources::default());
        let row = case_row(&case);
        assert_eq!(row["outcome"], "BLOCKED");
        assert_eq!(row["resources"]["boots"], json!([]));
    }
}
