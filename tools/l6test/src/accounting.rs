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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resident_free_bytes: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub members: BTreeMap<String, Resources>,
}

/// Free resident patch capacity: from a patched boot's report, or computed
/// for stock firmware from its unpacked files.
pub fn resident_free_bytes(
    report: Option<&Value>,
    firmware: &Path,
    model: Model,
    patched: bool,
) -> Result<u32, String> {
    if patched {
        return report
            .and_then(|report| report["resident_free_bytes"].as_u64())
            .and_then(|bytes| u32::try_from(bytes).ok())
            .ok_or_else(|| "the patch report has no resident capacity".into());
    }
    let length = fs::metadata(firmware.join("main_firmware.bin"))
        .map_err(|err| err.to_string())?
        .len();
    let length = u32::try_from(length).map_err(|err| err.to_string())?;
    let padding =
        fs::read(firmware.join("padding_before_secondary.bin")).map_err(|err| err.to_string())?;
    Ok(patch_wasm::stock_resident_free_bytes(
        model, length, &padding,
    ))
}

fn case_row(case: &CaseResult) -> Value {
    json!({
        "test": case.test,
        "case": case.case,
        "model": case.model,
        "backend": case.backend,
        "outcome": case.outcome,
        "phase": case.phase,
        "identity": case.identity,
        "resources": case.resources,
        "key": case.key,
        "inputs": case.inputs,
        "recorded_in": case.recorded_in,
        "attempts": case.attempts.iter().map(|attempt| json!({
            "outcome": attempt.outcome, "phase": attempt.phase,
            "identity": attempt.identity, "resources": attempt.resources,
        })).collect::<Vec<_>>(),
    })
}

fn encode(
    outcome: &str,
    cases: &[CaseResult],
    assets: Option<&str>,
    run: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut data = json!({
        "schema": l6patch::prebuilt::accounting::SCHEMA,
        "method": "guarded-heap-low-water",
        "outcome": outcome,
        "cases": cases.iter().map(case_row).collect::<Vec<_>>(),
    });
    if let Some(assets) = assets {
        data["sources"] = json!({"assets": assets});
    }
    if let Some(run) = run {
        data["run"] = json!(run);
    }
    serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())
}

