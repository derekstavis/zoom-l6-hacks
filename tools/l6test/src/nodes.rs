//! The run's artifacts: every node a test depends on, built once per
//! distinct input and carrying the digest of its output.
//!
//! A node's key digests the tool that built it, its recipe and its inputs'
//! digests, so requests whose inputs are byte-identical share one build
//! however they were produced, and a record of the key predicts the output
//! without building it ([`Mode::Predict`]). A build whose output differs
//! from a record of its key is a mismatch: nondeterminism or an undeclared
//! input. Each node is recorded with a readable address and its
//! inputs by role; `artifacts.json` lists them. The planner ([`crate::plan`]),
//! the case directory ([`crate::fixture`]), `inputs.json` and test keys all
//! read these outputs; nothing re-hashes a case's copy of them.
use crate::{
    address::{Address, Kind},
    cache::RunCache,
    hashing::{digest, files, hash_patch_directory},
    pins::Pins,
    records::Records,
    tools::Tools,
};
use l6fw::Model;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

/// Whether a builder may answer from records or must produce bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Answer from a node built earlier in the run or from a record of its
    /// key; fail with [`UNRECORDED`] otherwise. Produces no bytes.
    Predict,
    /// Build the node, or find it in the cache.
    Build,
}

/// The error of a prediction that no record answers.
pub(crate) const UNRECORDED: &str = "a node is not recorded";

/// What a node's output is to a node that reads it: the digest its key
/// uses and, when a node produced it, that node's key.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub(crate) struct Input {
    pub(crate) digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) node: Option<String>,
}

impl Input {
    /// A value that no node produced, such as a definition digest.
    pub(crate) fn value(digest: impl Into<String>) -> Self {
        Self {
            digest: digest.into(),
            node: None,
        }
    }
}

/// A file, the SHA-256 of its bytes and the node it came from. A predicted
/// file has no bytes yet: its path is empty.
#[derive(Clone, Debug)]
pub(crate) struct Blob {
    pub(crate) path: PathBuf,
    pub(crate) sha256: String,
    pub(crate) node: String,
}

impl Blob {
    pub(crate) fn input(&self) -> Input {
        Input {
            digest: self.sha256.clone(),
            node: Some(self.node.clone()),
        }
    }
}

/// A directory: the SHA-256 of each file by relative path, their digest,
/// the node it came from and that node's secondary outputs. A predicted
/// tree has no path and no files.
#[derive(Clone, Debug)]
pub(crate) struct Tree {
    pub(crate) path: PathBuf,
    pub(crate) files: Arc<BTreeMap<String, String>>,
    pub(crate) digest: String,
    pub(crate) node: String,
    pub(crate) outputs: BTreeMap<String, String>,
}

impl Tree {
    pub(crate) fn input(&self) -> Input {
        Input {
            digest: self.digest.clone(),
            node: Some(self.node.clone()),
        }
    }
}

/// A patch report: its JSON (null when predicted), the SHA-256 of that
/// JSON as a case writes it, and the node that wrote it.
#[derive(Clone, Debug)]
pub(crate) struct Report {
    pub(crate) value: Value,
    pub(crate) sha256: String,
    pub(crate) node: String,
}

impl Report {
    pub(crate) fn input(&self) -> Input {
        Input {
            digest: self.sha256.clone(),
            node: Some(self.node.clone()),
        }
    }
}

/// A patched package and the report of patching it.
#[derive(Clone, Debug)]
pub(crate) struct Patched {
    pub(crate) package: Blob,
    pub(crate) report: Report,
}

/// A build directory (empty when predicted), the node that wrote it, its
/// output digest and secondary outputs.
#[derive(Clone, Debug)]
pub(crate) struct Built {
    pub(crate) dir: PathBuf,
    pub(crate) node: String,
    pub(crate) digest: String,
    pub(crate) outputs: BTreeMap<String, String>,
}

/// Values computed once per key. A failure is remembered like a success, so
/// every dependent reports the same error.
struct Memo<V>(Mutex<HashMap<String, Arc<Slot<V>>>>);

type Slot<V> = OnceLock<Result<V, String>>;

