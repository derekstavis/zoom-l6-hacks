//! Records: where a run finds outputs it does not have to produce.
//!
//! Every test is a node: its key digests its model, backend and inputs (see
//! [`crate::plan::Planned::inputs`]), the same way an artifact's key digests
//! its recipe and inputs. A test whose key a record holds is up to date: its
//! recorded result stands and the test does not run. A test is keyed by
//! what the guest runs, never by the sources or tools that produced it, so a
//! change that leaves those bytes identical runs nothing:
//!
//! - the case definition, from the case matrix;
//! - the firmware the guest boots, patched or stock;
//! - the SD modules the driver puts on the card;
//! - for update tests, the update package and the bytes staged on the card;
//! - for tests whose child installs patches, the patched package and SD
//!   modules it will install, composed by the same host code ahead of time;
//! - for the patch-parity test, which tests the composer itself, the prebuilt
//!   patch assets digest that also checks `accounting.json`.
//!
//! The case id is not an input, so renaming a case runs nothing. Whether a
//! run measures resources is not either: a run that measures needs a
//! recorded result that carries measurements.
//!
//! Records come from other runs (`--records`) and published accounting.
//! The harness and the QEMU executable are not inputs; see
//! `docs/development/testing.md#records`.
use crate::{
    nodes::{Input, Node},
    report::{ARTIFACTS, CaseResult, Outcome, Phase, RESULTS},
};
use serde_json::{Value, json};
use smoke_core::Scenario;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Bumped when what a test key means changes, so older keys never match.
const KEY_VERSION: u32 = 4;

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

/// A test's key: its model, backend and inputs.
pub(crate) fn test_key(
    model: l6fw::Model,
    backend: smoke_core::Backend,
    inputs: &BTreeMap<String, Input>,
) -> String {
    crate::nodes::key(
        "guest",
        "",
        &json!({"version": KEY_VERSION, "model": model, "backend": backend}),
        inputs,
    )
}

/// How a run keys its tests, and the records it may find them in.
pub(crate) struct Keys {
    /// The prebuilt patch assets digest, an input of the composer test.
    pub(crate) patch_assets: String,
    /// The records `--records` named and the committed baseline.
    pub(crate) records: Option<Records>,
    /// `--force`: addresses that are stale whatever the records say.
    pub(crate) force: String,
}

impl Keys {
    /// Whether `--force` makes the address stale.
    pub(crate) fn forced(&self, address: &str) -> bool {
        !self.force.is_empty() && crate::select::case_matches(&self.force, address)
    }
}

/// A result a record holds.
#[derive(Clone, Debug)]
pub(crate) struct Recorded {
    /// Where it was recorded: its records and case directory.
    pub(crate) origin: String,
    pub(crate) resources: Option<crate::accounting::Resources>,
    /// What the guest ran there, kept as the result's identity.
    pub(crate) identity: Option<Value>,
}

impl Recorded {
    /// Whether this result stands for a test in a run that does or does
    /// not measure resources. GUI results always run again.
    pub(crate) fn satisfies(&self, result: &CaseResult, measures: bool) -> bool {
        result.backend == smoke_core::Backend::Headless
            && (!measures
                || self
                    .resources
                    .as_ref()
                    .is_some_and(|resources| !resources.boots.is_empty()))
    }
}

/// What a run knows from records: passing results by test key, the inputs
/// each test was recorded with, and the nodes those inputs name.
#[derive(Debug, Default)]
pub(crate) struct Records {
    results: BTreeMap<String, Recorded>,
    /// The key and inputs of each test's first listed passing result, by
    /// address, for explaining a test whose key no record holds.
    tests: BTreeMap<String, (String, BTreeMap<String, Input>)>,
    /// Nodes from the records' `artifacts.json`, by key.
    nodes: BTreeMap<String, Node>,
}

