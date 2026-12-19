//! The committed baseline: what every headless test's current result is,
//! and the artifacts those results depend on, so anyone can skip a test
//! whose inputs have not changed. See
//! `docs/development/testing.md#the-baseline`.
//!
//! `results.jsonl` holds one entry per test and `artifacts.jsonl` one node
//! per line, sorted, LF-terminated and free of paths or host names, so the
//! files read the same on macOS and Linux and merge line by line
//! (`merge=union` in `.gitattributes`). `run` updates them the way
//! `terraform apply` updates state: a test it brought up to date replaces
//! its entry, a test that failed keeps its old one, tests that left the
//! matrix are removed, and artifacts no entry depends on are dropped.
use crate::{
    nodes::{Input, Node},
    report::{CaseResult, Outcome, Phase},
};
use smoke_core::Backend;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// Where the baseline lives, from the repository root.
pub(crate) const DIR: &str = "tests/emulator/baseline";
const RESULTS: &str = "results.jsonl";
const ARTIFACTS: &str = "artifacts.jsonl";

/// One test's current result.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) test: String,
    pub(crate) key: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) inputs: BTreeMap<String, Input>,
    /// The run that produced the result: its tooling commit and date.
    /// Measurements stay in that run's results and in published
    /// accounting, so a run that measures reads them with `--records`.
    pub(crate) recorded_in: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    key: String,
    #[serde(flatten)]
    node: Node,
}

/// The baseline as read. A union merge may leave a test with two entries.
#[derive(Debug, Default)]
pub(crate) struct Baseline {
    pub(crate) results: Vec<Entry>,
    pub(crate) artifacts: BTreeMap<String, Node>,
}

impl Baseline {
    pub(crate) fn directory(root: &Path) -> PathBuf {
        root.join(DIR)
    }

    /// Read the baseline; a missing one is empty.
    pub(crate) fn load(root: &Path) -> Result<Self, String> {
        let dir = Self::directory(root);
        let results = lines(&dir.join(RESULTS))?
            .into_iter()
            .map(|(number, line)| {
                serde_json::from_str(&line).map_err(|e| format!("{DIR}/{RESULTS}:{number}: {e}"))
            })
            .collect::<Result<_, _>>()?;
        let mut artifacts = BTreeMap::new();
        for (number, line) in lines(&dir.join(ARTIFACTS))? {
            let artifact: Artifact = serde_json::from_str(&line)
                .map_err(|e| format!("{DIR}/{ARTIFACTS}:{number}: {e}"))?;
            crate::nodes::keep(&mut artifacts, artifact.key, artifact.node);
        }
        Ok(Self { results, artifacts })
    }

    /// Write both files, sorted, one compact JSON value per line.
    pub(crate) fn write(&self, root: &Path) -> Result<(), String> {
        let dir = Self::directory(root);
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut results = self.results.clone();
        results.sort_by(|a, b| (&a.test, &a.key).cmp(&(&b.test, &b.key)));
        results.dedup_by(|a, b| a.test == b.test && a.key == b.key);
        write_lines(
            &dir.join(RESULTS),
            results
                .iter()
                .map(|entry| serde_json::to_string(entry).unwrap()),
        )?;
        write_lines(
            &dir.join(ARTIFACTS),
            self.artifacts.iter().map(|(key, node)| {
                serde_json::to_string(&Artifact {
                    key: key.clone(),
                    node: node.clone(),
                })
                .unwrap()
            }),
        )
    }

