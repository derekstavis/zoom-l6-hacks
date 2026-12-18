//! Planning a case: the graph nodes it boots from, built before its case
//! directory exists, and the reuse key read from their outputs.
//!
//! A reused case stops here. A case that runs materializes the same outputs
//! into its directory ([`crate::fixture::materialize`]), so the key, the
//! fixture and `inputs.json` cannot disagree.
use crate::{
    catalog::Case,
    fixture::Fixture,
    hashing::digest,
    nodes::{Blob, Built, Nodes, Patched, Tree},
    report::{CaseError, InPhase, Phase},
};
use l6fw::Model;
use serde_json::{Value, json};
use smoke_core::{Backend, Scenario};
use std::{collections::BTreeMap, fs, path::PathBuf, sync::Arc};

/// The firmware a case boots.
#[derive(Clone)]
pub(crate) enum Boot {
    /// The configured package, or the SD Patch loader of an SD case.
    Package,
    /// Patched by the browser patcher.
    Browser(Patched),
    /// Patched by `l6patch`, for patches the browser patcher does not build.
    Built(Built),
}

/// The SD Patch loader of an SD case.
#[derive(Clone)]
pub(crate) enum Loader {
    Browser(Patched),
    Built(Built),
}

/// The SD modules an SD case puts on its card.
#[derive(Clone)]
pub(crate) enum Bundle {
    /// Built with `l6patch`.
    Built(Built),
    /// The website's hosted files.
    Hosted { dir: PathBuf, symbols: bool },
}

#[derive(Clone)]
pub(crate) struct Sd {
    pub(crate) stock: Tree,
    pub(crate) loader: Loader,
    pub(crate) bundle: Option<(Bundle, String)>,
}

/// Everything a case boots from, as node outputs.
#[derive(Clone)]
pub(crate) struct Planned {
    pub(crate) fixture: Fixture,
    pub(crate) scenario: Option<Scenario>,
    /// The configured package.
    pub(crate) stock: Blob,
    pub(crate) boot: Boot,
    /// The package the case boots, as `--firmware-package`.
    pub(crate) package: Blob,
    /// The patch report of a patched or SD boot.
    pub(crate) report: Option<Value>,
    /// The unpacked boot package.
    pub(crate) unpacked: Tree,
    /// The booted firmware files: the unpacked package and, when patched,
    /// its `patch.json`.
    pub(crate) firmware: Arc<BTreeMap<String, String>>,
    pub(crate) sd: Option<Sd>,
    /// The browser-patched update of `update_patches`.
    pub(crate) update: Option<Patched>,
    /// The package a managed update stages on its card.
    pub(crate) staged_update: Option<Blob>,
    /// What the case child installs itself; see [`installed`].
    pub(crate) installed: Option<String>,
}

impl Planned {
    /// Whether the case boots firmware the tools built.
    pub(crate) fn derived(&self) -> bool {
        !self.fixture.patches.is_empty()
            || self.fixture.sd_patches.is_some()
            || self.update.is_some()
    }

    pub(crate) fn update_patches(&self) -> &[String] {
        self.scenario
            .as_ref()
            .and_then(|scenario| scenario.update_patches.get(&self.fixture.model))
            .map_or(&[], Vec::as_slice)
    }

    /// The reuse key and its inputs; see [`crate::reuse`].
    pub(crate) fn key(
        &self,
        case: &Case,
        backend: Backend,
        definition: &str,
        patch_assets: &str,
        resources: bool,
    ) -> (String, Value) {
        let scenario = self.scenario.as_ref();
        crate::reuse::key(&crate::reuse::KeyInputs {
            case: &case.id,
            model: self.fixture.model,
            backend,
            definition,
            firmware: &digest(&json!(*self.firmware)),
            sd_modules: self
                .sd
                .as_ref()
                .and_then(|sd| sd.bundle.as_ref())
                .map(|(_, digest)| digest.as_str()),
            update_package: self.update.as_ref().map(|p| p.package.sha256.as_str()),
            update_card_package: self.staged_update.as_ref().map(|b| b.sha256.as_str()),
            installed: self.installed.as_deref(),
            patch_assets: scenario
                .is_some_and(crate::reuse::tests_composer)
                .then_some(patch_assets),
            resources,
        })
    }

    /// The node outputs the case boots from, for [`Nodes::record_row`]:
    /// the booted firmware, the SD modules and the update packages.
    pub(crate) fn node_paths(&self) -> Vec<&std::path::Path> {
        let mut paths = vec![self.unpacked.path.as_path()];
        match self.sd.as_ref().and_then(|sd| sd.bundle.as_ref()) {
            Some((Bundle::Built(built), _)) => paths.push(&built.dir),
            Some((Bundle::Hosted { dir, .. }, _)) => paths.push(dir),
            None => {}
        }
        paths.extend(self.update.as_ref().map(|p| p.package.path.as_path()));
        paths.extend(self.staged_update.as_ref().map(|b| b.path.as_path()));
        paths
    }