impl Records {
    /// Read run directories, their `results.json`, or published
    /// `accounting.json` files. A run directory's `artifacts.json`, when
    /// present, adds the nodes its results name.
    pub(crate) fn load(paths: &[PathBuf]) -> Result<Self, String> {
        let mut records = Self::default();
        for path in paths {
            let (file, artifacts) = if path.is_dir() {
                (path.join(RESULTS), Some(path.join(ARTIFACTS)))
            } else {
                (path.clone(), path.parent().map(|dir| dir.join(ARTIFACTS)))
            };
            let data = read_json(&file)?;
            let results = data["results"]
                .as_array()
                .or_else(|| data["cases"].as_array())
                .ok_or_else(|| format!("{} has no results", file.display()))?;
            let run = data["run"].as_str().map_or_else(
                || {
                    if data["method"].is_string() {
                        "published accounting".to_owned()
                    } else {
                        "an unnamed run".to_owned()
                    }
                },
                str::to_owned,
            );
            for result in results {
                records.add(result, &run);
            }
            if let Some(artifacts) = artifacts.filter(|file| file.is_file()) {
                let data = read_json(&artifacts)?;
                let nodes: BTreeMap<String, Node> =
                    serde_json::from_value(data["nodes"].clone())
                        .map_err(|e| format!("{}: {e}", artifacts.display()))?;
                for (key, node) in nodes {
                    records.nodes.entry(key).or_insert(node);
                }
            }
        }
        Ok(records)
    }

    /// Add the committed baseline. Records named with `--records` come
    /// first.
    pub(crate) fn add_baseline(&mut self, baseline: &crate::baseline::Baseline) {
        for entry in &baseline.results {
            self.results.entry(entry.key.clone()).or_insert(Recorded {
                origin: entry.recorded_in.clone(),
                resources: entry.resources.clone(),
                identity: None,
            });
            self.tests
                .entry(entry.test.clone())
                .or_insert((entry.key.clone(), entry.inputs.clone()));
        }
        for (key, node) in &baseline.artifacts {
            self.nodes
                .entry(key.clone())
                .or_insert_with(|| node.clone());
        }
    }

    fn add(&mut self, result: &Value, run: &str) {
        let Some(key) = result["key"].as_str() else {
            return;
        };
        // Only a clean single-attempt pass that executed. FLAKY, XFAIL and
        // fixture-only results are never recorded as up to date.
        if result["outcome"] != json!(Outcome::Pass) || result["phase"] != json!(Phase::Execute) {
            return;
        }
        let resources = match result.get("resources").filter(|value| !value.is_null()) {
            Some(value) => match serde_json::from_value(value.clone()) {
                Ok(resources) => Some(resources),
                Err(_) => return,
            },
            None => None,
        };
        if let (Some(test), Ok(inputs)) = (
            result["test"].as_str(),
            serde_json::from_value::<BTreeMap<String, Input>>(result["inputs"].clone()),
        ) {
            self.tests
                .entry(test.to_owned())
                .or_insert((key.to_owned(), inputs));
        }
        // Where the result ran: the run it names, never a local path, so a
        // baseline that records it reads the same on every machine.
        let origin = result["recorded_in"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| run.to_owned());
        self.results.entry(key.to_owned()).or_insert(Recorded {
            origin,
            resources,
            identity: result
                .get("identity")
                .filter(|value| !value.is_null())
                .cloned(),
        });
    }

    /// The result recorded for a test key.
    pub(crate) fn get(&self, key: &str) -> Option<&Recorded> {
        self.results.get(key)
    }

    /// The key and inputs a test was recorded with.
    pub(crate) fn test(&self, test: &str) -> Option<&(String, BTreeMap<String, Input>)> {
        self.tests.get(test)
    }

    /// A node the records name.
    pub(crate) fn node(&self, key: &str) -> Option<&Node> {
        self.nodes.get(key)
    }

    pub(crate) fn len(&self) -> usize {
        self.results.len()
    }
}