    /// Apply a run: replace the entry of every test it brought up to date,
    /// keep the entries of tests that failed or did not run, remove tests
    /// outside `matrix`, and keep the artifacts the entries depend on.
    pub(crate) fn update(
        &mut self,
        results: &[CaseResult],
        matrix: &BTreeSet<String>,
        lineage: &BTreeMap<String, Node>,
        run: &str,
    ) {
        let mut current = BTreeMap::new();
        for result in results {
            if let Some(entry) = entry(result, run).filter(|entry| matrix.contains(&entry.test)) {
                current.insert(entry.test.clone(), entry);
            }
        }
        self.results
            .retain(|entry| matrix.contains(&entry.test) && !current.contains_key(&entry.test));
        self.results.extend(current.into_values());
        // The run's artifact replaces a recorded one of the same key: a key
        // digests inputs, not the artifacts that produced them, so the
        // recorded one may still name inputs the run no longer builds.
        let mut known = std::mem::take(&mut self.artifacts);
        known.extend(
            lineage
                .iter()
                .map(|(key, node)| (key.clone(), node.clone())),
        );
        let mut pending: Vec<String> = self
            .results
            .iter()
            .flat_map(|entry| entry.inputs.values())
            .filter_map(|input| input.node.clone())
            .collect();
        while let Some(key) = pending.pop() {
            if self.artifacts.contains_key(&key) {
                continue;
            }
            if let Some(node) = known.get(&key) {
                pending.extend(node.inputs.values().filter_map(|input| input.node.clone()));
                self.artifacts.insert(key, node.clone());
            }
        }
    }

    /// What is wrong with the baseline against the matrix: duplicate or
    /// extra entries, a `required` test without one, artifacts that are
    /// missing or unused, and anything naming a path.
    #[cfg(test)]
    pub(crate) fn problems(
        &self,
        matrix: &BTreeSet<String>,
        required: &BTreeSet<String>,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        let mut seen = BTreeMap::<&str, usize>::new();
        for entry in &self.results {
            *seen.entry(&entry.test).or_default() += 1;
            if entry.recorded_in.contains(['/', '\\']) {
                problems.push(format!("{}: recorded_in names a path", entry.test));
            }
        }
        for (test, count) in &seen {
            if *count > 1 {
                problems.push(format!(
                    "{test} has {count} entries; run it to keep the one whose key matches"
                ));
            }
            if !matrix.contains(*test) {
                problems.push(format!("{test} is not a test of the matrix"));
            }
        }
        let missing = required
            .iter()
            .filter(|test| !seen.contains_key(test.as_str()))
            .count();
        if missing > 0 {
            problems.push(format!(
                "{missing} tests have no entry, such as {}",
                required
                    .iter()
                    .find(|test| !seen.contains_key(test.as_str()))
                    .unwrap()
            ));
        }
        let mut used = BTreeSet::new();
        let mut pending: Vec<(&str, &str)> = self
            .results
            .iter()
            .flat_map(|entry| {
                entry
                    .inputs
                    .values()
                    .filter_map(|input| input.node.as_deref())
                    .map(|node| (entry.test.as_str(), node))
            })
            .collect();
        while let Some((from, key)) = pending.pop() {
            if !used.insert(key) {
                continue;
            }
            match self.artifacts.get(key) {
                Some(node) => pending.extend(
                    node.inputs
                        .values()
                        .filter_map(|input| input.node.as_deref())
                        .map(|input| (node.address.as_str(), input)),
                ),
                None => problems.push(format!("{from} names a missing artifact {key}")),
            }
        }
        for (key, node) in &self.artifacts {
            if !used.contains(key.as_str()) {
                problems.push(format!("{} ({key}) is not used by any test", node.address));
            }
            if node.address.parse::<crate::address::Address>().is_err() {
                problems.push(format!("{key} has an invalid address {}", node.address));
            }
        }
        problems
    }
}

/// The baseline entry a result gives: a headless test that passed cleanly
/// in this run, or that was already up to date.
fn entry(result: &CaseResult, run: &str) -> Option<Entry> {
    let key = result.key.clone()?;
    let ran = result.outcome == Outcome::Pass
        && result.phase == Phase::Execute
        && result.attempts.len() <= 1;
    if result.backend != Backend::Headless || !(ran || result.recorded_in.is_some()) {
        return None;
    }
    Some(Entry {
        test: result.test.clone(),
        key,
        inputs: result.inputs.clone(),
        recorded_in: result.recorded_in.clone().unwrap_or_else(|| run.to_owned()),
    })
}