impl<V> Default for Memo<V> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<V: Clone> Memo<V> {
    fn get(&self, key: &str, build: impl FnOnce() -> Result<V, String>) -> Result<V, String> {
        let entry = self
            .0
            .lock()
            .unwrap()
            .entry(key.to_owned())
            .or_default()
            .clone();
        entry.get_or_init(build).clone()
    }

    /// The value, if it was computed.
    fn peek(&self, key: &str) -> Option<Result<V, String>> {
        let entry = self.0.lock().unwrap().get(key).cloned()?;
        entry.get().cloned()
    }
}

/// One node of the run's dependency graph, as `artifacts.json` records it;
/// see `docs/development/testing.md#artifacts`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Node {
    /// A readable name. Nodes built from different inputs may share one.
    pub(crate) address: String,
    /// The tool that built it, or `source` for a file only read.
    pub(crate) built_by: String,
    /// The tool's identity; see [`crate::tools`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) tool: String,
    /// What the tool was asked to build, beyond its inputs.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub(crate) recipe: Value,
    /// Its inputs, by role.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) inputs: BTreeMap<String, Input>,
    /// The digest of its output, which nodes that read it key on.
    pub(crate) digest: String,
    /// Digests of secondary outputs, such as a patch report.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) outputs: BTreeMap<String, String>,
}

/// Add a node to a map by key. Byte-identical inputs from different
/// producers give one key, so several nodes may describe it; every run and
/// every machine keeps the same one, the least by address and inputs, so the
/// baseline does not change with the order in which a run reached them.
pub(crate) fn keep(nodes: &mut BTreeMap<String, Node>, key: String, node: Node) {
    use std::collections::btree_map::Entry;
    let rank = |node: &Node| {
        (
            node.address.clone(),
            serde_json::to_string(&node.inputs).ok(),
        )
    };
    match nodes.entry(key) {
        Entry::Vacant(entry) => {
            entry.insert(node);
        }
        Entry::Occupied(mut entry) => {
            if rank(&node) < rank(entry.get()) {
                entry.insert(node);
            }
        }
    }
}

/// A node's key: the digest of the tool that built it, its recipe and its
/// inputs' digests. Byte-identical inputs give one key however they were
/// produced.
pub(crate) fn key(
    built_by: &str,
    tool: &str,
    recipe: &Value,
    inputs: &BTreeMap<String, Input>,
) -> String {
    let digests: BTreeMap<&str, &str> = inputs
        .iter()
        .map(|(role, input)| (role.as_str(), input.digest.as_str()))
        .collect();
    digest(&json!({"built_by": built_by, "tool": tool, "recipe": recipe, "inputs": digests}))
}

/// A node produced or predicted: its directory (empty when predicted), key
/// and outputs.
#[derive(Clone, Debug)]
struct Produced {
    dir: PathBuf,
    key: String,
    digest: String,
    outputs: BTreeMap<String, String>,
}

/// What a node is before it is produced.
struct Request {
    at: Address,
    built_by: &'static str,
    recipe: Value,
    inputs: BTreeMap<String, Input>,
    /// The cache directory kind, for a node with bytes.
    kind: Option<&'static str>,
    /// The tool's identity, when it depends on the recipe; otherwise the
    /// identity of `built_by`.
    tool: Option<String>,
}

fn request(
    at: Address,
    built_by: &'static str,
    kind: Option<&'static str>,
    recipe: Value,
    inputs: BTreeMap<String, Input>,
) -> Request {
    Request {
        at,
        built_by,
        recipe,
        inputs,
        kind,
        tool: None,
    }
}

/// The node builders of one run.
pub(crate) struct Nodes<'a> {
    cache: &'a RunCache,
    pins: &'a Pins,
    tools: &'a Tools,
    records: Option<&'a Records>,
    /// The repository root: sources are named by their path from it.
    root: PathBuf,
    /// The run directory: files under it belong to cases and are not pinned.
    output: &'a Path,
    /// Hashes of files and trees the store owns, by path. Store outputs do
    /// not change once built.
    stored: Memo<String>,
    trees: Memo<Arc<BTreeMap<String, String>>>,
    reports: Memo<Value>,
    models: Memo<Model>,
    produced: Memo<Produced>,
    /// Every node the run built or predicted, by key.
    lineage: Mutex<BTreeMap<String, Node>>,
    /// Nodes whose output differs from a record of the same key.
    mismatches: Mutex<BTreeMap<String, String>>,
    /// `--force`: addresses built even when a record predicts them.
    force: String,
}