/// Why a test whose inputs a record holds is stale: the deepest input that
/// differs, followed through the nodes both sides know, such as
/// `source.firmware/l6max changed` or `package.l6max.fw-midi-sync: recipe changed`.
pub(crate) fn cause(
    now: &BTreeMap<String, Input>,
    before: &BTreeMap<String, Input>,
    current: &BTreeMap<String, Node>,
    records: &Records,
) -> String {
    let mut causes = changed(now, before, current, records, 0);
    causes.sort();
    causes.dedup();
    if causes.is_empty() {
        "inputs unchanged".into()
    } else {
        causes.join("; ")
    }
}

fn changed(
    now: &BTreeMap<String, Input>,
    before: &BTreeMap<String, Input>,
    current: &BTreeMap<String, Node>,
    records: &Records,
    depth: usize,
) -> Vec<String> {
    let mut causes = Vec::new();
    for role in now
        .keys()
        .chain(before.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        match (now.get(role), before.get(role)) {
            (Some(a), Some(b)) if a.digest == b.digest => {}
            (Some(_), None) => causes.push(format!("{role} added")),
            (None, Some(_)) => causes.push(format!("{role} removed")),
            (Some(a), Some(b)) => {
                let nodes = a
                    .node
                    .as_ref()
                    .and_then(|key| current.get(key))
                    .zip(b.node.as_ref().and_then(|key| records.node(key)));
                causes.extend(match nodes {
                    Some((a, b)) if depth < 16 => node_change(a, b, current, records, depth),
                    Some((a, _)) => vec![format!("{} changed", a.address)],
                    None => vec![format!("{role} changed")],
                });
            }
            (None, None) => unreachable!(),
        }
    }
    causes
}

fn node_change(
    now: &Node,
    before: &Node,
    current: &BTreeMap<String, Node>,
    records: &Records,
    depth: usize,
) -> Vec<String> {
    if now.built_by == "source" {
        return vec![format!("{} changed", now.address)];
    }
    let mut causes = Vec::new();
    if now.built_by != before.built_by || now.tool != before.tool {
        causes.push(format!("{}: {} changed", now.address, now.built_by));
    }
    if now.recipe != before.recipe {
        causes.push(format!("{}: recipe changed", now.address));
    }
    causes.extend(changed(
        &now.inputs,
        &before.inputs,
        current,
        records,
        depth + 1,
    ));
    if causes.is_empty() {
        // Same tool, recipe and inputs, different output: not reproducible.
        causes.push(format!("{} changed", now.address));
    }
    causes
}

/// A test's inputs, role by role and down through the nodes that produced
/// them, each marked against the records: `=` unchanged, `~` changed, `+`
/// not recorded.
pub(crate) fn explain(
    result: &crate::report::CaseResult,
    current: &BTreeMap<String, Node>,
    records: &Records,
) -> String {
    let recorded = records.test(&result.test);
    let state = match (recorded, &result.key) {
        (None, _) => "new",
        (Some((key, _)), Some(now)) if key == now => "up to date",
        _ => "stale",
    };
    let mut text = format!("{} ({state})\n", result.test);
    let before = recorded.map(|(_, inputs)| inputs);
    explain_inputs(&mut text, &result.inputs, before, current, records, 1);
    text
}