    /// Free resident patch capacity of the booted firmware.
    pub(crate) fn resident_free_bytes(&self) -> Result<u32, String> {
        let patched = !self.fixture.patches.is_empty() || self.fixture.sd_patches.is_some();
        crate::accounting::resident_free_bytes(
            patched.then_some(self.report.as_ref()).flatten(),
            &self.unpacked.path,
            self.fixture.model,
            patched,
        )
    }
}

/// Plan `case`'s fixture: build or find every node it boots from.
pub(crate) fn plan(
    nodes: &Nodes,
    fixture: &Fixture,
    case: &Case,
    scenario: Option<Scenario>,
) -> Result<Planned, CaseError> {
    let failed = |message: String| CaseError::failed(Phase::Fixture, message);
    let model = fixture.model;
    let configured = fixture
        .firmware_package
        .as_ref()
        .ok_or_else(|| failed("no firmware package configured".into()))?;
    let stock = nodes.source(configured).failed_in(Phase::Fixture)?;
    // The SD Patch loader replaces the booted firmware of an SD case.
    let sd = match &fixture.sd_patches {
        None => None,
        Some(patches) => {
            if !fixture.installed_patches.is_empty() {
                return Err(failed(
                    "SD patch fixtures cannot combine installed_patches".into(),
                ));
            }
            let effects = &fixture.effect_replacements;
            if (!patches.is_empty() || !effects.is_empty()) && fixture.card_spec.is_none() {
                return Err(failed("SD patches need a card spec".into()));
            }
            let website = fixture.sd_bundle_mode.as_deref() == Some("website");
            let loader = if website {
                Loader::Browser(
                    nodes
                        .wasm_patch(&stock, &fixture.patches, true)
                        .failed_in(Phase::Fixture)?,
                )
            } else {
                Loader::Built(
                    nodes
                        .l6patch(
                            &stock,
                            l6patch::BuildMode::PatchLoader,
                            &fixture.patches,
                            &[],
                        )
                        .failed_in(Phase::Fixture)?,
                )
            };
            let bundle = if patches.is_empty() && effects.is_empty() {
                None
            } else if website {
                let dir = nodes
                    .hosted_modules(&stock, model, patches, effects)
                    .failed_in(Phase::Fixture)?;
                let digest = nodes
                    .bundle_digest(&dir.join("PATCHES"))
                    .failed_in(Phase::Fixture)?;
                Some((
                    Bundle::Hosted {
                        dir,
                        symbols: !effects.is_empty(),
                    },
                    digest,
                ))
            } else {
                let assignments = effects
                    .iter()
                    .map(|(slot, effect)| (slot.clone(), effect.clone()))
                    .collect::<Vec<_>>();
                let built = nodes
                    .l6patch(&stock, l6patch::BuildMode::Module, patches, &assignments)
                    .failed_in(Phase::Fixture)?;
                let digest = nodes
                    .bundle_digest(&built.dir.join("PATCHES"))
                    .failed_in(Phase::Fixture)?;
                Some((Bundle::Built(built), digest))
            };
            Some(Sd {
                stock: nodes.unpack(&stock).failed_in(Phase::Fixture)?,
                loader,
                bundle,
            })
        }
    };
    let (boot, package, report) = match (&sd, fixture.patches.is_empty()) {
        (Some(sd), _) => match &sd.loader {
            Loader::Browser(patched) => (
                Boot::Package,
                patched.package.clone(),
                Some(patched.report.clone()),
            ),
            Loader::Built(built) => (
                Boot::Package,
                nodes
                    .built_package(built, model)
                    .failed_in(Phase::Fixture)?,
                Some(
                    nodes
                        .report(&built.dir.join(smoke_core::fixture_layout::PATCH_REPORT))
                        .failed_in(Phase::Fixture)?,
                ),
            ),
        },
        (None, true) => (Boot::Package, stock.clone(), None),
        // The browser patcher builds what it supports, as the website does.
        // Other firmware patches are built with l6patch.
        (None, false)
            if patch_core::Plan::new(
                model,
                patch_core::Delivery::Browser,
                &fixture.patches,
                &[],
            )
            .is_ok() =>
        {
            let patched = nodes
                .wasm_patch(&stock, &fixture.patches, false)
                .failed_in(Phase::Fixture)?;
            (
                Boot::Browser(patched.clone()),
                patched.package,
                Some(patched.report),
            )
        }
        (None, false) => {
            let built = nodes
                .l6patch(&stock, l6patch::BuildMode::Firmware, &fixture.patches, &[])
                .failed_in(Phase::Fixture)?;
            let report = nodes
                .report(&built.dir.join("patch.json"))
                .failed_in(Phase::Fixture)?;
            (
                Boot::Built(built.clone()),
                nodes
                    .built_package(&built, model)
                    .failed_in(Phase::Fixture)?,
                Some(report),
            )
        }
    };
    let unpacked = nodes.unpack(&package).failed_in(Phase::Fixture)?;
    let firmware = match &boot {
        Boot::Package => unpacked.files.clone(),
        Boot::Browser(_) | Boot::Built(_) => {
            // The case writes the report beside the unpacked files.
            let mut files = (*unpacked.files).clone();
            let bytes = serde_json::to_vec_pretty(report.as_ref().unwrap()).unwrap();
            files.insert(
                "patch.json".into(),
                format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&bytes)),
            );
            Arc::new(files)
        }
    };
    let main = fs::read(unpacked.path.join("main_firmware.bin")).failed_in(Phase::Fixture)?;
    if l6fw::model_from_main(&main).failed_in(Phase::Fixture)? != model {
        return Err(failed(
            "fixture model differs from selected firmware".into(),
        ));
    }
    let update_patches = scenario
        .as_ref()
        .and_then(|scenario| scenario.update_patches.get(&model).cloned())
        .unwrap_or_default();
    let update = if update_patches.is_empty() {
        None
    } else {
        let patched = nodes
            .wasm_patch(&stock, &update_patches, false)
            .failed_in(Phase::Fixture)?;
        if nodes
            .package_model(&patched.package)
            .failed_in(Phase::Fixture)?
            != model
        {
            return Err(failed(
                "update package belongs to a different model than the fixture".into(),
            ));
        }
        Some(patched)
    };
    let staged_update = match scenario.as_ref().and_then(|s| s.update_fixture) {
        None => None,
        Some(update_fixture) => {
            if case.no_sd
                || case.volatile
                || fixture.state_spec.is_some()
                || fixture.card_spec.is_some()
            {
                return Err(failed(
                    "managed update needs an isolated persistent state and its own card".into(),
                ));
            }
            let expected = if update_fixture.is_l6() {
                Model::L6
            } else {
                Model::L6max
            };
            if firmware.get("main_firmware.bin").map(String::as_str)
                != Some(expected.stock_main_sha256())
            {
                return Err(failed(
                    "managed update needs the model’s hash-pinned stock MAIN".into(),
                ));
            }
            // The update starts from the package the case boots.
            let source = match &sd {
                Some(_) => package.clone(),
                None => stock.clone(),
            };
            let boot = crate::update::Boot {
                package: package.sha256.clone(),
                main: firmware["main_firmware.bin"].clone(),
            };
            Some(
                nodes
                    .staged_update(update_fixture, &source, &boot, update.as_ref())
                    .failed_in(Phase::Fixture)?,
            )
        }
    };
    let installed = match &scenario {
        Some(scenario) if crate::reuse::child_installs_patches(scenario) => {
            Some(installed(nodes, &stock, model, fixture).failed_in(Phase::Fixture)?)
        }
        _ => None,
    };
    Ok(Planned {
        fixture: fixture.clone(),
        scenario,
        stock,
        boot,
        package,
        report,
        unpacked,
        firmware,
        sd,
        update,
        staged_update,
        installed,
    })
}

