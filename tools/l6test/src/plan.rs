//! Planning a test: the nodes it boots from, built before its case directory
//! exists, and its key, read from their outputs.
//!
//! A test whose result is recorded stops here. A test that runs materializes
//! the same outputs into its directory ([`crate::fixture::materialize`]), so
//! the key, the fixture and `inputs.json` cannot disagree.
use crate::{
    address::{Address, Kind, Placement, patch_set},
    catalog::Case,
    fixture::Fixture,
    hashing::digest,
    nodes::{Blob, Built, Input, Mode, Nodes, Patched, Report, Tree},
    report::{CaseError, InPhase, Phase},
};
use l6fw::Model;
use serde_json::json;
use smoke_core::Scenario;
use std::{collections::BTreeMap, fs, sync::Arc};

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
    Hosted { built: Built, symbols: bool },
}

impl Bundle {
    fn node(&self) -> &str {
        match self {
            Bundle::Built(built) | Bundle::Hosted { built, .. } => &built.node,
        }
    }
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
    pub(crate) report: Option<Report>,
    /// The unpacked boot package.
    pub(crate) unpacked: Tree,
    /// The booted firmware files: the unpacked package and, when patched,
    /// its `patch.json`. Empty when predicted.
    pub(crate) firmware: Arc<BTreeMap<String, String>>,
    /// The booted firmware, as a test input.
    pub(crate) booted: Input,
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

    /// The test's inputs, by role: everything its result depends on
    /// besides the model and backend; see [`crate::records::test_key`].
    /// Neither the case id nor the scenario's name is among them, so
    /// renaming a case costs no run.
    pub(crate) fn inputs(&self, definition: &str, patch_assets: &str) -> BTreeMap<String, Input> {
        let mut inputs = BTreeMap::from([
            ("definition".to_owned(), Input::value(definition)),
            ("firmware".to_owned(), self.booted.clone()),
        ]);
        if let Some((bundle, digest)) = self.sd.as_ref().and_then(|sd| sd.bundle.as_ref()) {
            inputs.insert(
                "modules".into(),
                Input {
                    digest: digest.clone(),
                    node: Some(bundle.node().to_owned()),
                },
            );
        }
        if let Some(update) = &self.update {
            inputs.insert("update".into(), update.package.input());
        }
        if let Some(staged) = &self.staged_update {
            inputs.insert("card_update".into(), staged.input());
        }
        if let Some(installed) = &self.installed {
            inputs.insert("installed".into(), Input::value(installed.clone()));
        }
        if self
            .scenario
            .as_ref()
            .is_some_and(crate::records::tests_composer)
        {
            inputs.insert("patch_assets".into(), Input::value(patch_assets));
        }
        inputs
    }

    /// Free resident patch capacity of the booted firmware.
    pub(crate) fn resident_free_bytes(&self) -> Result<u32, String> {
        let patched = !self.fixture.patches.is_empty() || self.fixture.sd_patches.is_some();
        crate::accounting::resident_free_bytes(
            patched
                .then_some(self.report.as_ref())
                .flatten()
                .map(|report| &report.value),
            &self.unpacked.path,
            self.fixture.model,
            patched,
        )
    }
}

/// Plan `case`'s fixture: build or find every node it boots from. In
/// [`Mode::Predict`] nothing is built and the checks that read bytes are
/// left to the run that recorded the nodes; `Ok(None)` means a node is not
/// recorded.
pub(crate) fn plan(
    nodes: &Nodes,
    mode: Mode,
    fixture: &Fixture,
    case: &Case,
    scenario: Option<Scenario>,
) -> Result<Option<Planned>, CaseError> {
    match plan_in(nodes, mode, fixture, case, scenario) {
        Err(error) if mode == Mode::Predict && error.message == crate::nodes::UNRECORDED => {
            Ok(None)
        }
        result => result.map(Some),
    }
}