fn explain_inputs(
    text: &mut String,
    now: &BTreeMap<String, Input>,
    before: Option<&BTreeMap<String, Input>>,
    current: &BTreeMap<String, Node>,
    records: &Records,
    depth: usize,
) {
    for (role, input) in now {
        let old = before.and_then(|before| before.get(role));
        let mark = match old {
            None => '+',
            Some(old) if old.digest == input.digest => '=',
            Some(_) => '~',
        };
        let node = input.node.as_ref().and_then(|key| current.get(key));
        let indent = "  ".repeat(depth);
        let short = |digest: &str| digest.chars().take(12).collect::<String>();
        match node {
            Some(node) => text.push_str(&format!(
                "{indent}{mark} {role}: {} [{}] {}{}\n",
                node.address,
                node.built_by,
                short(&input.digest),
                old.filter(|_| mark == '~')
                    .map(|old| format!(" (was {})", short(&old.digest)))
                    .unwrap_or_default(),
            )),
            None => text.push_str(&format!(
                "{indent}{mark} {role}: {}\n",
                short(&input.digest)
            )),
        }
        // Follow a changed input to the nodes that changed it.
        if mark == '~'
            && let Some(node) = node
        {
            let old_node = old
                .and_then(|old| old.node.as_ref())
                .and_then(|key| records.node(key));
            if node.built_by != "source" {
                if old_node.is_some_and(|old| old.tool != node.tool) {
                    text.push_str(&format!("{indent}  ~ {} changed\n", node.built_by));
                }
                if old_node.is_some_and(|old| old.recipe != node.recipe) {
                    text.push_str(&format!("{indent}  ~ recipe: {}\n", node.recipe));
                }
                explain_inputs(
                    text,
                    &node.inputs,
                    old_node.map(|old| &old.inputs),
                    current,
                    records,
                    depth + 1,
                );
            }
        }
    }
}

/// `changes.mmd`: each cause and the stale tests it makes, as a Mermaid
/// flowchart.
pub(crate) fn changes_diagram(causes: &BTreeMap<String, Vec<&str>>) -> String {
    let mut text = String::from("flowchart LR\n");
    for (index, (cause, tests)) in causes.iter().enumerate() {
        let label = |text: &str| text.replace('"', "'");
        text.push_str(&format!(
            "  cause{index}[\"{}\"] --> tests{index}[\"{} stale: {}{}\"]\n",
            label(cause),
            tests.len(),
            tests
                .iter()
                .take(3)
                .map(|test| label(test))
                .collect::<Vec<_>>()
                .join("<br>"),
            if tests.len() > 3 { "<br>…" } else { "" }
        ));
    }
    text
}