/// Digest of what the case child installs before it boots: the patched
/// package and the SD modules, by name. The child composes them with the
/// same host code, from the configured package and the scenario's
/// selection; `--no-auto-setup` gives it no configured patches or effects.
fn installed(
    nodes: &Nodes,
    stock: &Blob,
    model: Model,
    fixture: &Fixture,
) -> Result<String, String> {
    let effects = BTreeMap::new();
    let sd_selected = &fixture.installed_sd_patches;
    let selected = fixture
        .installed_patches
        .iter()
        .filter(|patch| !sd_selected.contains(patch))
        .cloned()
        .collect::<Vec<_>>();
    let (selected, sd_selected) =
        l6max_host::firmware_patches::installation_patches(&selected, sd_selected, &effects)?;
    let loader = !sd_selected.is_empty();
    let package = if selected.is_empty() && !loader {
        None
    } else {
        Some(nodes.wasm_patch(stock, &selected, loader)?.package.sha256)
    };
    let sha = |bytes: &[u8]| format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(bytes));
    Ok(digest(&json!({
        "package": package,
        "sd_modules": l6max_host::sd_patches::modules(model, &sd_selected, &effects)?
            .iter()
            .map(|(name, bytes)| json!([name, sha(bytes)]))
            .collect::<Vec<_>>(),
    })))
}
