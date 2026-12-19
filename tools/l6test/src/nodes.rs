//! The run's artifacts: every node a test depends on, built once per
//! distinct input and carrying the digest of its output.
//!
//! A node's key digests what built it, its recipe and its inputs' digests,
//! so requests whose inputs are byte-identical share one build however they
//! were produced. Each node is recorded with a readable address and its
//! inputs by role; `artifacts.json` lists them. The planner ([`crate::plan`]),
//! the case directory ([`crate::fixture`]), `inputs.json` and test keys all
//! read these outputs; nothing re-hashes a case's copy of them.
use crate::{
    address::{Address, Kind},
    cache::RunCache,
    hashing::{digest, files, hash_patch_directory},
    pins::Pins,
};
use l6fw::Model;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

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

/// A file, the SHA-256 of its bytes and the node it came from.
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

/// A directory, the SHA-256 of each file by relative path and the node it
/// came from.
#[derive(Clone, Debug)]
pub(crate) struct Tree {
    pub(crate) path: PathBuf,
    pub(crate) files: Arc<BTreeMap<String, String>>,
    pub(crate) node: String,
}

impl Tree {
    pub(crate) fn input(&self) -> Input {
        Input {
            digest: digest(&json!(*self.files)),
            node: Some(self.node.clone()),
        }
    }
}

/// A patched package and the report of patching it.
#[derive(Clone, Debug)]
pub(crate) struct Patched {
    pub(crate) package: Blob,
    pub(crate) report: Value,
}

/// A build directory and the node that wrote it.
#[derive(Clone, Debug)]
pub(crate) struct Built {
    pub(crate) dir: PathBuf,
    pub(crate) node: String,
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

/// One node of the run's dependency graph, as `artifacts.json` records it;
/// see `docs/development/testing.md#artifacts`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Node {
    /// A readable name. Nodes built from different inputs may share one.
    pub(crate) address: String,
    /// The tool that built it, or `source` for a file only read.
    pub(crate) built_by: String,
    /// What the tool was asked to build, beyond its inputs.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub(crate) recipe: Value,
    /// Its inputs, by role.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) inputs: BTreeMap<String, Input>,
    /// The digest of its output, which nodes that read it key on.
    pub(crate) digest: String,
}

/// A node's key: the digest of what built it, its recipe and its inputs'
/// digests. Byte-identical inputs give one key however they were produced.
pub(crate) fn key(built_by: &str, recipe: &Value, inputs: &BTreeMap<String, Input>) -> String {
    let digests: BTreeMap<&str, &str> = inputs
        .iter()
        .map(|(role, input)| (role.as_str(), input.digest.as_str()))
        .collect();
    digest(&json!({"built_by": built_by, "recipe": recipe, "inputs": digests}))
}

/// The node builders of one run.
pub(crate) struct Nodes<'a> {
    cache: &'a RunCache,
    pins: &'a Pins,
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
    /// Every node the run built or read, by key.
    lineage: Mutex<BTreeMap<String, Node>>,
}

impl<'a> Nodes<'a> {
    pub(crate) fn new(cache: &'a RunCache, pins: &'a Pins, output: &'a Path) -> Self {
        Self {
            cache,
            pins,
            root: l6max_host::paths::repository_root().to_path_buf(),
            output,
            stored: Memo::default(),
            trees: Memo::default(),
            reports: Memo::default(),
            models: Memo::default(),
            lineage: Mutex::default(),
        }
    }

    pub(crate) fn cache(&self) -> &RunCache {
        self.cache
    }

    /// Every node the run built or read, by key.
    pub(crate) fn lineage(&self) -> BTreeMap<String, Node> {
        self.lineage.lock().unwrap().clone()
    }