fn read_json(file: &Path) -> Result<Value, String> {
    serde_json::from_slice(&fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?)
        .map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use l6fw::Model;
    use smoke_core::Backend;

    fn inputs() -> BTreeMap<String, Input> {
        BTreeMap::from([
            ("definition".into(), Input::value("definition")),
            ("firmware".into(), Input::value("firmware")),
        ])
    }

    #[test]
    fn the_model_backend_and_every_input_change_the_key() {
        let base = test_key(Model::L6max, Backend::Headless, &inputs());
        assert_ne!(test_key(Model::L6, Backend::Headless, &inputs()), base);
        assert_ne!(test_key(Model::L6max, Backend::Gui, &inputs()), base);
        for role in ["definition", "firmware"] {
            let mut changed = inputs();
            changed.insert(role.into(), Input::value("other"));
            assert_ne!(test_key(Model::L6max, Backend::Headless, &changed), base);
        }
        let mut more = inputs();
        more.insert("modules".into(), Input::value("m"));
        assert_ne!(test_key(Model::L6max, Backend::Headless, &more), base);
    }

    /// Committed records name these keys on every platform: a change here
    /// makes every record stale, and needs a `KEY_VERSION` bump.
    #[test]
    fn keys_are_stable() {
        assert_eq!(
            test_key(Model::L6max, Backend::Headless, &inputs()),
            "67c54a295df613ac5c5ccfd954d7eace3f463bd597b37f683eab354e6f50f53d"
        );
        assert_eq!(
            crate::nodes::key(
                "patch-wasm",
                "tool",
                &json!({"patches": ["midi-sync"], "loader": false}),
                &BTreeMap::from([("package".into(), Input::value("package"))]),
            ),
            "15c81f5385362d5a4a7fa90446e5d22489eb8de858ac5ae4f48f9a8862e94219"
        );
    }

    #[test]
    fn a_key_depends_on_digests_not_on_which_node_produced_them() {
        let mut named = inputs();
        named.get_mut("firmware").unwrap().node = Some("node".into());
        assert_eq!(
            test_key(Model::L6max, Backend::Headless, &named),
            test_key(Model::L6max, Backend::Headless, &inputs())
        );
    }

    fn node(address: &str, recipe: Value, inputs: BTreeMap<String, Input>) -> Node {
        Node {
            address: address.into(),
            built_by: "l6patch".into(),
            tool: String::new(),
            recipe,
            inputs,
            digest: String::new(),
            outputs: BTreeMap::new(),
        }
    }

    #[test]
    fn a_cause_follows_inputs_to_the_source_that_changed() {
        let source = |digest: &str| Input {
            digest: digest.into(),
            node: Some(format!("source-{digest}")),
        };
        let package = |digest: &str, from: &str| Input {
            digest: digest.into(),
            node: Some(format!("package-{from}")),
        };
        let mut records = Records::default();
        records.nodes.insert(
            "package-old".into(),
            node(
                "package.l6max.fw-a",
                json!(1),
                BTreeMap::from([("package".into(), source("old"))]),
            ),
        );
        records.nodes.insert(
            "source-old".into(),
            node("source.firmware/l6max", Value::Null, BTreeMap::new()),
        );
        let current = BTreeMap::from([
            (
                "package-new".to_owned(),
                node(
                    "package.l6max.fw-a",
                    json!(1),
                    BTreeMap::from([("package".into(), source("new"))]),
                ),
            ),
            (
                "source-new".to_owned(),
                node("source.firmware/l6max", Value::Null, BTreeMap::new()),
            ),
        ]);
        let now = BTreeMap::from([
            ("definition".to_owned(), Input::value("d")),
            ("firmware".to_owned(), package("p2", "new")),
        ]);
        let before = BTreeMap::from([
            ("definition".to_owned(), Input::value("d")),
            ("firmware".to_owned(), package("p1", "old")),
        ]);
        assert_eq!(
            cause(&now, &before, &current, &records),
            "source.firmware/l6max changed"
        );
        let mut recipe = current.clone();
        recipe.get_mut("package-new").unwrap().recipe = json!(2);
        assert_eq!(
            cause(&now, &before, &recipe, &records),
            "package.l6max.fw-a: recipe changed; source.firmware/l6max changed"
        );
        let mut definition = now.clone();
        definition.insert("definition".into(), Input::value("e"));
        definition.insert("firmware".into(), package("p1", "old"));
        assert_eq!(
            cause(&definition, &before, &current, &records),
            "definition changed"
        );
    }

    #[test]
    fn only_clean_executed_passes_are_recorded() {
        let dir = std::env::temp_dir().join(format!("l6test-records-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let row = |key: &str, outcome: &str, phase: &str| {
            json!({"test": format!("test.l6max.{key}.headless"), "case": key, "key": key,
                   "outcome": outcome, "phase": phase, "artifacts": "/run/case",
                   "inputs": {"definition": {"digest": "d"}}})
        };
        fs::write(
            dir.join(RESULTS),
            serde_json::to_vec(&json!({"results": [
                row("pass", "PASS", "execute"),
                row("flaky", "FLAKY", "execute"),
                row("fixture", "PASS", "fixture"),
                row("fail", "FAIL", "execute"),
                {"case": "old", "outcome": "PASS", "phase": "execute"},
                {"case": "chained", "key": "chained", "outcome": "PASS",
                 "phase": "execute", "recorded_in": "first run"},
            ]}))
            .unwrap(),
        )
        .unwrap();
        let records = Records::load(std::slice::from_ref(&dir)).unwrap();
        assert_eq!(records.len(), 2);
        assert!(
            records
                .get("pass")
                .unwrap()
                .origin
                .contains("an unnamed run")
        );
        assert_eq!(records.get("chained").unwrap().origin, "first run");
        assert!(records.get("flaky").is_none() && records.get("fixture").is_none());
        assert!(records.test("test.l6max.pass.headless").is_some());
        fs::remove_dir_all(dir).unwrap();
    }
}