pub fn write(directory: &Path, outcome: &str, cases: &[CaseResult]) -> Result<(), String> {
    write_json(directory, &encode(outcome, cases, None, None)?)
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
    run: Option<&str>,
) -> Result<(), String> {
    let data = encode(&outcome.to_string(), cases, assets, run)?;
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

    use crate::{catalog, hashing, report::Phase};
    use std::collections::BTreeSet;

    const PUBLISHED_REPORT: &str = "web/public/loadable-patches/accounting.json";
    type Workloads = BTreeMap<(String, Model), String>;

    #[derive(Deserialize)]
    struct PublishedReport {
        outcome: Outcome,
        cases: Vec<PublishedCase>,
    }

    #[derive(Clone, Deserialize)]
    struct PublishedCase {
        case: String,
        model: Model,
        backend: Backend,
        outcome: Outcome,
        phase: Phase,
        resources: Option<Resources>,
    }

    fn read_published(root: &Path) -> PublishedReport {
        let path = root.join(PUBLISHED_REPORT);
        let bytes = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    fn check_workloads(expected: &Workloads, cases: &[PublishedCase]) -> Result<(), String> {
        let mut missing: BTreeSet<_> = expected.keys().cloned().collect();
        for case in cases {
            let key = (case.case.clone(), case.model);
            let label = format!("{}/{}", case.case, case.model);
            let workload = expected
                .get(&key)
                .ok_or_else(|| format!("unexpected prebuilt measurement for {label}"))?;
            if !missing.remove(&key) {
                return Err(format!("duplicate prebuilt measurement for {label}"));
            }
            if case.backend != Backend::Headless
                || case.outcome != Outcome::Pass
                || case.phase != Phase::Execute
            {
                return Err(format!("{label} did not pass a headless execution"));
            }
            let resources = case
                .resources
                .as_ref()
                .ok_or_else(|| format!("{label} has no resource measurements"))?;
            if resources.workload_sha256.as_deref() != Some(workload.as_str()) {
                return Err(format!("stale workload for {label}"));
            }
            if resources.boots.is_empty()
                || resources
                    .boots
                    .iter()
                    .any(|boot| boot.heap.is_none() || boot.main_fixture_bytes.is_none())
            {
                return Err(format!("{label} has incomplete RAM or MAIN measurements"));
            }
            if resources.resident_free_bytes.is_none() {
                return Err(format!("{label} has no resident patch capacity"));
            }
        }
        if let Some((case, model)) = missing.first() {
            return Err(format!(
                "{} prebuilt measurements missing, starting with {case}/{model}",
                missing.len()
            ));
        }
        Ok(())
    }

    #[test]
    fn published_prebuilt_accounting_matches_matrix() {
        let root = l6max_host::paths::repository_root();
        let catalog = catalog::load(&root).unwrap();
        let expected: Workloads = catalog
            .generated
            .iter()
            .filter(|case| crate::patch_matrix::is_prebuilt(&case.id))
            .map(|case| {
                let model = case.model.parse().unwrap();
                let scenario = catalog.scenarios.get(&case.id).unwrap().unwrap();
                let workload = catalog::resolved_scenario(scenario, model).unwrap();
                ((case.id.clone(), model), hashing::digest(&workload))
            })
            .collect();
        assert!(!expected.is_empty(), "no prebuilt workloads in the matrix");
        let report = read_published(&root);
        assert_eq!(report.outcome, Outcome::Pass);
        if let Err(error) = check_workloads(&expected, &report.cases) {
            panic!(
                "{PUBLISHED_REPORT}: {error}. Refresh it with cargo l6test run \
                 --case '*.matrix.prebuilt.*' --model all --backend headless \
                 --resource-accounting web/public/loadable-patches \
                 --records {PUBLISHED_REPORT}"
            );
        }
    }

    #[test]
    fn published_prebuilt_accounting_rejects_incomplete_or_stale_evidence() {
        let report = read_published(&l6max_host::paths::repository_root());
        let sample = report.cases.first().unwrap().clone();
        let hash = sample
            .resources
            .as_ref()
            .unwrap()
            .workload_sha256
            .clone()
            .unwrap();
        let expected = Workloads::from([((sample.case.clone(), sample.model), hash)]);
        assert!(check_workloads(&expected, std::slice::from_ref(&sample)).is_ok());
        assert!(
            check_workloads(&expected, &[])
                .unwrap_err()
                .contains("missing")
        );
        assert!(
            check_workloads(&expected, &[sample.clone(), sample.clone()])
                .unwrap_err()
                .contains("duplicate")
        );
        let mut stale = sample.clone();
        stale.resources.as_mut().unwrap().workload_sha256 = Some("stale".into());
        assert!(
            check_workloads(&expected, &[stale])
                .unwrap_err()
                .contains("stale workload")
        );
        let mut missing_capacity = sample.clone();
        missing_capacity
            .resources
            .as_mut()
            .unwrap()
            .resident_free_bytes = None;
        assert!(
            check_workloads(&expected, &[missing_capacity])
                .unwrap_err()
                .contains("no resident patch capacity")
        );
        let mut incomplete = sample;
        incomplete.resources.as_mut().unwrap().boots.clear();
        assert!(
            check_workloads(&expected, &[incomplete])
                .unwrap_err()
                .contains("incomplete")
        );
    }

    #[test]
    fn only_passing_runs_replace_the_external_copy() {
        let base = std::env::temp_dir().join(format!("l6-accounting-test-{}", std::process::id()));
        let run = base.join("run");
        let target = base.join("target");
        fs::create_dir_all(&run).unwrap();
        fs::create_dir_all(&target).unwrap();
        let file = "accounting.json";
        fs::write(target.join(file), "previous").unwrap();

        write_run(&run, Some(&target), Outcome::Fail, &[], None, None).unwrap();
        assert_eq!(fs::read(target.join(file)).unwrap(), b"previous");
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(run.join(file)).unwrap()).unwrap()["outcome"],
            "FAIL"
        );

        write_run(
            &run,
            Some(&target),
            Outcome::Pass,
            &[],
            Some("measured"),
            None,
        )
        .unwrap();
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