impl<'a> Nodes<'a> {
    pub(crate) fn new(
        cache: &'a RunCache,
        pins: &'a Pins,
        tools: &'a Tools,
        records: Option<&'a Records>,
        output: &'a Path,
    ) -> Self {
        Self {
            cache,
            pins,
            tools,
            records,
            root: l6max_host::paths::repository_root().to_path_buf(),
            output,
            stored: Memo::default(),
            trees: Memo::default(),
            reports: Memo::default(),
            models: Memo::default(),
            produced: Memo::default(),
            lineage: Mutex::default(),
            mismatches: Mutex::default(),
            force: String::new(),
        }
    }

    /// Build nodes whose address matches `force` (comma-separated globs)
    /// instead of predicting them.
    pub(crate) fn with_force(mut self, force: &str) -> Self {
        self.force = force.to_owned();
        self
    }

    pub(crate) fn cache(&self) -> &RunCache {
        self.cache
    }

    pub(crate) fn tools(&self) -> &Tools {
        self.tools
    }

    /// Every node the run built or predicted, by key.
    pub(crate) fn lineage(&self) -> BTreeMap<String, Node> {
        self.lineage.lock().unwrap().clone()
    }

    /// Nodes built with an output that differs from a record of the same
    /// key: a build that is not deterministic or does not declare an input.
    pub(crate) fn mismatches(&self) -> Vec<String> {
        self.mismatches.lock().unwrap().values().cloned().collect()
    }

    fn insert(&self, key: &str, node: Node) {
        keep(&mut self.lineage.lock().unwrap(), key.to_owned(), node);
    }

    /// Produce a node: in [`Mode::Predict`] from this run or a record, in
    /// [`Mode::Build`] by building it into its cache directory (`kind`) or,
    /// for a node without bytes, by computing its digest. `make` returns the
    /// output digest and secondary outputs, given the directory.
    fn produce(
        &self,
        mode: Mode,
        request: Request,
        make: impl FnOnce(&Path) -> Result<(String, BTreeMap<String, String>), String>,
        build: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<Produced, String> {
        let tool = match &request.tool {
            Some(tool) => tool.clone(),
            None => self.tools.id(request.built_by)?.to_owned(),
        };
        let key = key(request.built_by, &tool, &request.recipe, &request.inputs);
        let node = |digest: &str, outputs: &BTreeMap<String, String>| Node {
            address: request.at.to_string(),
            built_by: request.built_by.into(),
            tool: tool.clone(),
            recipe: request.recipe.clone(),
            inputs: request.inputs.clone(),
            digest: digest.into(),
            outputs: outputs.clone(),
        };
        if mode == Mode::Predict {
            if let Some(produced) = self.produced.peek(&key) {
                return produced;
            }
            if !self.force.is_empty()
                && crate::select::case_matches(&self.force, &request.at.to_string())
            {
                return Err(UNRECORDED.into());
            }
            let recorded = self
                .records
                .and_then(|records| records.node(&key))
                .ok_or(UNRECORDED)?;
            self.insert(&key, node(&recorded.digest, &recorded.outputs));
            return Ok(Produced {
                dir: PathBuf::new(),
                key,
                digest: recorded.digest.clone(),
                outputs: recorded.outputs.clone(),
            });
        }
        self.produced.get(&key, || {
            let dir = match request.kind {
                Some(kind) => self.cache.directory(kind, &key, build)?,
                None => PathBuf::new(),
            };
            let (digest, outputs) = make(&dir)?;
            if let Some(recorded) = self.records.and_then(|records| records.node(&key))
                && (recorded.digest != digest || recorded.outputs != outputs)
            {
                self.mismatches.lock().unwrap().insert(
                    key.clone(),
                    format!(
                        "{}: built {digest} {outputs:?}, recorded {} {:?}",
                        request.at, recorded.digest, recorded.outputs
                    ),
                );
            }
            self.insert(&key, node(&digest, &outputs));
            Ok(Produced {
                dir,
                key: key.clone(),
                digest,
                outputs,
            })
        })
    }

    /// A file in the repository, named by its path from the root. It is
    /// hashed once per run and pinned; see [`Pins`].
    pub(crate) fn source(&self, path: &Path) -> Result<Blob, String> {
        let relative = path
            .strip_prefix(&self.root)
            .unwrap_or(path)
            .to_str()
            .filter(|relative| !Path::new(relative).is_absolute())
            .ok_or_else(|| format!("{} is not a repository file", path.display()))?
            .to_owned();
        self.source_at(path, Address::source(&relative))
    }

    /// The firmware package `config.toml` configures for `model`. Named by
    /// its model, never its local path.
    pub(crate) fn configured_package(&self, path: &Path, model: Model) -> Result<Blob, String> {
        self.source_at(path, Address::source(&format!("firmware/{}", model.name())))
    }

    fn source_at(&self, path: &Path, address: Address) -> Result<Blob, String> {
        let sha256 = self.pins.sha256(path)?;
        // A source has no inputs: its content is its recipe.
        let produced = self.produce(
            Mode::Build,
            request(
                address,
                "source",
                None,
                json!({"sha256": sha256}),
                BTreeMap::new(),
            ),
            |_| Ok((sha256.clone(), BTreeMap::new())),
            |_| Ok(()),
        )?;
        Ok(Blob {
            path: path.to_owned(),
            sha256,
            node: produced.key,
        })
    }

    fn stored_hash(&self, path: &Path) -> Result<String, String> {
        self.stored
            .get(&path.to_string_lossy(), || crate::hashing::hash(path))
    }

    /// A directory the store owns.
    fn stored_tree(&self, path: &Path) -> Result<Arc<BTreeMap<String, String>>, String> {
        self.trees
            .get(&path.to_string_lossy(), || files(path).map(Arc::new))
    }

    /// The digest of an SD bundle's `PATCHES` directory the store owns.
    pub(crate) fn bundle_digest(&self, patches: &Path) -> Result<String, String> {
        self.stored
            .get(&format!("bundle:{}", patches.display()), || {
                hash_patch_directory(patches)
            })
    }

    /// A JSON report the store owns.
    pub(crate) fn report(&self, path: &Path) -> Result<Value, String> {
        self.reports.get(&path.to_string_lossy(), || {
            serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())
        })
    }