/// A file's lines, numbered from 1, checking the layout every platform
/// must agree on: LF endings, a final newline and sorted lines.
fn lines(path: &Path) -> Result<Vec<(usize, String)>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    if text.contains('\r') {
        return Err(format!("{}: lines must end with LF", path.display()));
    }
    if !text.is_empty() && !text.ends_with('\n') {
        return Err(format!("{}: must end with a newline", path.display()));
    }
    let lines: Vec<(usize, String)> = text
        .lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line.to_owned()))
        .collect();
    if let Some(pair) = lines.windows(2).find(|pair| pair[0].1 > pair[1].1) {
        return Err(format!(
            "{}:{}: lines must be sorted",
            path.display(),
            pair[1].0
        ));
    }
    Ok(lines)
}

fn write_lines(path: &Path, lines: impl Iterator<Item = String>) -> Result<(), String> {
    let mut lines: Vec<String> = lines.collect();
    lines.sort();
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    let temp = path.with_extension("jsonl.tmp");
    fs::write(&temp, text).map_err(|e| format!("{}: {e}", temp.display()))?;
    fs::rename(&temp, path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use l6fw::Model;

    fn node(address: &str, inputs: &[(&str, &str)]) -> Node {
        Node {
            address: address.into(),
            built_by: "l6fw".into(),
            tool: "t".into(),
            recipe: serde_json::Value::Null,
            inputs: inputs
                .iter()
                .map(|(role, key)| {
                    (
                        (*role).to_owned(),
                        Input {
                            digest: format!("d-{key}"),
                            node: Some((*key).to_owned()),
                        },
                    )
                })
                .collect(),
            digest: format!("d-{address}"),
            outputs: BTreeMap::new(),
        }
    }

    fn result(case: &str, key: &str, outcome: Outcome, firmware: &str) -> CaseResult {
        let mut result = CaseResult::new(case, Model::L6max, Backend::Headless, Path::new("/x"));
        result.outcome = outcome;
        result.phase = Phase::Execute;
        result.key = Some(key.into());
        result.inputs = BTreeMap::from([(
            "firmware".into(),
            Input {
                digest: "f".into(),
                node: Some(firmware.into()),
            },
        )]);
        result
    }

    /// The committed baseline: one entry for every keyed test of the
    /// `deep` suite, none for a test outside the matrix, every artifact they
    /// name and nothing else. CI runs this on macOS and Linux.
    #[test]
    fn the_committed_baseline_covers_the_matrix() {
        let root = l6max_host::paths::repository_root();
        let catalog = crate::catalog::load(root).unwrap();
        let baseline = Baseline::load(root).unwrap();
        let problems = baseline.problems(
            &crate::catalog::keyed_tests(&catalog, None).unwrap(),
            &crate::catalog::keyed_tests(&catalog, Some("deep")).unwrap(),
        );
        assert!(
            problems.is_empty(),
            "{DIR}:\n{}",
            problems
                .iter()
                .take(20)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn a_run_replaces_passing_entries_and_keeps_failing_ones() {
        let lineage = BTreeMap::from([
            (
                "fw-new".to_owned(),
                node("firmware.l6max.stock", &[("package", "src")]),
            ),
            (
                "fw-old".to_owned(),
                node("firmware.l6max.stock", &[("package", "src")]),
            ),
            ("src".to_owned(), node("source.firmware/l6max", &[])),
        ]);
        let matrix = BTreeSet::from([
            "test.l6max.a.headless".to_owned(),
            "test.l6max.b.headless".to_owned(),
        ]);
        let mut baseline = Baseline::default();
        baseline.update(
            &[
                result("l6max.a", "a1", Outcome::Pass, "fw-old"),
                result("l6max.b", "b1", Outcome::Pass, "fw-old"),
                result("l6max.gone", "g1", Outcome::Pass, "fw-old"),
            ],
            &matrix,
            &lineage,
            "run1",
        );
        assert_eq!(
            baseline.results.len(),
            2,
            "tests outside the matrix are not kept"
        );
        baseline.update(
            &[
                result("l6max.a", "a2", Outcome::Pass, "fw-new"),
                result("l6max.b", "b2", Outcome::Fail, "fw-new"),
            ],
            &matrix,
            &lineage,
            "run2",
        );
        let keys: BTreeMap<_, _> = baseline
            .results
            .iter()
            .map(|entry| {
                (
                    entry.test.as_str(),
                    (entry.key.as_str(), entry.recorded_in.as_str()),
                )
            })
            .collect();
        assert_eq!(keys["test.l6max.a.headless"], ("a2", "run2"));
        assert_eq!(keys["test.l6max.b.headless"], ("b1", "run1"));
        assert_eq!(
            baseline.artifacts.keys().collect::<Vec<_>>(),
            ["fw-new", "fw-old", "src"],
            "artifacts of kept entries stay"
        );
        assert!(
            baseline.problems(&matrix, &matrix).is_empty(),
            "{:?}",
            baseline.problems(&matrix, &matrix)
        );
        let mut more = matrix.clone();
        more.insert("test.l6max.c.headless".into());
        assert_eq!(baseline.problems(&more, &more).len(), 1);
        assert!(baseline.problems(&more, &matrix).is_empty());
    }

    /// After a tool's identity changes, an artifact downstream keeps its key
    /// but now names the rekeyed one; the old one must leave the baseline.
    #[test]
    fn a_run_replaces_an_artifact_of_the_same_key() {
        let matrix = BTreeSet::from(["test.l6max.a.headless".to_owned()]);
        let mut baseline = Baseline::default();
        let before = BTreeMap::from([
            (
                "unpacked".to_owned(),
                node("unpacked.l6max.x", &[("package", "built-a")]),
            ),
            ("built-a".to_owned(), node("package.l6max.x", &[])),
        ]);
        baseline.update(
            &[result("l6max.a", "a1", Outcome::Pass, "unpacked")],
            &matrix,
            &before,
            "run1",
        );
        let after = BTreeMap::from([
            (
                "unpacked".to_owned(),
                node("unpacked.l6max.x", &[("package", "built-z")]),
            ),
            ("built-z".to_owned(), node("package.l6max.x", &[])),
        ]);
        baseline.update(
            &[result("l6max.a", "a1", Outcome::Pass, "unpacked")],
            &matrix,
            &after,
            "run2",
        );
        assert_eq!(
            baseline.artifacts.keys().collect::<Vec<_>>(),
            ["built-z", "unpacked"]
        );
    }

    #[test]
    fn the_files_are_sorted_lf_lines_that_round_trip() {
        let root = std::env::temp_dir().join(format!("l6test-baseline-{}", std::process::id()));
        let mut baseline = Baseline::default();
        baseline.update(
            &[
                result("l6max.b", "b", Outcome::Pass, "fw"),
                result("l6max.a", "a", Outcome::Pass, "fw"),
            ],
            &BTreeSet::from([
                "test.l6max.a.headless".into(),
                "test.l6max.b.headless".into(),
            ]),
            &BTreeMap::from([("fw".to_owned(), node("firmware.l6max.stock", &[]))]),
            "run",
        );
        baseline.write(&root).unwrap();
        let text = fs::read_to_string(root.join(DIR).join(RESULTS)).unwrap();
        assert!(text.ends_with('\n') && !text.contains('\r'));
        assert!(text.find("test.l6max.a").unwrap() < text.find("test.l6max.b").unwrap());
        let read = Baseline::load(&root).unwrap();
        assert_eq!(read.results.len(), 2);
        assert_eq!(read.artifacts.len(), 1);
        fs::write(root.join(DIR).join(RESULTS), text.replace('\n', "\r\n")).unwrap();
        assert!(Baseline::load(&root).unwrap_err().contains("LF"));
        let lines: Vec<&str> = text.lines().rev().collect();
        fs::write(root.join(DIR).join(RESULTS), lines.join("\n") + "\n").unwrap();
        assert!(Baseline::load(&root).unwrap_err().contains("sorted"));
        fs::remove_dir_all(root).unwrap();
    }
}