fn plan_in(
    nodes: &Nodes,
    mode: Mode,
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
    let stock = nodes
        .configured_package(configured, model)
        .failed_in(Phase::Fixture)?;
    let at = |kind, subject: String| Address::artifact(kind, model, subject);
    let none = BTreeMap::new();
    let firmware_effects = &fixture.firmware_effect_replacements;
    let firmware_set = set((&fixture.patches, firmware_effects), (&[], &none));
    let firmware_assignments = firmware_effects
        .iter()
        .map(|(slot, effect)| (slot.clone(), effect.clone()))
        .collect::<Vec<_>>();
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
            let sd_set = set((&[], &none), (patches, effects));
            let loader = if website {
                Loader::Browser(
                    nodes
                        .wasm_patch(
                            mode,
                            &stock,
                            &fixture.patches,
                            true,
                            at(Kind::Loader, format!("hosted.{firmware_set}")),
                        )
                        .failed_in(Phase::Fixture)?,
                )
            } else {
                Loader::Built(
                    nodes
                        .l6patch(
                            mode,
                            &stock,
                            model,
                            l6patch::BuildMode::PatchLoader,
                            &fixture.patches,
                            &firmware_assignments,
                            at(Kind::Loader, firmware_set.clone()),
                        )
                        .failed_in(Phase::Fixture)?,
                )
            };
            let bundle = if patches.is_empty() && effects.is_empty() {
                None
            } else if website {
                let built = nodes
                    .hosted_modules(
                        mode,
                        &stock,
                        model,
                        patches,
                        effects,
                        at(Kind::Modules, format!("hosted.{sd_set}")),
                    )
                    .failed_in(Phase::Fixture)?;
                let digest = built.digest.clone();
                Some((
                    Bundle::Hosted {
                        built,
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
                    .l6patch(
                        mode,
                        &stock,
                        model,
                        l6patch::BuildMode::Module,
                        patches,
                        &assignments,
                        at(Kind::Modules, sd_set.clone()),
                    )
                    .failed_in(Phase::Fixture)?;
                let digest = built.digest.clone();
                Some((Bundle::Built(built), digest))
            };
            Some(Sd {
                stock: nodes
                    .unpack(mode, &stock, at(Kind::Firmware, "stock".into()))
                    .failed_in(Phase::Fixture)?,
                loader,
                bundle,
            })
        }
    };
    let stock_firmware = fixture.patches.is_empty() && firmware_effects.is_empty();
    let (boot, package, report) = match (&sd, stock_firmware) {
        (Some(sd), _) => match &sd.loader {
            Loader::Browser(patched) => (
                Boot::Package,
                patched.package.clone(),
                Some(patched.report.clone()),
            ),
            Loader::Built(built) => (
                Boot::Package,
                nodes.built_package(built, model),
                Some(nodes.built_report(built).failed_in(Phase::Fixture)?),
            ),
        },
        (None, true) => (Boot::Package, stock.clone(), None),
        // The browser patcher builds what it supports, as the website does.
        // Other firmware patches are built with l6patch.
        (None, false)
            if firmware_effects.is_empty()
                && patch_core::Plan::new(
                    model,
                    patch_core::Delivery::Browser,
                    &fixture.patches,
                    &[],
                )
                .is_ok() =>
        {
            let patched = nodes
                .wasm_patch(
                    mode,
                    &stock,
                    &fixture.patches,
                    false,
                    at(Kind::Package, firmware_set.clone()),
                )
                .failed_in(Phase::Fixture)?;
            (
                Boot::Browser(patched.clone()),
                patched.package,
                Some(patched.report),
            )
        }
        (None, false) => {
            let built = nodes
                .l6patch(
                    mode,
                    &stock,
                    model,
                    l6patch::BuildMode::Firmware,
                    &fixture.patches,
                    &firmware_assignments,
                    at(Kind::Package, firmware_set.clone()),
                )
                .failed_in(Phase::Fixture)?;
            let report = nodes.built_report(&built).failed_in(Phase::Fixture)?;
            (
                Boot::Built(built.clone()),
                nodes.built_package(&built, model),
                Some(report),
            )
        }
    };
    // The firmware is named after the package it unpacks.
    let booted = match (&sd, &boot) {
        (Some(sd), _) => match sd.loader {
            Loader::Browser(_) => format!("loader.hosted.{firmware_set}"),
            Loader::Built(_) => format!("loader.{firmware_set}"),
        },
        (None, Boot::Package) => "stock".into(),
        (None, Boot::Browser(_) | Boot::Built(_)) => firmware_set.clone(),
    };
    let unpacked = nodes
        .unpack(mode, &package, at(Kind::Firmware, booted.clone()))
        .failed_in(Phase::Fixture)?;
    let (booted, firmware) = match (&boot, &report) {
        (Boot::Browser(_) | Boot::Built(_), Some(report)) => {
            // The case writes the report beside the unpacked files.
            nodes
                .booted(
                    mode,
                    &unpacked,
                    report,
                    at(Kind::Firmware, format!("{booted}.booted")),
                )
                .failed_in(Phase::Fixture)?
        }
        _ => (unpacked.input(), unpacked.files.clone()),
    };
    if mode == Mode::Build {
        let main = fs::read(unpacked.path.join("main_firmware.bin")).failed_in(Phase::Fixture)?;
        if l6fw::model_from_main(&main).failed_in(Phase::Fixture)? != model {
            return Err(failed(
                "fixture model differs from selected firmware".into(),
            ));
        }
    }
    let update_patches = scenario
        .as_ref()
        .and_then(|scenario| scenario.update_patches.get(&model).cloned())
        .unwrap_or_default();
    let update = if update_patches.is_empty() {
        None
    } else {
        let patched = nodes
            .wasm_patch(
                mode,
                &stock,
                &update_patches,
                false,
                at(
                    Kind::Package,
                    set((&update_patches, &BTreeMap::new()), (&[], &BTreeMap::new())),
                ),
            )
            .failed_in(Phase::Fixture)?;
        if mode == Mode::Build
            && nodes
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
            let main = unpacked
                .outputs
                .get("main_firmware.bin")
                .cloned()
                .unwrap_or_default();
            if main != expected.stock_main_sha256() {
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
                main,
            };
            let name = serde_json::to_value(update_fixture)
                .ok()
                .and_then(|name| name.as_str().map(str::to_owned))
                .unwrap_or_default();
            Some(
                nodes
                    .staged_update(
                        mode,
                        update_fixture,
                        &source,
                        &boot,
                        update.as_ref(),
                        at(Kind::Card, format!("update.{name}")),
                    )
                    .failed_in(Phase::Fixture)?,
            )
        }
    };
    let installed = match &scenario {
        Some(scenario) if crate::records::child_installs_patches(scenario) => {
            Some(installed(nodes, mode, &stock, model, fixture).failed_in(Phase::Fixture)?)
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
        booted,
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
    mode: Mode,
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
        let selection = set((&selected, &BTreeMap::new()), (&[], &BTreeMap::new()));
        let at = if loader {
            Address::artifact(Kind::Loader, model, format!("hosted.{selection}"))
        } else {
            Address::artifact(Kind::Package, model, selection)
        };
        Some(
            nodes
                .wasm_patch(mode, stock, &selected, loader, at)?
                .package
                .sha256,
        )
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

/// A selection as an address level: patches and effects in firmware, then
/// on the card; see [`patch_set`].
fn set(
    (firmware, firmware_effects): (&[String], &BTreeMap<String, String>),
    (sd, sd_effects): (&[String], &BTreeMap<String, String>),
) -> String {
    patch_set(
        firmware
            .iter()
            .map(|name| (Placement::Firmware, name.as_str()))
            .chain(sd.iter().map(|name| (Placement::Sd, name.as_str()))),
        firmware_effects
            .iter()
            .map(|(slot, effect)| (Placement::Firmware, slot.as_str(), effect.as_str()))
            .chain(
                sd_effects
                    .iter()
                    .map(|(slot, effect)| (Placement::Sd, slot.as_str(), effect.as_str())),
            ),
    )
}