    /// The SHA-256 of a report as a case writes it beside the firmware.
    fn report_sha256(&self, path: &Path) -> Result<String, String> {
        let bytes = serde_json::to_vec_pretty(&self.report(path)?).unwrap();
        Ok(format!(
            "{:x}",
            <sha2::Sha256 as sha2::Digest>::digest(&bytes)
        ))
    }

    /// The model a package is for.
    pub(crate) fn package_model(&self, package: &Blob) -> Result<Model, String> {
        self.models.get(&package.sha256, || {
            let bytes = fs::read(&package.path).map_err(|e| e.to_string())?;
            l6fw::model_from_package(&bytes).map_err(|e| e.to_string())
        })
    }

    /// A package unpacked, unrecorded: a step inside an `l6patch` build.
    fn unpacked(&self, package: &Blob) -> Result<PathBuf, String> {
        let key = format!("{}\0{}", self.tools.id("l6fw")?, package.sha256);
        self.cache
            .directory("unpacked", &key, |out| l6fw::unpack(&package.path, out))
    }

    /// A package, unpacked, as firmware `at`. Its secondary output is the
    /// SHA-256 of its MAIN image. Cases only read the directory; one that
    /// needs a `patch.json` beside the files copies it first.
    pub(crate) fn unpack(&self, mode: Mode, package: &Blob, at: Address) -> Result<Tree, String> {
        let produced = self.produce(
            mode,
            request(
                at,
                "l6fw",
                Some("firmware"),
                Value::Null,
                BTreeMap::from([("package".into(), package.input())]),
            ),
            |dir| {
                let files = self.stored_tree(dir)?;
                let outputs = files
                    .get("main_firmware.bin")
                    .map(|main| ("main_firmware.bin".to_owned(), main.clone()))
                    .into_iter()
                    .collect();
                Ok((digest(&json!(*files)), outputs))
            },
            |out| l6fw::unpack(&package.path, out),
        )?;
        self.tree(produced)
    }

