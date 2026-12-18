//! The run's fixture graph: every artifact a case boots from, built once per
//! distinct input and carrying the hashes of its outputs.
//!
//! A node's store key names its inputs by their output hashes, so two
//! requests whose inputs are byte-identical share one build however they were
//! produced. The planner ([`crate::plan`]), the case directory
//! ([`crate::fixture`]), `inputs.json` and the reuse key all read these
//! outputs; nothing re-hashes a case's copy of them.
use crate::{
    cache::RunCache,
    hashing::{digest, files, hash_patch_directory},
    pins::Pins,
};
use l6fw::Model;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

/// A file and the SHA-256 of its bytes.
#[derive(Clone, Debug)]
pub(crate) struct Blob {
    pub(crate) path: PathBuf,
    pub(crate) sha256: String,
}

/// A directory and the SHA-256 of each file, by relative path.
#[derive(Clone, Debug)]
pub(crate) struct Tree {
    pub(crate) path: PathBuf,
    pub(crate) files: Arc<BTreeMap<String, String>>,
}

/// A patched package and the report of patching it.
#[derive(Clone, Debug)]
pub(crate) struct Patched {
    pub(crate) package: Blob,
    pub(crate) report: Value,
}

/// An `l6patch` build directory.
#[derive(Clone, Debug)]
pub(crate) struct Built {
    pub(crate) dir: PathBuf,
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
}

/// The nodes a run built, what each was built from and which rows boot
/// from them; see [`Nodes::graph`].
#[derive(Default)]
struct Graph {
    /// Kind and label, by node id.
    nodes: BTreeMap<String, (&'static str, String)>,
    /// Node ids, by store directory.
    dirs: BTreeMap<PathBuf, String>,
    /// (input, node) pairs.
    edges: BTreeSet<(String, String)>,
    /// Node ids each row boots from, by row.
    rows: BTreeMap<String, BTreeSet<String>>,
}

impl Graph {
    /// The node that owns `path`: the store directory above it, or else a
    /// source file.
    fn owner(&mut self, path: &Path) -> String {
        if let Some(id) = path.ancestors().find_map(|dir| self.dirs.get(dir)) {
            return id.clone();
        }
        let id = format!("source:{}", path.display());
        let label = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        self.nodes.entry(id.clone()).or_insert(("source", label));
        id
    }
}

/// The node builders of one run.
pub(crate) struct Nodes<'a> {
    cache: &'a RunCache,
    pins: &'a Pins,
    /// The run directory: files under it belong to cases and are not pinned.
    output: &'a Path,
    /// Hashes of files and trees the store owns, by path. Store outputs do
    /// not change once built.
    stored: Memo<String>,
    trees: Memo<Arc<BTreeMap<String, String>>>,
    reports: Memo<Value>,
    models: Memo<Model>,
    graph: Mutex<Graph>,
}

impl<'a> Nodes<'a> {
    pub(crate) fn new(cache: &'a RunCache, pins: &'a Pins, output: &'a Path) -> Self {
        Self {
            cache,
            pins,
            output,
            stored: Memo::default(),
            trees: Memo::default(),
            reports: Memo::default(),
            models: Memo::default(),
            graph: Mutex::default(),
        }
    }

    pub(crate) fn cache(&self) -> &RunCache {
        self.cache
    }