    /// Record a node and return its key.
    fn record(
        &self,
        address: Address,
        built_by: &str,
        recipe: Value,
        inputs: BTreeMap<String, Input>,
        output: &str,
    ) -> String {
        let key = key(built_by, &recipe, &inputs);
        self.lineage
            .lock()
            .unwrap()
            .entry(key.clone())
            .or_insert_with(|| Node {
                address: address.to_string(),
                built_by: built_by.into(),
                recipe,
                inputs,
                digest: output.into(),
            });
        key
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
        let node = self.record(
            address,
            "source",
            json!({"sha256": sha256}),
            BTreeMap::new(),
            &sha256,
        );
        Ok(Blob {
            path: path.to_owned(),
            sha256,
            node,
        })
    }

    /// A file the store owns, produced by node `node`.
    fn stored_file(&self, path: PathBuf, node: &str) -> Result<Blob, String> {
        let sha256 = self
            .stored
            .get(&path.to_string_lossy(), || crate::hashing::hash(&path))?;
        Ok(Blob {
            path,
            sha256,
            node: node.into(),
        })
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

    /// The model a package is for.
    pub(crate) fn package_model(&self, package: &Blob) -> Result<Model, String> {
        self.models.get(&package.sha256, || {
            let bytes = fs::read(&package.path).map_err(|e| e.to_string())?;
            l6fw::model_from_package(&bytes).map_err(|e| e.to_string())
        })
    }

    /// A package unpacked, unrecorded: a step inside another node.
    fn unpacked(&self, package: &Blob) -> Result<PathBuf, String> {
        self.cache.directory("unpacked", &package.sha256, |out| {
            l6fw::unpack(&package.path, out)
        })
    }

    /// A package, unpacked, as firmware `at`. Cases only read the directory;
    /// one that needs a `patch.json` beside the files copies it first.
    pub(crate) fn unpack(&self, package: &Blob, at: Address) -> Result<Tree, String> {
        let dir = self.unpacked(package)?;
        let files = self.stored_tree(&dir)?;
        let node = self.record(
            at,
            "l6fw",
            Value::Null,
            BTreeMap::from([("package".into(), package.input())]),
            &digest(&json!(*files)),
        );
        Ok(Tree {
            path: dir,
            files,
            node,
        })
    }

    /// A package patched with the browser patcher, with or without the SD
    /// Patch loader.
    pub(crate) fn wasm_patch(
        &self,
        package: &Blob,
        names: &[String],
        loader: bool,
        at: Address,
    ) -> Result<Patched, String> {
        let recipe = json!({"patches": names, "loader": loader});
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
        let sha256 = self
            .stored
            .get(&built.join("patched.bin").to_string_lossy(), || {
                crate::hashing::hash(&built.join("patched.bin"))
            })?;
        let node = self.record(
            at,
            "patch-wasm",
            recipe,
            BTreeMap::from([("package".into(), package.input())]),
            &sha256,
        );
        Ok(Patched {
            package: self.stored_file(built.join("patched.bin"), &node)?,
            report: self.report(&built.join("report.json"))?,
        })
    }

    /// One `l6patch` build of `package`. Its output is the package it writes
    /// or, for modules, the SD bundle.
    pub(crate) fn l6patch(
        &self,
        package: &Blob,
        mode: l6patch::BuildMode,
        patches: &[String],
        effect_replacements: &[(String, String)],
        at: Address,
    ) -> Result<Built, String> {
        let recipe = json!({
            "mode": format!("{mode:?}"),
            "patches": patches,
            "effect_replacements": effect_replacements,
        });
        let key = json!({
            "package": package.sha256,
            "mode": format!("{mode:?}"),
            "patches": patches,
            "effect_replacements": effect_replacements,
            "version": Option::<String>::None,
        })
        .to_string();
        let dir = self.cache.directory("l6patch", &key, |out| {
            let source = self.unpacked(package)?;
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
        let output = match mode {
            l6patch::BuildMode::Module => self.bundle_digest(&dir.join("PATCHES"))?,
            l6patch::BuildMode::Firmware | l6patch::BuildMode::PatchLoader => {
                let file = dir.join(self.package_model(package)?.package_file_name());
                self.stored
                    .get(&file.to_string_lossy(), || crate::hashing::hash(&file))?
            }
        };
        let node = self.record(
            at,
            "l6patch",
            recipe,
            BTreeMap::from([("package".into(), package.input())]),
            &output,
        );
        Ok(Built { dir, node })
    }

    /// The package an `l6patch` firmware or loader build wrote.
    pub(crate) fn built_package(&self, built: &Built, model: Model) -> Result<Blob, String> {
        self.stored_file(built.dir.join(model.package_file_name()), &built.node)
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
                    assignments
                        .iter()
                        .map(|(slot, effect)| (slot.as_str(), effect.as_str())),
                );
                self.l6patch(
                    package,
                    l6patch::BuildMode::Module,
                    &[],
                    &assignments,
                    Address::artifact(Kind::Modules, model, set),
                )
            })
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
        let mut inputs = BTreeMap::from([("manifest".into(), manifest.input())]);
        if let Some(symbols) = &symbols {
            inputs.insert(
                "symbols".into(),
                Input {
                    digest: self.bundle_digest(&symbols.dir.join("PATCHES"))?,
                    node: Some(symbols.node.clone()),
                },
            );
        }
        let node = self.record(
            at,
            "website",
            json!({"patches": patches, "effect_replacements": effect_replacements}),
            inputs,
            &self.bundle_digest(&dir.join("PATCHES"))?,
        );
        Ok(Built { dir, node })
    }