    fn tree(&self, produced: Produced) -> Result<Tree, String> {
        let files = if produced.dir.as_os_str().is_empty() {
            Arc::default()
        } else {
            self.stored_tree(&produced.dir)?
        };
        Ok(Tree {
            path: produced.dir,
            files,
            digest: produced.digest,
            node: produced.key,
            outputs: produced.outputs,
        })
    }

    /// The booted firmware of a patched boot: the unpacked files and the
    /// patch report a case writes beside them, as one digest.
    pub(crate) fn booted(
        &self,
        mode: Mode,
        unpacked: &Tree,
        report: &Report,
        at: Address,
    ) -> Result<(Input, Arc<BTreeMap<String, String>>), String> {
        let mut files = (*unpacked.files).clone();
        if mode == Mode::Build {
            files.insert("patch.json".into(), report.sha256.clone());
        }
        let produced = self.produce(
            mode,
            request(
                at,
                "compose",
                None,
                Value::Null,
                BTreeMap::from([
                    ("unpacked".into(), unpacked.input()),
                    ("report".into(), report.input()),
                ]),
            ),
            |_| Ok((digest(&json!(files)), BTreeMap::new())),
            |_| Ok(()),
        )?;
        Ok((
            Input {
                digest: produced.digest,
                node: Some(produced.key),
            },
            Arc::new(files),
        ))
    }

    /// A package patched with the browser patcher, with or without the SD
    /// Patch loader.
    pub(crate) fn wasm_patch(
        &self,
        mode: Mode,
        package: &Blob,
        names: &[String],
        loader: bool,
        at: Address,
    ) -> Result<Patched, String> {
        let produced = self.produce(
            mode,
            request(
                at,
                "patch-wasm",
                Some("wasm-patch"),
                json!({"patches": names, "loader": loader}),
                BTreeMap::from([("package".into(), package.input())]),
            ),
            |dir| {
                Ok((
                    self.stored_hash(&dir.join("patched.bin"))?,
                    BTreeMap::from([(
                        "report".to_owned(),
                        self.report_sha256(&dir.join("report.json"))?,
                    )]),
                ))
            },
            |out| {
                fs::create_dir_all(out).map_err(|e| e.to_string())?;
                let bytes = fs::read(&package.path).map_err(|e| e.to_string())?;
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let (patched, report) =
                    patch_wasm::apply_patches_with_loader(&bytes, &names, loader)?;
                fs::write(out.join("patched.bin"), patched).map_err(|e| e.to_string())?;
                fs::write(
                    out.join("report.json"),
                    serde_json::to_vec_pretty(&report).unwrap(),
                )
                .map_err(|e| e.to_string())
            },
        )?;
        let predicted = produced.dir.as_os_str().is_empty();
        Ok(Patched {
            package: Blob {
                path: if predicted {
                    PathBuf::new()
                } else {
                    produced.dir.join("patched.bin")
                },
                sha256: produced.digest.clone(),
                node: produced.key.clone(),
            },
            report: Report {
                value: if predicted {
                    Value::Null
                } else {
                    self.report(&produced.dir.join("report.json"))?
                },
                sha256: produced.outputs.get("report").cloned().unwrap_or_default(),
                node: produced.key,
            },
        })
    }

    /// One `l6patch` build of `package`. Its output is the package it writes
    /// or, for modules, the SD bundle; its secondary output is the digest of
    /// its patch report.
    #[expect(clippy::too_many_arguments, reason = "one argument per build input")]
    pub(crate) fn l6patch(
        &self,
        mode: Mode,
        package: &Blob,
        model: Model,
        build_mode: l6patch::BuildMode,
        patches: &[String],
        effect_replacements: &[(String, String)],
        at: Address,
    ) -> Result<Built, String> {
        let produced = self.produce(
            mode,
            Request {
                tool: Some(
                    self.tools
                        .l6patch(model, build_mode, patches, effect_replacements)?,
                ),
                ..request(
                    at,
                    "l6patch",
                    Some("l6patch"),
                    json!({
                        "mode": format!("{build_mode:?}"),
                        "patches": patches,
                        "effect_replacements": effect_replacements,
                    }),
                    BTreeMap::from([("package".into(), package.input())]),
                )
            },
            |dir| {
                let output = match build_mode {
                    l6patch::BuildMode::Module => self.bundle_digest(&dir.join("PATCHES"))?,
                    l6patch::BuildMode::Firmware | l6patch::BuildMode::PatchLoader => {
                        self.stored_hash(&dir.join(model.package_file_name()))?
                    }
                };
                let report = dir.join(smoke_core::fixture_layout::PATCH_REPORT);
                let outputs = if report.is_file() {
                    BTreeMap::from([("report".to_owned(), self.report_sha256(&report)?)])
                } else {
                    BTreeMap::new()
                };
                Ok((output, outputs))
            },
            |out| {
                let source = self.unpacked(package)?;
                l6patch::build(l6patch::BuildRequest {
                    source,
                    output: out.to_path_buf(),
                    patches: patches.to_vec(),
                    effect_replacements: effect_replacements.to_vec(),
                    version: None,
                    mode: build_mode,
                })
                .map_err(|error| format!("l6patch failed: {error}"))
            },
        )?;
        Ok(Built {
            dir: produced.dir,
            node: produced.key,
            digest: produced.digest,
            outputs: produced.outputs,
        })
    }