    /// Record the node stored at `dir` and the files it was built from.
    fn record(&self, kind: &'static str, dir: &Path, label: String, inputs: &[&Path]) {
        let mut graph = self.graph.lock().unwrap();
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned());
        let id = format!("{kind}:{}", name.unwrap_or_default());
        graph.dirs.insert(dir.to_owned(), id.clone());
        graph.nodes.insert(id.clone(), (kind, label));
        for input in inputs {
            let from = graph.owner(input);
            graph.edges.insert((from, id.clone()));
        }
    }

    /// Record that `row` boots from the nodes owning `paths`.
    pub(crate) fn record_row(&self, row: String, paths: &[&Path]) {
        let mut graph = self.graph.lock().unwrap();
        let used = paths.iter().map(|path| graph.owner(path)).collect();
        graph.rows.insert(row, used);
    }

    /// The recorded graph: `nodes` with their kind, label and inputs, and
    /// `rows` with the nodes each boots from.
    pub(crate) fn graph(&self) -> Value {
        let graph = self.graph.lock().unwrap();
        let mut inputs: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (from, to) in &graph.edges {
            inputs.entry(to).or_default().push(from);
        }
        let nodes = graph
            .nodes
            .iter()
            .map(|(id, (kind, label))| {
                let from = inputs.get(id.as_str()).cloned().unwrap_or_default();
                (
                    id.clone(),
                    json!({"kind": kind, "label": label, "inputs": from}),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        json!({"nodes": nodes, "rows": graph.rows})
    }

    /// A source file: a configured package or a file in the repository. It
    /// is hashed once per run and pinned; see [`Pins`].
    pub(crate) fn source(&self, path: &Path) -> Result<Blob, String> {
        Ok(Blob {
            path: path.to_owned(),
            sha256: self.pins.sha256(path)?,
        })
    }

    /// A file the store owns.
    fn stored_file(&self, path: PathBuf) -> Result<Blob, String> {
        let sha256 = self
            .stored
            .get(&path.to_string_lossy(), || crate::hashing::hash(&path))?;
        Ok(Blob { path, sha256 })
    }

    /// A directory the store owns.
    fn stored_tree(&self, path: PathBuf) -> Result<Tree, String> {
        let files = self
            .trees
            .get(&path.to_string_lossy(), || files(&path).map(Arc::new))?;
        Ok(Tree { path, files })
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

    /// The model a package is for.
    pub(crate) fn package_model(&self, package: &Blob) -> Result<Model, String> {
        self.models.get(&package.sha256, || {
            let bytes = fs::read(&package.path).map_err(|e| e.to_string())?;
            l6fw::model_from_package(&bytes).map_err(|e| e.to_string())
        })
    }

    /// A package, unpacked. Cases only read the directory; one that needs a
    /// `patch.json` beside the files copies it first.
    pub(crate) fn unpack(&self, package: &Blob) -> Result<Tree, String> {
        let dir = self.cache.directory("unpacked", &package.sha256, |out| {
            l6fw::unpack(&package.path, out)
        })?;
        self.record("unpacked", &dir, short(&package.sha256), &[&package.path]);
        self.stored_tree(dir)
    }

    /// A package patched with the browser patcher, with or without the SD
    /// Patch loader.
    pub(crate) fn wasm_patch(
        &self,
        package: &Blob,
        names: &[String],
        loader: bool,
    ) -> Result<Patched, String> {
        let key =
            json!({"package": package.sha256, "patches": names, "loader": loader}).to_string();
        let built = self.cache.directory("wasm-patch", &key, |out| {
            fs::create_dir_all(out).map_err(|e| e.to_string())?;
            let bytes = fs::read(&package.path).map_err(|e| e.to_string())?;
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let (patched, report) = patch_wasm::apply_patches_with_loader(&bytes, &names, loader)?;
            fs::write(out.join("patched.bin"), patched).map_err(|e| e.to_string())?;
            fs::write(
                out.join("report.json"),
                serde_json::to_vec_pretty(&report).unwrap(),
            )
            .map_err(|e| e.to_string())
        })?;
        let label = selection(names, loader.then_some("SD Patch loader"));
        self.record("wasm-patch", &built, label, &[&package.path]);
        Ok(Patched {
            package: self.stored_file(built.join("patched.bin"))?,
            report: self.report(&built.join("report.json"))?,
        })
    }

    /// One `l6patch` build of `package`.
    pub(crate) fn l6patch(
        &self,
        package: &Blob,
        mode: l6patch::BuildMode,
        patches: &[String],
        effect_replacements: &[(String, String)],
    ) -> Result<Built, String> {
        let key = json!({
            "package": package.sha256,
            "mode": format!("{mode:?}"),
            "patches": patches,
            "effect_replacements": effect_replacements,
            "version": Option::<String>::None,
        })
        .to_string();
        let dir = self.cache.directory("l6patch", &key, |out| {
            let source = self.unpack(package)?.path;
            l6patch::build(l6patch::BuildRequest {
                source,
                output: out.to_path_buf(),
                patches: patches.to_vec(),
                effect_replacements: effect_replacements.to_vec(),
                version: None,
                mode,
            })
            .map_err(|error| format!("l6patch failed: {error}"))
        })?;
        let effects = effect_replacements
            .iter()
            .map(|(slot, effect)| format!("{slot}={effect}"))
            .collect::<Vec<_>>();
        let kind = match mode {
            l6patch::BuildMode::Firmware => "l6patch-firmware",
            l6patch::BuildMode::PatchLoader => "l6patch-loader",
            l6patch::BuildMode::Module => "l6patch-modules",
        };
        let label = selection(&[patches, &effects].concat(), None);
        self.record(kind, &dir, label, &[&package.path]);
        Ok(Built { dir })
    }

    /// The package an `l6patch` firmware or loader build wrote.
    pub(crate) fn built_package(&self, built: &Built, model: Model) -> Result<Blob, String> {
        self.stored_file(built.dir.join(model.package_file_name()))
    }

    /// The hosted SD modules the website offers for a selection, verified
    /// against its manifest and staged in load order. With effect
    /// replacements, the symbol report is rebuilt from `package` and the
    /// shipped bundle must equal that build byte for byte.
    pub(crate) fn hosted_modules(
        &self,
        package: &Blob,
        model: Model,
        patches: &[String],
        effect_replacements: &BTreeMap<String, String>,
    ) -> Result<PathBuf, String> {
        let root = l6max_host::paths::repository_root().join("web/public/loadable-patches");
        let manifest = self.source(&root.join("manifest.json"))?;
        let assignments = effect_replacements
            .iter()
            .map(|(slot, effect)| (slot.clone(), effect.clone()))
            .collect::<Vec<_>>();
        let symbols = (!assignments.is_empty())
            .then(|| self.l6patch(package, l6patch::BuildMode::Module, &[], &assignments))
            .transpose()?;
        let key = json!({
            "manifest": manifest.sha256,
            "model": model.label(),
            "patches": patches,
            "effect_replacements": effect_replacements,
            "symbols": symbols.as_ref().map(|built| built.dir.display().to_string()),
        })
        .to_string();
        let dir = self.cache.directory("hosted", &key, |out| {
            let staged = stage_website_modules(
                &root,
                &manifest.path,
                model,
                patches,
                effect_replacements,
                &out.join("PATCHES"),
            )?;
            if let (Some(staged), Some(symbols)) = (staged, &symbols) {
                // Reuse the functional effect checks with the shipped binary.
                // Rebuild only the symbol report; require byte identity before using it.
                crate::cache::copy_tree(&symbols.dir, &out.join("effect-symbols"))?;
                let mut report: Value = serde_json::from_slice(
                    &fs::read(symbols.dir.join(smoke_core::fixture_layout::PATCH_REPORT))
                        .map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let module = report["patches"][0]["file"]
                    .as_str()
                    .and_then(|f| Path::new(f).file_name())
                    .ok_or("missing rebuilt effect module name")?;
                if crate::hashing::hash(&symbols.dir.join("PATCHES").join(module))?
                    != crate::hashing::hash(&staged)?
                {
                    return Err("prebuilt effect bytes differ from the symbol-report build".into());
                }
                report["patches"][0]["file"] = json!(staged.file_name().unwrap().to_string_lossy());
                fs::write(
                    out.join(smoke_core::fixture_layout::PATCH_REPORT),
                    serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(())
        })?;
        let effects = effect_replacements
            .iter()
            .map(|(slot, effect)| format!("{slot}={effect}"))
            .collect::<Vec<_>>();
        let mut inputs = vec![manifest.path.as_path()];
        inputs.extend(symbols.as_ref().map(|built| built.dir.as_path()));
        let label = selection(&[patches, &effects].concat(), None);
        self.record("hosted", &dir, label, &inputs);
        Ok(dir)
    }

    /// A NOR state built from its spec, seeding missing NOR from `seed`.
    pub(crate) fn state(&self, spec: &StateSpec, seed: &Tree) -> Result<State, String> {
        let key = json!({"spec": spec.resolved, "firmware": *seed.files}).to_string();
        let built = self.cache.directory("state", &key, |out| {
            fs::create_dir_all(out.join("state")).map_err(|e| e.to_string())?;
            let report = l6nor::state::apply(&spec.spec, Some(&seed.path), &out.join("state"))?;
            fs::write(
                out.join("applied.json"),
                serde_json::to_vec_pretty(&json!(report)).unwrap(),
            )
            .map_err(|e| e.to_string())
        })?;
        self.record(
            "state",
            &built,
            short(&spec.resolved),
            &[&spec.path, &seed.path],
        );
        Ok(State {
            tree: self.stored_tree(built.join("state"))?,
            applied: self.report(&built.join("applied.json"))?,
        })
    }

    /// `state` with its MAIN NOR seeded from `firmware`, keeping the settings
    /// it stores there.
    pub(crate) fn reseed(&self, state: &Tree, firmware: &Tree) -> Result<Tree, String> {
        let key = json!({
            "state": digest(&json!(*state.files)),
            "firmware": digest(&json!(*firmware.files)),
        })
        .to_string();
        let built = self.cache.directory("reseeded", &key, |out| {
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
        })?;
        self.record(
            "reseeded",
            &built,
            String::new(),
            &[&state.path, &firmware.path],
        );
        self.stored_tree(built.join("state"))
    }

    /// A card image built from its resolved spec, keyed by the bytes of the
    /// files it copies. Only on a volume that clones files: elsewhere each
    /// case builds its own sparse image.
    pub(crate) fn card(
        &self,
        card: &sd_image::spec::CardSpec,
        base: &Path,
    ) -> Result<Blob, String> {
        let mut copies = Vec::new();
        let mut key_card = card.clone();
        for file in &mut key_card.file {
            if let sd_image::spec::Content::Copy(path) = &mut file.content {
                let content_hash = self.copied(&base.join(&*path))?;
                copies.push(json!([file.path, content_hash]));
                // The source path may point into this run's directory;
                // the card depends on the file's bytes, not that path.
                *path = PathBuf::from(format!("sha256:{content_hash}"));
            }
        }
        let resolved = serde_json::to_value(&key_card).map_err(|e| e.to_string())?;
        let key = json!({"card": digest(&resolved), "copies": copies}).to_string();
        let built = self.cache.directory("card", &key, |out| {
            fs::create_dir_all(out).map_err(|e| e.to_string())?;
            card.build(&out.join("card.img"), base)
                .map_err(|e| e.to_string())
        })?;
        self.record("card", &built, short(&digest(&resolved)), &[]);
        let path = built.join("card.img");
        let sha256 = self.stored.get(&path.to_string_lossy(), || {
            crate::hashing::hash_sparse(&path)
        })?;
        Ok(Blob { path, sha256 })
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
        fixture: smoke_core::UpdateFixture,
        source: &Blob,
        boot: &crate::update::Boot,
        patched: Option<&Patched>,
    ) -> Result<Blob, String> {
        let key = json!({
            "fixture": format!("{fixture:?}"),
            "source": source.sha256,
            "boot_package": boot.package,
            "boot_main": boot.main,
            "patched": patched.map(|patched| &patched.package.sha256),
        })
        .to_string();
        let built = self.cache.directory("update", &key, |out| {
            let bytes = crate::update::stage(fixture, source, boot, patched)?;
            fs::create_dir_all(out).map_err(|e| e.to_string())?;
            fs::write(out.join("staged-update.bin"), bytes).map_err(|e| e.to_string())
        })?;
        let mut inputs = vec![source.path.as_path()];
        inputs.extend(patched.map(|patched| patched.package.path.as_path()));
        self.record("update", &built, format!("{fixture:?}"), &inputs);
        self.stored_file(built.join("staged-update.bin"))
    }
}

/// A state spec: its file's hash, the spec with what it extends, and the
/// resolved form's digest.
pub(crate) struct StateSpec {
    pub(crate) path: PathBuf,
    pub(crate) sha256: String,
    pub(crate) spec: l6nor::StateSpec,
    pub(crate) resolved: String,
}

impl StateSpec {
    pub(crate) fn load(nodes: &Nodes, path: &Path) -> Result<Self, String> {
        let spec = l6nor::StateSpec::load(path)?;
        Ok(Self {
            path: path.to_owned(),
            sha256: nodes.source(path)?.sha256,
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

/// Copy the hash-verified files the website offers for a selection into
/// `destination`, named by load order. Returns the effect bundle, if any.
fn stage_website_modules(
    root: &Path,
    manifest: &Path,
    model: Model,
    patches: &[String],
    effect_replacements: &BTreeMap<String, String>,
    destination: &Path,
) -> Result<Option<PathBuf>, String> {
    let manifest: Value = serde_json::from_slice(&fs::read(manifest).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    let copy_entry = |order: u32, entry: &Value| -> Result<PathBuf, String> {
        let file = Path::new(
            entry["file"]
                .as_str()
                .ok_or("hosted module has no filename")?,
        );
        if !file
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
        {
            return Err("invalid hosted module path".into());
        }
        let source = root.join(file);
        if Some(crate::hashing::hash(&source)?.as_str()) != entry["sha256"].as_str() {
            return Err(format!(
                "hosted module checksum mismatch: {}",
                file.display()
            ));
        }
        let file_name = file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("invalid hosted module filename")?;
        let staged = destination.join(format!("{order:02}-{file_name}"));
        fs::copy(source, &staged).map_err(|e| e.to_string())?;
        Ok(staged)
    };
    let modules = manifest["modules"]
        .as_array()
        .ok_or("missing hosted modules list")?;
    for name in patches {
        let order = patch_core::patch_package(name)
            .ok_or_else(|| format!("unknown hosted patch {name}"))?
            .order;
        copy_entry(
            order,
            modules
                .iter()
                .find(|entry| entry["id"] == *name && entry["model"] == model.label())
                .ok_or_else(|| format!("no hosted module {name} for {}", model.label()))?,
        )?;
    }
    if !effect_replacements.is_empty() {
        let slot = |name| {
            effect_replacements
                .get(name)
                .map_or("stock", String::as_str)
        };
        let order = patch_core::patch_package(patch_core::EFFECT_REPLACEMENT_ROUTER_PACKAGE)
            .ok_or("effect replacement router is not in the catalog")?
            .order;
        return copy_entry(
            order,
            manifest["effect_replacements"]
                .as_array()
                .ok_or("missing effect bundles list")?
                .iter()
                .find(|e| e["room"] == slot("room") && e["spring"] == slot("spring"))
                .ok_or("no hosted effect bundle for those assignments")?,
        )
        .map(Some);
    }
    Ok(None)
}

/// How the graph names a row.
pub(crate) fn row_name(case: &str, model: &str, backend: &str) -> String {
    format!("{case} ({model}, {backend})")
}

/// The first 12 hex digits of a hash, for labels.
fn short(sha256: &str) -> String {
    sha256.chars().take(12).collect()
}

/// A selection's names for a label, and `extra` when given.
fn selection(names: &[String], extra: Option<&str>) -> String {
    let names = names
        .iter()
        .map(String::as_str)
        .chain(extra)
        .collect::<Vec<_>>();
    if names.is_empty() {
        "nothing".into()
    } else {
        names.join(", ")
    }
}