    /// A NOR state built from its spec, seeding missing NOR from `seed`.
    pub(crate) fn state(
        &self,
        spec: &StateSpec,
        seed: &Tree,
        at: Address,
    ) -> Result<State, String> {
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
        let files = self.stored_tree(&built.join("state"))?;
        let node = self.record(
            at,
            "l6nor",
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
            &digest(&json!(*files)),
        );
        Ok(State {
            tree: Tree {
                path: built.join("state"),
                files,
                node,
            },
            applied: self.report(&built.join("applied.json"))?,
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
        let files = self.stored_tree(&built.join("state"))?;
        let node = self.record(
            at,
            "l6nor",
            json!("reseed"),
            BTreeMap::from([
                ("state".into(), state.input()),
                ("firmware".into(), firmware.input()),
            ]),
            &digest(&json!(*files)),
        );
        Ok(Tree {
            path: built.join("state"),
            files,
            node,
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
        let mut copies = Vec::new();
        let mut inputs = BTreeMap::new();
        let mut key_card = card.clone();
        for file in &mut key_card.file {
            if let sd_image::spec::Content::Copy(path) = &mut file.content {
                let content_hash = self.copied(&base.join(&*path))?;
                copies.push(json!([file.path, content_hash]));
                inputs.insert(file.path.clone(), Input::value(content_hash.clone()));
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
        let path = built.join("card.img");
        let sha256 = self.stored.get(&path.to_string_lossy(), || {
            crate::hashing::hash_sparse(&path)
        })?;
        let node = self.record(at, "sd-image", json!(digest(&resolved)), inputs, &sha256);
        Ok(Blob { path, sha256, node })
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
        at: Address,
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
        let mut inputs = BTreeMap::from([
            ("source".into(), source.input()),
            ("boot_package".into(), Input::value(boot.package.clone())),
            ("boot_main".into(), Input::value(boot.main.clone())),
        ]);
        if let Some(patched) = patched {
            inputs.insert("patched".into(), patched.package.input());
        }
        let file = built.join("staged-update.bin");
        let sha256 = self
            .stored
            .get(&file.to_string_lossy(), || crate::hashing::hash(&file))?;
        let node = self.record(at, "l6test", json!(format!("{fixture:?}")), inputs, &sha256);
        self.stored_file(file, &node)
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