    /// The package an `l6patch` firmware or loader build wrote.
    pub(crate) fn built_package(&self, built: &Built, model: Model) -> Blob {
        Blob {
            path: if built.dir.as_os_str().is_empty() {
                PathBuf::new()
            } else {
                built.dir.join(model.package_file_name())
            },
            sha256: built.digest.clone(),
            node: built.node.clone(),
        }
    }

    /// The patch report an `l6patch` build wrote.
    pub(crate) fn built_report(&self, built: &Built) -> Result<Report, String> {
        Ok(Report {
            value: if built.dir.as_os_str().is_empty() {
                Value::Null
            } else {
                self.report(&built.dir.join(smoke_core::fixture_layout::PATCH_REPORT))?
            },
            sha256: built
                .outputs
                .get("report")
                .cloned()
                .ok_or("the l6patch build wrote no patch report")?,
            node: built.node.clone(),
        })
    }

    /// The hosted SD modules the website offers for a selection, verified
    /// against its manifest and staged in load order. With effect
    /// replacements, the symbol report is rebuilt from `package` and the
    /// shipped bundle must equal that build byte for byte.
    pub(crate) fn hosted_modules(
        &self,
        mode: Mode,
        package: &Blob,
        model: Model,
        patches: &[String],
        effect_replacements: &BTreeMap<String, String>,
        at: Address,
    ) -> Result<Built, String> {
        let root = self.root.join("web/public/loadable-patches");
        let manifest = self.source(&root.join("manifest.json"))?;
        let assignments = effect_replacements
            .iter()
            .map(|(slot, effect)| (slot.clone(), effect.clone()))
            .collect::<Vec<_>>();
        let symbols = (!assignments.is_empty())
            .then(|| {
                let set = crate::address::patch_set(
                    [],
                    assignments.iter().map(|(slot, effect)| {
                        (
                            crate::address::Placement::Sd,
                            slot.as_str(),
                            effect.as_str(),
                        )
                    }),
                );
                self.l6patch(
                    mode,
                    package,
                    model,
                    l6patch::BuildMode::Module,
                    &[],
                    &assignments,
                    Address::artifact(Kind::Modules, model, set),
                )
            })
            .transpose()?;
        let mut inputs = BTreeMap::from([("manifest".into(), manifest.input())]);
        if let Some(symbols) = &symbols {
            inputs.insert(
                "symbols".into(),
                Input {
                    digest: symbols.digest.clone(),
                    node: Some(symbols.node.clone()),
                },
            );
        }
        let produced = self.produce(
            mode,
            request(
                at,
                "website",
                Some("hosted"),
                json!({"model": model.label(), "patches": patches, "effect_replacements": effect_replacements}),
                inputs,
            ),
            |dir| Ok((self.bundle_digest(&dir.join("PATCHES"))?, BTreeMap::new())),
            |out| {
                crate::website::stage(
                    &root,
                    &manifest.path,
                    model,
                    patches,
                    effect_replacements,
                    symbols.as_ref().map(|built| built.dir.as_path()),
                    out,
                )
            },
        )?;
        Ok(Built {
            dir: produced.dir,
            node: produced.key,
            digest: produced.digest,
            outputs: produced.outputs,
        })
    }

    /// A NOR state built from its spec, seeding missing NOR from `seed`.
    pub(crate) fn state(
        &self,
        spec: &StateSpec,
        seed: &Tree,
        at: Address,
    ) -> Result<State, String> {
        let produced = self.produce(
            Mode::Build,
            request(
                at,
                "l6nor",
                Some("state"),
                Value::Null,
                BTreeMap::from([
                    (
                        "spec".into(),
                        Input {
                            digest: spec.resolved.clone(),
                            node: Some(spec.node.clone()),
                        },
                    ),
                    ("seed".into(), seed.input()),
                ]),
            ),
            |dir| {
                Ok((
                    digest(&json!(*self.stored_tree(&dir.join("state"))?)),
                    BTreeMap::new(),
                ))
            },
            |out| {
                fs::create_dir_all(out.join("state")).map_err(|e| e.to_string())?;
                let report = l6nor::state::apply(&spec.spec, Some(&seed.path), &out.join("state"))?;
                fs::write(
                    out.join("applied.json"),
                    serde_json::to_vec_pretty(&json!(report)).unwrap(),
                )
                .map_err(|e| e.to_string())
            },
        )?;
        let applied = self.report(&produced.dir.join("applied.json"))?;
        let dir = produced.dir.join("state");
        Ok(State {
            tree: Tree {
                files: self.stored_tree(&dir)?,
                path: dir,
                digest: produced.digest,
                node: produced.key,
                outputs: produced.outputs,
            },
            applied,
        })
    }

    /// `state` with its MAIN NOR seeded from `firmware`, keeping the settings
    /// it stores there.
    pub(crate) fn reseed(
        &self,
        state: &Tree,
        firmware: &Tree,
        at: Address,
    ) -> Result<Tree, String> {
        let produced = self.produce(
            Mode::Build,
            request(
                at,
                "l6nor",
                Some("reseeded"),
                json!("reseed"),
                BTreeMap::from([
                    ("state".into(), state.input()),
                    ("firmware".into(), firmware.input()),
                ]),
            ),
            |dir| {
                Ok((
                    digest(&json!(*self.stored_tree(&dir.join("state"))?)),
                    BTreeMap::new(),
                ))
            },
            |out| {
                let target = out.join("state");
                crate::cache::copy_tree(&state.path, &target)?;
                let mut device = l6nor::Device::load(&target, None)?;
                let (catalog, _) = device.catalog()?;
                let settings = device.settings(&catalog)?;
                device.main = l6nor::MainNor::seed(&firmware.path)?;
                if catalog.bank.device == l6nor::catalog::Device::MainNor
                    && let Some(settings) = settings
                {
                    device.store_settings(&settings)?;
                }
                device.save(&target)
            },
        )?;
        let dir = produced.dir.join("state");
        Ok(Tree {
            files: self.stored_tree(&dir)?,
            path: dir,
            digest: produced.digest,
            node: produced.key,
            outputs: produced.outputs,
        })
    }

    /// A card image built from its resolved spec, keyed by the bytes of the
    /// files it copies. Only on a volume that clones files: elsewhere each
    /// case builds its own sparse image.
    pub(crate) fn card(
        &self,
        card: &sd_image::spec::CardSpec,
        base: &Path,
        at: Address,
    ) -> Result<Blob, String> {
        let mut inputs = BTreeMap::new();
        let mut key_card = card.clone();
        for file in &mut key_card.file {
            if let sd_image::spec::Content::Copy(path) = &mut file.content {
                let content_hash = self.copied(&base.join(&*path))?;
                inputs.insert(file.path.clone(), Input::value(content_hash.clone()));
                // The source path may point into this run's directory;
                // the card depends on the file's bytes, not that path.
                *path = PathBuf::from(format!("sha256:{content_hash}"));
            }
        }
        let resolved = serde_json::to_value(&key_card).map_err(|e| e.to_string())?;
        let produced = self.produce(
            Mode::Build,
            request(
                at,
                "sd-image",
                Some("card"),
                json!(digest(&resolved)),
                inputs,
            ),
            |dir| {
                let path = dir.join("card.img");
                Ok((
                    self.stored.get(&path.to_string_lossy(), || {
                        crate::hashing::hash_sparse(&path)
                    })?,
                    BTreeMap::new(),
                ))
            },
            |out| {
                fs::create_dir_all(out).map_err(|e| e.to_string())?;
                card.build(&out.join("card.img"), base)
                    .map_err(|e| e.to_string())
            },
        )?;
        Ok(Blob {
            path: produced.dir.join("card.img"),
            sha256: produced.digest,
            node: produced.key,
        })
    }

    /// The hash of a file a card copies: a repository file is pinned; one a
    /// case wrote is hashed where it is.
    fn copied(&self, path: &Path) -> Result<String, String> {
        if path.starts_with(self.output) {
            crate::hashing::hash(path)
        } else {
            self.pins.sha256(path)
        }
    }

    /// The package a managed update stages on its card; see
    /// [`crate::update::stage`].
    pub(crate) fn staged_update(
        &self,
        mode: Mode,
        fixture: smoke_core::UpdateFixture,
        source: &Blob,
        boot: &crate::update::Boot,
        patched: Option<&Patched>,
        at: Address,
    ) -> Result<Blob, String> {
        let mut inputs = BTreeMap::from([
            ("source".into(), source.input()),
            ("boot_package".into(), Input::value(boot.package.clone())),
            ("boot_main".into(), Input::value(boot.main.clone())),
        ]);
        if let Some(patched) = patched {
            inputs.insert("patched".into(), patched.package.input());
        }
        let produced = self.produce(
            mode,
            request(
                at,
                "update",
                Some("update"),
                json!(format!("{fixture:?}")),
                inputs,
            ),
            |dir| {
                Ok((
                    self.stored_hash(&dir.join("staged-update.bin"))?,
                    BTreeMap::new(),
                ))
            },
            |out| {
                let bytes = crate::update::stage(fixture, source, boot, patched)?;
                fs::create_dir_all(out).map_err(|e| e.to_string())?;
                fs::write(out.join("staged-update.bin"), bytes).map_err(|e| e.to_string())
            },
        )?;
        Ok(Blob {
            path: if produced.dir.as_os_str().is_empty() {
                PathBuf::new()
            } else {
                produced.dir.join("staged-update.bin")
            },
            sha256: produced.digest,
            node: produced.key,
        })
    }
}

/// A state spec: its file's hash, the spec with what it extends, and the
/// resolved form's digest.
pub(crate) struct StateSpec {
    pub(crate) sha256: String,
    /// The spec file's source node.
    pub(crate) node: String,
    pub(crate) spec: l6nor::StateSpec,
    pub(crate) resolved: String,
}

impl StateSpec {
    pub(crate) fn load(nodes: &Nodes, path: &Path) -> Result<Self, String> {
        let spec = l6nor::StateSpec::load(path)?;
        let source = nodes.source(path)?;
        Ok(Self {
            sha256: source.sha256,
            node: source.node,
            resolved: digest(&serde_json::to_value(&spec).map_err(|e| e.to_string())?),
            spec,
        })
    }
}

/// A built state and the report of applying its spec.
#[derive(Clone)]
pub(crate) struct State {
    pub(crate) tree: Tree,
    pub(crate) applied: Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(producer: &str) -> Node {
        Node {
            address: format!("firmware.l6.{producer}"),
            built_by: "l6fw".into(),
            tool: "l6fw".into(),
            recipe: Value::Null,
            inputs: BTreeMap::from([(
                "package".into(),
                Input {
                    digest: "same bytes".into(),
                    node: Some(producer.into()),
                },
            )]),
            digest: "unpacked".into(),
            outputs: BTreeMap::new(),
        }
    }

    /// Byte-identical packages from two producers unpack under one key; the
    /// node kept for it must not depend on which a run reached first.
    #[test]
    fn a_shared_key_keeps_one_node_in_any_order() {
        let mut forward = BTreeMap::new();
        keep(&mut forward, "k".into(), unpack("loader"));
        keep(&mut forward, "k".into(), unpack("loader.hosted"));
        let mut backward = BTreeMap::new();
        keep(&mut backward, "k".into(), unpack("loader.hosted"));
        keep(&mut backward, "k".into(), unpack("loader"));
        assert_eq!(forward["k"].address, "firmware.l6.loader");
        assert_eq!(backward["k"].address, forward["k"].address);
    }
}
