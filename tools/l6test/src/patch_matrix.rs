//! The generated `patches` suite.
//!
//! Valid patch placements, feature choices and effect slot assignments
//! come from the package catalog. Compiled and prebuilt delivery reuse the
//! same functional checks. Separate cases cover installation and update
//! workflows that need different fixtures.
//!
//! - **Placements:** each patch is absent, installed in firmware, or loaded
//!   from the SD card, wherever its package allows.
//! - **Effect assignments:** each stock effect slot keeps its stock effect or
//!   runs one of the declared replacement effects. A map is installed in the
//!   SD bundle or in firmware, wherever every effect package allows.
//! - **Valid:** the firmware set and the SD set each include their own
//!   dependencies, and no patch is in both. A combination that relies on
//!   the builder adding a dependency equals another combination that names
//!   it, so it is not generated twice.
//! - **Delivery:** besides `l6patch` firmware and engine-built SD modules,
//!   patches the browser patcher supports are installed by the engine and
//!   through a firmware update, and hosted SD modules are loaded as the
//!   website delivers them.

use crate::address::{Placement, patch_set};
use l6fw::Model;
use patch_core::catalog::{model_selections, package_name};
use patch_core::{
    EFFECT_REPLACEMENT_ROUTER_PACKAGE, PackageKind, PatchPackage, STOCK_EFFECT_SLOTS,
    patch_catalog, patch_package, resolve_patch_dependencies,
};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// Suite that runs every generated case: the full product of placements and
/// effect assignments.
pub const SUITE: &str = "patches";
/// Suite with a covering subset in which every pair of factor values (one
/// patch's placement, one slot's effect) appears in some case.
pub const PAIRWISE_SUITE: &str = "patches-pairwise";
/// Suite with each placement and each effect assignment once, with as few
/// other patches as its dependencies allow.
pub const SINGLE_SUITE: &str = "patches-single";
/// Suite the top of a stack runs: a 3-way covering subset of the
/// combinations, every effect assignment, every reviewed Patches screen, the
/// pairwise and heaviest prebuilt bundles, and every delivery case. See
/// `docs/development/testing.md#test-strategy`.
pub const STACK_SUITE: &str = "patches-stack";
/// Suite `deep` runs: everything in [`STACK_SUITE`] plus a covering subset
/// in which every [`DEEP_STRENGTH`] factor values some combination holds
/// appear together, for the combinations and for the prebuilt bundles. See
/// `docs/development/testing.md#test-strategy`.
pub const DEEP_SUITE: &str = "patches-deep";
/// How many factor values [`DEEP_SUITE`] covers together among the
/// combinations: one more than any failure found so far has needed.
const DEEP_STRENGTH: usize = 4;
/// How many factor values [`DEEP_SUITE`] covers together among the prebuilt
/// bundles. A bundle installs what some combination installs; booting it
/// adds the bundle's build path, which `l6patch prebuilt --check` also checks
/// byte for byte without a guest.
const DEEP_PREBUILT_STRENGTH: usize = 3;
/// Case and scenario-file prefix.
/// The level under a model that holds every generated case.
pub const MATRIX: &str = "matrix";

/// The level under [`MATRIX`] of a combination built from the website's
/// prebuilt modules.
pub const PREBUILT: &str = "prebuilt";

/// Whether case `id` is generated: `<model>.matrix.…`.
pub fn is_generated(id: &str) -> bool {
    id.split('.').nth(1) == Some(MATRIX)
}

/// Whether case `id` is a generated prebuilt combination:
/// `<model>.matrix.prebuilt.…`.
pub fn is_prebuilt(id: &str) -> bool {
    let mut levels = id.split('.').skip(1);
    levels.next() == Some(MATRIX) && levels.next() == Some(PREBUILT)
}

/// The suite's check order, from the repository root.
const SUITE_FILE: &str = "tests/emulator/patches.toml";
/// A patch's checks, from its directory.
const CHECKS_FILE: &str = "tests/emulator/checks.toml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SuiteFile {
    version: u32,
    check_order: Vec<String>,
}

/// What the suite checks when a patch is installed: a patch's
/// `tests/emulator/checks.toml`. Paths are from the repository root.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchChecks {
    version: u32,
    /// A fragment of steps that check the patch once the mixer is ready.
    check: Option<String>,
    /// Items the patch adds to the System menu, in order.
    #[serde(default)]
    system_items: Vec<String>,
    /// Steps that run one of the patch's System menu items and check the result.
    #[serde(default)]
    menu_action: Vec<MenuAction>,
    /// The check walks the System menu (menu-loader): it expects
    /// `stock_system_items`, then Patches and every installed patch's items,
    /// and runs every installed patch's menu actions.
    #[serde(default)]
    walks_menus: bool,
    #[serde(default)]
    stock_system_items: Vec<String>,
    /// The check runs whenever effect slots are reassigned (efx-loader) and
    /// checks each slot's effect.
    #[serde(default)]
    checks_effect_slots: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MenuAction {
    item: String,
    steps: String,
    /// Additional checks before selecting the item, when a patch is present.
    #[serde(default)]
    before_if_installed: Vec<ConditionalMenuCheck>,
    /// Checks after the item's main fragment.
    after: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConditionalMenuCheck {
    patch: String,
    steps: String,
}

/// Every patch's checks, in the order cases run them.
struct Checks {
    order: Vec<(String, PatchChecks)>,
}

impl Checks {
    fn load() -> Result<Self, String> {
        let root = l6max_host::paths::repository_root();
        let read = |path: &std::path::Path| {
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
        };
        let suite: SuiteFile = toml::from_str(&read(&root.join(SUITE_FILE))?)
            .map_err(|e| format!("{SUITE_FILE}: {e}"))?;
        if suite.version != 1 {
            return Err(format!("{SUITE_FILE}: unsupported version"));
        }
        let mut order = Vec::new();
        for name in &suite.check_order {
            let path = root.join("patches").join(name).join(CHECKS_FILE);
            let checks: PatchChecks =
                toml::from_str(&read(&path)?).map_err(|e| format!("{}: {e}", path.display()))?;
            if checks.version != 1 {
                return Err(format!("{}: unsupported version", path.display()));
            }
            for action in &checks.menu_action {
                let mut conditions = BTreeSet::new();
                for check in &action.before_if_installed {
                    if patch_package(&check.patch).is_none() || !conditions.insert(&check.patch) {
                        return Err(format!(
                            "{}: unknown or duplicate conditional patch {}",
                            path.display(),
                            check.patch
                        ));
                    }
                }
                for fragment in std::iter::once(&action.steps)
                    .chain(action.after.iter())
                    .chain(action.before_if_installed.iter().map(|check| &check.steps))
                {
                    let resolved = smoke_core::spec_path(std::path::Path::new(fragment))?;
                    let text = read(&resolved)?;
                    let _: smoke_core::Fragment = toml::from_str(&text)
                        .map_err(|error| format!("{}: {error}", resolved.display()))?;
                }
            }
            order.push((name.clone(), checks));
        }
        for package in patch_catalog() {
            let listed = suite.check_order.contains(&package.name);
            if root
                .join("patches")
                .join(&package.name)
                .join(CHECKS_FILE)
                .is_file()
                != listed
            {
                return Err(format!(
                    "{SUITE_FILE}: check_order must list exactly the patches with a {CHECKS_FILE}; {} differs",
                    package.name
                ));
            }
        }
        Ok(Self { order })
    }

    fn get(&self, patch: &str) -> Option<&PatchChecks> {
        self.order
            .iter()
            .find(|(name, _)| name == patch)
            .map(|(_, checks)| checks)
    }
}

/// One generated case.
pub struct GeneratedCase {
    pub id: String,
    pub model: &'static str,
    pub scenario: String,
    pub campaign: Vec<crate::catalog::CampaignMember>,
    /// The generated suites that run it; every case is in [`SUITE`].
    pub suites: Vec<&'static str>,
    /// Every package the case loads, with the packages they require.
    pub installs: BTreeSet<String>,
}

fn is_effect_package(package: &PatchPackage) -> bool {
    !package.effects.is_empty() || package.name == EFFECT_REPLACEMENT_ROUTER_PACKAGE
}

/// Patches a case can place, in package order, with their placements.
fn placeable(model: Model) -> Vec<(&'static PatchPackage, Vec<Placement>)> {
    patch_catalog()
        .iter()
        .filter(|package| package.kind == PackageKind::Patch && !is_effect_package(package))
        .filter_map(|package| {
            let mut placements = Vec::new();
            if package.firmware_models.contains(&model) {
                placements.push(Placement::Firmware);
            }
            if package.sd_card_models.contains(&model) {
                placements.push(Placement::Sd);
            }
            (!placements.is_empty()).then_some((package, placements))
        })
        .collect()
}

/// Every slot assignment, the first being all stock.
fn effect_assignments(model: Model) -> Vec<Vec<(&'static str, String)>> {
    let effects: Vec<String> = patch_catalog()
        .iter()
        .filter(|package| {
            package.sd_card_models.contains(&model) || package.firmware_models.contains(&model)
        })
        .flat_map(|package| package.effects.iter().map(|effect| effect.id.clone()))
        .collect();
    let mut assignments = vec![Vec::new()];
    if effects.is_empty() {
        return assignments;
    }
    for slot in STOCK_EFFECT_SLOTS {
        let mut next = Vec::new();
        for assignment in &assignments {
            next.push(assignment.clone());
            for effect in &effects {
                let mut extended = assignment.clone();
                extended.push((slot, effect.clone()));
                next.push(extended);
            }
        }
        assignments = next;
    }
    assignments
}

/// Packages an effect assignment adds to the SD build: the router and the
/// packages that provide the chosen effects.
fn effect_packages(assignment: &[(&str, String)]) -> BTreeSet<String> {
    let mut packages = BTreeSet::new();
    if assignment.is_empty() {
        return packages;
    }
    packages.insert(EFFECT_REPLACEMENT_ROUTER_PACKAGE.to_owned());
    for (_, effect) in assignment {
        if let Some(package) = patch_catalog().iter().find(|package| {
            package
                .effects
                .iter()
                .any(|candidate| &candidate.id == effect)
        }) {
            packages.insert(package.name.clone());
        }
    }
    packages
}

/// Where an effect assignment can be installed: wherever the router, the
/// selected effects and the packages they require all allow.
fn effect_placements(
    model: Model,
    assignment: &[(&str, String)],
) -> Result<Vec<Placement>, String> {
    let names = closure(&effect_packages(assignment).into_iter().collect::<Vec<_>>())?;
    let packages = names
        .iter()
        .map(|name| patch_package(name).ok_or(format!("unknown patch {name}")))
        .collect::<Result<Vec<_>, _>>()?;
    let mut placements = Vec::new();
    if packages.iter().all(|p| p.sd_card_models.contains(&model)) {
        placements.push(Placement::Sd);
    }
    if packages.iter().all(|p| p.firmware_models.contains(&model)) {
        placements.push(Placement::Firmware);
    }
    Ok(placements)
}

fn closure(names: &[String]) -> Result<BTreeSet<String>, String> {
    Ok(resolve_patch_dependencies(names)?.into_iter().collect())
}

fn in_package_order(names: &BTreeSet<String>) -> Vec<String> {
    let mut ordered: Vec<String> = names.iter().cloned().collect();
    ordered.sort_by_key(|name| patch_package(name).map_or(u32::MAX, |package| package.order));
    ordered
}

/// One combination of placements and effect slots.
#[derive(Debug)]
struct Combination {
    firmware: Vec<String>,
    sd: Vec<String>,
    effects: Vec<(&'static str, String)>,
    /// Where `effects` are installed; [`Placement::Sd`] without effects.
    effect_placement: Placement,
}

impl Combination {
    /// Effects in the SD bundle, which the Patch loader loads.
    fn sd_effects(&self) -> bool {
        !self.effects.is_empty() && self.effect_placement == Placement::Sd
    }
    /// Effects in the firmware, composed with knob-dialog into one unit.
    fn firmware_effects(&self) -> bool {
        !self.effects.is_empty() && self.effect_placement == Placement::Firmware
    }
    /// The effect assignment, with `.fw` after each effect installed in
    /// firmware: one factor value per slot and placement.
    fn effect_values(&self) -> Vec<(&'static str, String)> {
        let suffix = if self.firmware_effects() { ".fw" } else { "" };
        self.effects
            .iter()
            .map(|(slot, effect)| (*slot, format!("{effect}{suffix}")))
            .collect()
    }
    // Rate modes use different clock and heap budgets even after promotion.
    // Keep the older screenshot/heap assertions scoped to their original
    // patch combinations, independently of the catalog's release label.
    fn uses_legacy_checks(&self) -> bool {
        !self.installs("rate-44k1hz")
            && !self.firmware.iter().chain(&self.sd).any(|name| {
                patch_package(package_name(name)).is_some_and(|package| package.experimental)
            })
    }

    /// Every package the combination loads, with what they require.
    fn installed(&self) -> Result<BTreeSet<String>, String> {
        let mut names: Vec<String> = self
            .firmware
            .iter()
            .chain(&self.sd)
            .map(|name| package_name(name).to_owned())
            .collect();
        names.extend(effect_packages(&self.effects));
        closure(&names)
    }
    fn installs(&self, patch: &str) -> bool {
        self.firmware
            .iter()
            .chain(&self.sd)
            .any(|name| package_name(name) == patch)
    }
    /// The combination's case id: `<model>.matrix.<patch set>`.
    fn id(&self, model: &str) -> String {
        format!("{model}.{MATRIX}.{}", self.patch_set())
    }

    /// The patches in package order and the effects, as an address level.
    fn patch_set(&self) -> String {
        let mut placed: Vec<(Placement, &str)> = self
            .firmware
            .iter()
            .map(|name| (Placement::Firmware, name.as_str()))
            .chain(self.sd.iter().map(|name| (Placement::Sd, name.as_str())))
            .collect();
        placed.sort_by_key(|(_, name)| {
            patch_package(package_name(name)).map_or(u32::MAX, |p| p.order)
        });
        patch_set(
            placed,
            self.effects
                .iter()
                .map(|(slot, effect)| (self.effect_placement, *slot, effect.as_str())),
        )
    }
}

/// Every valid combination for a model, in a stable order.
fn combinations(model: Model) -> Result<Vec<Combination>, String> {
    let mut assignments = vec![(Vec::<String>::new(), Vec::<String>::new())];
    for (package, placements) in placeable(model) {
        let previous = assignments.clone();
        for selection in model_selections(package, model) {
            for placement in &placements {
                assignments.extend(previous.iter().map(|(firmware, sd)| {
                    let (mut firmware, mut sd) = (firmware.clone(), sd.clone());
                    match placement {
                        Placement::Firmware => firmware.push(selection.clone()),
                        Placement::Sd => sd.push(selection.clone()),
                    }
                    (firmware, sd)
                }));
            }
        }
    }
    let mut result = Vec::new();
    for (firmware, sd) in assignments {
        if closure(&firmware)? != firmware.iter().cloned().collect() {
            continue;
        }
        // SD patches and effects need the Patch loader, whose resident
        // limit leaves room for only some firmware selections.
        let fits_loader =
            firmware.is_empty() || patch_wasm::native_firmware_fits_loader(model, &firmware, &[])?;
        // This SD example imports both built-in APIs rather than shipping them.
        if sd.iter().any(|p| p == "config-example")
            && !["config-loader", "menu-loader"]
                .iter()
                .all(|p| firmware.iter().any(|name| name == p))
        {
            continue;
        }
        for effects in effect_assignments(model) {
            if firmware.is_empty() && sd.is_empty() && effects.is_empty() {
                continue;
            }
            let added = effect_packages(&effects);
            let placements = if effects.is_empty() {
                vec![Placement::Sd]
            } else {
                effect_placements(model, &effects)?
            };
            for placement in placements {
                // The effect packages join the SD set or the firmware set,
                // which must still name every package it needs and share
                // none with the other.
                let (mut fw_requested, mut sd_requested) = (firmware.clone(), sd.clone());
                match placement {
                    Placement::Sd => sd_requested.extend(added.iter().cloned()),
                    Placement::Firmware => fw_requested.extend(added.iter().cloned()),
                }
                let fw_closure = closure(&fw_requested)?;
                let sd_closure = closure(&sd_requested)?;
                let fw_named: BTreeSet<String> = fw_requested.iter().cloned().collect();
                let sd_named: BTreeSet<String> = sd_requested.iter().cloned().collect();
                if fw_closure != fw_named
                    || sd_closure != sd_named
                    || sd_closure.iter().any(|name| {
                        fw_closure
                            .iter()
                            .any(|fw| package_name(fw) == package_name(name))
                    })
                {
                    continue;
                }
                // The Patch loader runs for SD patches and SD effects, and
                // what firmware installs, an effect unit included, must fit
                // beside it.
                let firmware_effects = placement == Placement::Firmware && !effects.is_empty();
                let needs_loader = !sd.is_empty() || (!effects.is_empty() && !firmware_effects);
                let fits = if !needs_loader {
                    true
                } else if firmware_effects {
                    let effects = effects
                        .iter()
                        .map(|(slot, effect)| ((*slot).to_owned(), effect.clone()))
                        .collect::<Vec<_>>();
                    patch_wasm::native_firmware_fits_loader(model, &firmware, &effects)?
                } else {
                    fits_loader
                };
                if !fits {
                    continue;
                }
                result.push(Combination {
                    firmware: firmware.clone(),
                    sd: sd.clone(),
                    effects: effects.clone(),
                    effect_placement: placement,
                });
            }
        }
    }
    Ok(result)
}

fn quoted_list(names: &[String]) -> String {
    let items: Vec<String> = names.iter().map(|name| format!("{name:?}")).collect();
    format!("[{}]", items.join(", "))
}

fn step(text: &mut String, body: &str) {
    text.push_str("\n[[step]]\n");
    text.push_str(body.trim());
    text.push('\n');
}

fn press(text: &mut String, control: &str, times: usize) {
    for _ in 0..times {
        step(text, &format!("action = \"press\"\ncontrol = {control:?}"));
    }
}

fn delay(text: &mut String, guest_ms: u32) {
    step(text, &format!("action = \"delay\"\nguest_ms = {guest_ms}"));
}

/// L6max must finish rendering the recorder before patch inputs can work.
/// L6 has no display, so its other delivery paths retain their startup wait.
fn startup_readiness(text: &mut String, model: Model) {
    let path = if model == Model::L6max {
        "tests/emulator/fragments/patch-matrix-l6max-home.toml"
    } else {
        "tests/emulator/fragments/patch-matrix-l6-startup.toml"
    };
    include(text, path);
}

/// Patches rows and System items menu-loader shows for a combination.
fn menu_rows(
    combination: &Combination,
    checks: &Checks,
    stock_system_items: &[String],
) -> Result<(Vec<String>, Vec<String>), String> {
    let mut rows = Vec::new();
    // A case with SD modules runs the Patch loader, installed in firmware
    // before every other patch.
    if !combination.sd.is_empty() || combination.sd_effects() {
        let loader = patch_package("patch-loader").ok_or("unknown patch patch-loader")?;
        rows.push(format!("{} {}", loader.name, loader.version));
    }
    let mut items = stock_system_items.to_vec();
    items.push("Patches".into());
    let mut sd_members = combination.sd.clone();
    let mut firmware_members = combination.firmware.clone();
    // A firmware effect unit holds knob-dialog, the router and the effects,
    // placed where its first member would be; menu-loader lists its records
    // together, in placement order.
    let mut effect_unit = BTreeSet::new();
    if combination.sd_effects() {
        sd_members.extend(effect_packages(&combination.effects));
    } else if combination.firmware_effects() {
        effect_unit = closure(
            &effect_packages(&combination.effects)
                .into_iter()
                .collect::<Vec<_>>(),
        )?;
        firmware_members.extend(effect_unit.iter().cloned());
    }
    let sd_members = in_package_order(&sd_members.into_iter().collect());
    let firmware_rows = {
        let ordered = in_package_order(&firmware_members.into_iter().collect());
        let mut rows = Vec::new();
        for name in &ordered {
            if !effect_unit.contains(package_name(name)) {
                rows.push(name.clone());
            } else if !rows
                .iter()
                .any(|row| effect_unit.contains(package_name(row)))
            {
                rows.extend(in_package_order(&effect_unit));
            }
        }
        rows
    };
    for (names, suffix, ordered) in [
        (&combination.firmware, "", &firmware_rows),
        (&sd_members, " (SD)", &sd_members),
    ] {
        for name in ordered {
            let package =
                patch_package(package_name(name)).ok_or(format!("unknown patch {name}"))?;
            rows.push(format!("{} {}{suffix}", package.name, package.version));
        }
        for name in in_package_order(&names.iter().cloned().collect()) {
            if let Some(patch) = checks.get(package_name(&name)) {
                items.extend(patch.system_items.iter().cloned());
            }
            if name == "rate-44k1hz+selectable-native" {
                items.push("Sample Rate".into());
            }
        }
    }
    Ok((rows, items))
}

/// menu-loader's reviewed display images, from the repository root.
const MENU_REFERENCES: &str = "patches/menu-loader/tests/emulator/references";
/// Rows of a menu the display shows at once.
const VISIBLE_ROWS: usize = 3;

/// The reviewed image of System > Patches as it opens, named after the rows
/// it shows (`patch-loader-1.0.0__knob-dialog-1.0.0-sd.png`) and, when the
/// list is longer than the display, how many rows the scroll bar spans
/// (`…__of-4.png`).
fn patches_screen_reference(rows: &[String]) -> String {
    let mut name = rows
        .iter()
        .take(VISIBLE_ROWS)
        .map(|row| row.to_lowercase().replace(" (sd)", "-sd").replace(' ', "-"))
        .collect::<Vec<_>>()
        .join("__");
    if rows.len() > VISIBLE_ROWS {
        name.push_str(&format!("__of-{}", rows.len()));
    }
    format!("{MENU_REFERENCES}/patches-suite/{name}.png")
}

fn include(text: &mut String, path: &str) {
    step(text, &format!("action = \"include\"\npath = {path:?}"));
}

/// The steps that check every patch a combination installs, in check order.
fn checks(text: &mut String, combination: &Combination, all: &Checks) -> Result<(), String> {
    checks_for(text, combination, all, false)
}

fn checks_for(
    text: &mut String,
    combination: &Combination,
    all: &Checks,
    prebuilt: bool,
) -> Result<(), String> {
    let hookless_example = !combination.sd.is_empty()
        && combination.sd.iter().all(|p| p == "config-example")
        && !combination.sd_effects();
    if (prebuilt || hookless_example) && (!combination.sd.is_empty() || combination.sd_effects()) {
        step(text, "action = \"wait\"\nuntil = \"sd-patch-loaded\"");
    } else if !combination.sd.is_empty() {
        include(text, "tests/emulator/fragments/sd-module-loaded.toml");
    }
    // The legacy menu walk ends in the System menu. A check after it starts
    // from the recorder home screen, so it leaves the menu first.
    let mut in_system_menu = false;
    for (name, patch) in &all.order {
        let active = if patch.checks_effect_slots {
            !combination.effects.is_empty()
        } else {
            combination.installs(name)
        };
        if !active {
            continue;
        }
        if in_system_menu {
            press(text, "recorder-function-1", 1);
            step(text, "action = \"expect-display-after-press\"");
            press(text, "recorder.menu", 1);
            step(text, "action = \"expect-display-after-press\"");
            include(
                text,
                "tests/emulator/fragments/patch-matrix-l6max-home.toml",
            );
            in_system_menu = false;
        }
        // The legacy effect-only headroom assertion is not a product limit:
        // valid feature-heavy combinations can use more of the same heap.
        if let Some(path) = &patch.check
            && !(patch.checks_effect_slots && (prebuilt || !combination.uses_legacy_checks()))
        {
            include(text, path);
        }
        if patch.checks_effect_slots {
            effect_slot_checks(text, combination);
        }
        if patch.walks_menus {
            if prebuilt || !combination.uses_legacy_checks() {
                let plan = menu_plan(combination, all, &patch.stock_system_items)?;
                let looper = combination.installs("looper");
                let menu_open = if looper {
                    "patches/looper/tests/emulator/fragments/patch-matrix-menu-open.toml"
                } else {
                    "tests/emulator/fragments/patch-matrix-menu-open.toml"
                };
                include(text, menu_open);
                step(text, "action = \"capture-menu\"\nmenu = \"system\"");
                step(
                    text,
                    &format!(
                        "action = \"expect-menu-items\"\nitems = {}\nordered_prefix = {}",
                        quoted_list(&plan.items),
                        patch.stock_system_items.len() + 1,
                    ),
                );
                let rate = plan.items.iter().any(|item| item == "Sample Rate");
                if !plan.actions.is_empty() || rate {
                    select_menu_item(text, "main", "System");
                    let system_screen = if looper {
                        "patches/looper/tests/emulator/references/main-system.png"
                    } else {
                        "tests/smoke/images/l6max-patch-menu/main-system.png"
                    };
                    step(
                        text,
                        &format!(
                            "action = \"expect-display-image\"\nimage = {system_screen:?}\nguest_timeout_ms = 30000\nwall_timeout_s = 300",
                        ),
                    );
                    press(text, "recorder.confirm", 1);
                    step(text, "action = \"expect-display-after-press\"");
                    menu_actions(text, &plan, false);
                    if rate {
                        select_menu_item(text, "system", "Sample Rate");
                        press(text, "recorder.confirm", 1);
                        step(text, "action = \"expect-display-after-press\"");
                        include(
                            text,
                            "patches/rate-44k1hz/tests/emulator/fragments/confirm-rate-restart.toml",
                        );
                        // Cancel without saving, then return from the rate
                        // submenu before exiting the rest of the menu.
                        for _ in 0..2 {
                            press(text, "recorder.menu", 1);
                            step(text, "action = \"expect-display-after-press\"");
                        }
                    }
                    press(text, "recorder-function-1", 1);
                    step(text, "action = \"expect-display-after-press\"");
                }
                press(text, "recorder.menu", 1);
                step(text, "action = \"expect-display-after-press\"");
            } else {
                menu_checks(text, combination, all, &patch.stock_system_items)?;
                in_system_menu = true;
            }
        }
    }
    if !prebuilt {
        rate_check(text, combination);
    }
    Ok(())
}

fn rate_check(text: &mut String, combination: &Combination) {
    let fragment = if combination
        .firmware
        .iter()
        .any(|p| p == "rate-44k1hz+usb-host")
    {
        Some("patches/rate-44k1hz/tests/emulator/fragments/clock-ready.toml")
    } else if combination.firmware.iter().any(|p| p == "rate-44k1hz") {
        Some("patches/rate-44k1hz/tests/emulator/fragments/native-clock.toml")
    } else {
        None
    };
    if let Some(fragment) = fragment {
        include(text, fragment);
    }
}

/// Expected state for one physical stock slot after selecting EFX mode.
#[derive(Debug, PartialEq, Eq)]
struct EffectSlotPlan<'a> {
    slot_index: usize,
    expected_effect_type: usize,
    expected_processor_type: usize,
    effect: Option<&'a str>,
    require_output: bool,
}

fn effect_slot_plan(combination: &Combination) -> Vec<EffectSlotPlan<'_>> {
    STOCK_EFFECT_SLOTS
        .iter()
        .enumerate()
        .map(|(index, slot)| {
            let effect = combination
                .effects
                .iter()
                .find(|(assigned, _)| assigned == slot)
                .map(|(_, effect)| effect.as_str());
            EffectSlotPlan {
                slot_index: index,
                expected_effect_type: index + 1,
                expected_processor_type: if effect.is_some() { index + 1 } else { 0 },
                effect,
                require_output: effect.is_some(),
            }
        })
        .collect()
}

/// Each stock effect slot, in EFX mode, runs its assigned effect with output,
/// or its stock effect.
fn effect_slot_checks(text: &mut String, combination: &Combination) {
    step(text, "action = \"select-mode\"\nmode = \"efx\"");
    for slot in effect_slot_plan(combination) {
        if slot.slot_index > 0 {
            press(text, "efx-select", 1);
        }
        let fragment = if slot.effect.is_some() {
            "tests/emulator/fragments/patch-matrix-effect-replacement.toml"
        } else {
            "tests/emulator/fragments/patch-matrix-effect-stock.toml"
        };
        let effect = slot
            .effect
            .map(|name| format!(", effect = {name:?}"))
            .unwrap_or_default();
        step(
            text,
            &format!(
                "action = \"include\"\npath = {fragment:?}\neffect_slot = {{ effect_type = {}, processor_type = {}{effect} }}",
                slot.expected_effect_type, slot.expected_processor_type
            ),
        );
    }
    step(text, "action = \"select-mode\"\nmode = \"level\"");
}

/// The menu items and ordered patch-specific actions for a combination.
#[derive(Debug, PartialEq, Eq)]
struct MenuPlan<'a> {
    rows: Vec<String>,
    items: Vec<String>,
    actions: Vec<MenuActionPlan<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
struct MenuActionPlan<'a> {
    index: usize,
    title: &'a str,
    steps: &'a str,
    before: Vec<&'a str>,
    after: Option<&'a str>,
}

fn menu_plan<'a>(
    combination: &Combination,
    all: &'a Checks,
    stock_system_items: &[String],
) -> Result<MenuPlan<'a>, String> {
    let (rows, items) = menu_rows(combination, all, stock_system_items)?;
    if !items.iter().any(|item| item == "Patches") {
        return Err("System menu has no Patches".into());
    }
    let mut actions = Vec::new();
    for (name, patch) in &all.order {
        if !combination.installs(name) {
            continue;
        }
        for action in &patch.menu_action {
            let index = items
                .iter()
                .position(|item| *item == action.item)
                .ok_or(format!("System menu has no {}", action.item))?;
            actions.push(MenuActionPlan {
                index,
                title: &action.item,
                steps: &action.steps,
                before: action
                    .before_if_installed
                    .iter()
                    .filter(|check| combination.installs(&check.patch))
                    .map(|check| check.steps.as_str())
                    .collect(),
                after: action.after.as_deref(),
            });
        }
    }
    // Match the previous tuple sort, including its fragment-path tiebreaker.
    actions.sort_by(|a, b| (a.index, a.steps).cmp(&(b.index, b.steps)));
    Ok(MenuPlan {
        rows,
        items,
        actions,
    })
}

/// Open the System menu, expect its items and Patches rows, and run every
/// installed patch's menu action in menu order.
fn menu_checks(
    text: &mut String,
    combination: &Combination,
    all: &Checks,
    stock_system_items: &[String],
) -> Result<(), String> {
    let plan = menu_plan(combination, all, stock_system_items)?;
    let rows = &plan.rows;
    let items = &plan.items;
    // Open the menu from a reviewed, settled recorder screen.
    include(text, "tests/emulator/fragments/patch-matrix-menu-open.toml");
    step(text, "action = \"capture-menu\"\nmenu = \"system\"");
    step(
        text,
        &format!(
            "action = \"expect-menu-items\"\nitems = {}",
            quoted_list(&items)
        ),
    );
    step(
        text,
        "action = \"capture-menu\"\nmenu = \"system\"\npath = [\"Patches\"]",
    );
    step(
        text,
        &format!(
            "action = \"expect-menu-items\"\nitems = {}",
            quoted_list(&rows)
        ),
    );
    include(
        text,
        "tests/emulator/fragments/patch-matrix-system-enter.toml",
    );
    step(
        text,
        &format!(
            "action = \"expect-display-image\"\nimage = \"tests/smoke/images/l6max-patch-menu/system-first-{}.png\"\nguest_timeout_ms = 30000\nwall_timeout_s = 300",
            items.len()
        ),
    );
    // Open System > Patches and compare its rows as drawn; back in System
    // the cursor stays on Patches.
    select_menu_item(text, "system", "Patches");
    step(
        text,
        &format!(
            "action = \"expect-display-image\"\nimage = \"tests/smoke/images/l6max-patch-menu/system-patches-{}.png\"\nguest_timeout_ms = 30000\nwall_timeout_s = 300",
            items.len()
        ),
    );
    press(text, "recorder-function-4", 1);
    step(
        text,
        &format!(
            "action = \"expect-display-image\"\nimage = {:?}",
            patches_screen_reference(&rows)
        ),
    );
    press(text, "recorder-function-1", 1);
    step(
        text,
        &format!(
            "action = \"expect-display-image\"\nimage = \"tests/smoke/images/l6max-patch-menu/system-patches-{}.png\"\nguest_timeout_ms = 30000\nwall_timeout_s = 300",
            items.len()
        ),
    );
    menu_actions(text, &plan, true);
    Ok(())
}

fn select_menu_item(text: &mut String, menu: &str, title: &str) {
    step(
        text,
        &format!(
            "action = \"select-menu-item\"\nmenu = {menu:?}\ntitle = {title:?}\nguest_timeout_ms = 10000\nwall_timeout_s = 90"
        ),
    );
}

fn menu_actions(text: &mut String, plan: &MenuPlan<'_>, legacy_screens: bool) {
    for action in &plan.actions {
        select_menu_item(text, "system", action.title);
        delay(text, 500);
        if legacy_screens {
            for fragment in &action.before {
                include(text, fragment);
            }
        }
        press(text, "recorder-function-4", 1);
        include(text, action.steps);
        if let Some(fragment) = action.after {
            include(text, fragment);
        }
    }
}

fn header(text: &mut String, model: &str, state: &str, card: bool) {
    let _ = writeln!(text, "# Generated by l6test for the `{SUITE}` suite.");
    let _ = writeln!(
        text,
        "version = 1\nmodels = [{model:?}]\nbackends = [\"headless\"]\nstate = {state:?}"
    );
    // The empty card is the default.
    if !card {
        text.push_str("card = \"none\"\n");
    }
}

fn combination_case(
    model: Model,
    combination: &Combination,
    all: &Checks,
) -> Result<GeneratedCase, String> {
    let name = model.name();
    let id = combination.id(name);
    for patch in combination.firmware.iter().chain(&combination.sd) {
        if all.get(package_name(patch)).is_none() {
            return Err(format!(
                "patch {patch} has no patches/{patch}/{CHECKS_FILE} for the `{SUITE}` suite"
            ));
        }
    }
    let mut text = String::new();
    let state = if model == Model::L6max {
        "patch-matrix"
    } else {
        "setup-complete"
    };
    header(&mut text, name, state, true);
    if !combination.firmware.is_empty() {
        let _ = writeln!(text, "patches = {}", quoted_list(&combination.firmware));
    }
    if !combination.sd.is_empty() || combination.sd_effects() {
        let _ = writeln!(text, "sd_patches = {}", quoted_list(&combination.sd));
    }
    if !combination.effects.is_empty() {
        let slots: Vec<String> = combination
            .effects
            .iter()
            .map(|(slot, effect)| format!("{slot} = {effect:?}"))
            .collect();
        if combination.sd_effects() {
            text.push_str("sd_bundle_mode = \"composed-module\"\n");
        }
        let _ = writeln!(text, "effect_replacements = {{ {} }}", slots.join(", "));
        if combination.firmware_effects() {
            text.push_str("effect_placement = \"firmware\"\n");
        }
        text.push_str(
            "\n[[audio_input]]\nchannel = 1\nloop-tone = { hz = 440.0, seconds = 1.0, amplitude = 0.1 }\n",
        );
        step(
            &mut text,
            "action = \"audio-input-transport\"\ncommand = \"play\"",
        );
    }
    include(
        &mut text,
        "tests/emulator/fragments/patch-matrix-mixer-ready.toml",
    );
    // The L6 SD loader has its own completion signal in `checks`. L6max
    // also needs its rendered recorder screen before patch input checks.
    if model == Model::L6max || combination.sd.is_empty() {
        startup_readiness(&mut text, model);
    }
    checks(&mut text, combination, all)?;
    Ok(GeneratedCase {
        id,
        model: name,
        scenario: text,
        campaign: Vec::new(),
        suites: vec![SUITE],
        installs: combination.installed()?,
    })
}

/// One case per patch and delivery method the browser patcher and the
/// website offer.
fn delivery_cases(model: Model, all: &Checks) -> Result<Vec<GeneratedCase>, String> {
    let name = model.name();
    let mut cases = Vec::new();
    for package in patch_catalog()
        .iter()
        .filter(|p| p.kind == PackageKind::Patch && !p.experimental)
    {
        let patch = package.name.as_str();
        let closure = in_package_order(&closure(&[package.name.clone()])?);
        let combination = Combination {
            firmware: closure.clone(),
            sd: Vec::new(),
            effects: Vec::new(),
            effect_placement: Placement::Sd,
        };
        if !package.wasm_dependency_only && package.wasm_models.contains(&model) {
            // Installed by the engine on a device running the stock firmware.
            let id = format!("{name}.{MATRIX}.installed.{patch}");
            let mut text = String::new();
            header(
                &mut text,
                name,
                if model == Model::L6max {
                    "patch-matrix"
                } else {
                    "setup-complete"
                },
                true,
            );
            let _ = writeln!(text, "installed_patches = {}", quoted_list(&closure));
            include(
                &mut text,
                "tests/emulator/fragments/patch-matrix-mixer-ready.toml",
            );
            startup_readiness(&mut text, model);
            checks(&mut text, &combination, all)?;
            cases.push(GeneratedCase {
                id,
                model: name,
                scenario: text,
                campaign: Vec::new(),
                suites: vec![SUITE, PAIRWISE_SUITE, SINGLE_SUITE, STACK_SUITE, DEEP_SUITE],
                installs: combination.installed()?,
            });
            // Installed by a firmware update built with the browser patcher.
            let id = format!("{name}.{MATRIX}.update.{patch}");
            let mut text = String::new();
            let _ = writeln!(text, "# Generated by l6test for the `{SUITE}` suite.");
            let _ = writeln!(
                text,
                "version = 1\nmodels = [{name:?}]\nbackends = [\"headless\"]\nstate = \"none\"\ncard = \"none\"\nupdate_patches = {{ {name} = {} }}",
                quoted_list(&closure)
            );
            let mut campaign = Vec::new();
            if model == Model::L6max
                && matches!(
                    patch,
                    "midi-sync"
                        | "knob-dialog"
                        | "din-mixer-control"
                        | "rate-44k1hz"
                        | "midi-recorder"
                )
            {
                let (scenario, name, path) = match patch {
                    "midi-sync" => (
                        include_str!(
                            "../../../tests/emulator/cases/l6max/boot/update-patched-midi.toml"
                        ),
                        "patched-midi-install",
                        "tests/emulator/cases/l6max/boot/update-patched-midi.toml",
                    ),
                    "knob-dialog" => (
                        include_str!(
                            "../../../tests/emulator/cases/l6max/boot/update-patched-knob.toml"
                        ),
                        "patched-knob-install",
                        "tests/emulator/cases/l6max/boot/update-patched-knob.toml",
                    ),
                    "din-mixer-control" => (
                        include_str!(
                            "../../../tests/emulator/scenarios/l6max-update-patched-din.toml"
                        ),
                        "patched-din-install",
                        "tests/emulator/scenarios/l6max-update-patched-din.toml",
                    ),
                    "rate-44k1hz" => (
                        include_str!(
                            "../../../patches/rate-44k1hz/tests/emulator/scenarios/l6max-update-rate-44k1hz.toml"
                        ),
                        "patched-rate-install",
                        "patches/rate-44k1hz/tests/emulator/scenarios/l6max-update-rate-44k1hz.toml",
                    ),
                    "midi-recorder" => (
                        include_str!(
                            "../../../tests/emulator/scenarios/l6max-update-patched-midi-recorder.toml"
                        ),
                        "patched-midi-recorder-install",
                        "tests/emulator/scenarios/l6max-update-patched-midi-recorder.toml",
                    ),
                    _ => unreachable!(),
                };
                text = scenario.to_owned();
                campaign = vec![
                    crate::catalog::CampaignMember {
                        name: "stock-checksum-rejection".into(),
                        model,
                        scenario: "tests/emulator/cases/l6max/boot/update-stock-bad-checksum.toml"
                            .into(),
                        fingerprint: String::new(),
                    },
                    crate::catalog::CampaignMember {
                        name: name.into(),
                        model,
                        scenario: path.into(),
                        fingerprint: String::new(),
                    },
                ];
            } else if model == Model::L6 && patch == "rate-44k1hz" {
                text = include_str!(
                    "../../../patches/rate-44k1hz/tests/emulator/scenarios/l6-update-rate-44k1hz.toml"
                ).into();
            } else if model == Model::L6 && patch == "midi-sync" {
                text.push_str("update_fixture = \"l6-patched-midi\"\nupdate_goal = \"install\"\n");
                include(&mut text, "tests/emulator/fragments/l6-update-install.toml");
                step(
                    &mut text,
                    "action = \"lifecycle-start\"\nprofile = \"verify\"",
                );
                step(
                    &mut text,
                    "action = \"delay\"\nguest_ms = 5000\nguest_timeout_ms = 120000\nwall_timeout_s = 180",
                );
                step(
                    &mut text,
                    "action = \"include\"\npath = \"patches/midi-sync/tests/emulator/fragments/l6-hook-probe.toml\"\ninclude_guest_timeout_ms = 120000\ninclude_wall_timeout_s = 300",
                );
                step(&mut text, "action = \"lifecycle-stop\"");
            } else if model == Model::L6 && patch == "midi-recorder" {
                text.push_str(
                    "update_fixture = \"l6-patched-midi-recorder\"\nupdate_goal = \"install\"\n",
                );
                include(&mut text, "tests/emulator/fragments/l6-update-install.toml");
                step(
                    &mut text,
                    "action = \"lifecycle-start\"\nprofile = \"verify\"",
                );
                step(
                    &mut text,
                    "action = \"wait\"\nuntil = \"boot-ready\"\nguest_timeout_ms = 120000\nwall_timeout_s = 300",
                );
                step(&mut text, "action = \"lifecycle-stop\"");
            } else {
                return Err(format!(
                    "no managed update campaign for {name} patch {patch}"
                ));
            }
            cases.push(GeneratedCase {
                id,
                model: name,
                scenario: text,
                campaign,
                suites: vec![SUITE, PAIRWISE_SUITE, SINGLE_SUITE, STACK_SUITE, DEEP_SUITE],
                installs: combination.installed()?,
            });
        }
        if package.website_sd_models.contains(&model) {
            // The hosted module on the card, with the loader the engine installs.
            let id = format!("{name}.{MATRIX}.hosted.{patch}");
            let mut text = String::new();
            header(
                &mut text,
                name,
                if model == Model::L6max {
                    "patch-matrix"
                } else {
                    "setup-complete"
                },
                true,
            );
            let _ = writeln!(text, "installed_sd_patches = [{patch:?}]");
            include(
                &mut text,
                "tests/emulator/fragments/patch-matrix-mixer-ready.toml",
            );
            startup_readiness(&mut text, model);
            let hosted = Combination {
                firmware: Vec::new(),
                sd: Vec::new(),
                effects: Vec::new(),
                effect_placement: Placement::Sd,
            };
            // The hosted module is not an engine-built SD bundle, so the
            // loader-state check does not apply; the patch checks do.
            let installed = Combination {
                firmware: vec![package.name.clone()],
                ..hosted
            };
            checks(&mut text, &installed, all)?;
            cases.push(GeneratedCase {
                id,
                model: name,
                scenario: text,
                campaign: Vec::new(),
                suites: vec![SUITE, PAIRWISE_SUITE, SINGLE_SUITE, STACK_SUITE, DEEP_SUITE],
                installs: installed.installed()?,
            });
        }
    }
    Ok(cases)
}

/// A combination as one value per factor: each placeable patch's placement
/// (`-`, `fw` or `sd`), then each stock slot's effect (`-` for stock).
fn factor_values(model: Model, combination: &Combination) -> Vec<String> {
    let mut values = Vec::new();
    for (package, _) in placeable(model) {
        let name = &package.name;
        values.push(
            combination
                .firmware
                .iter()
                .find(|p| package_name(p) == name)
                .map(|selection| format!("{selection}.fw"))
                .or_else(|| {
                    combination
                        .sd
                        .iter()
                        .find(|p| package_name(p) == name)
                        .map(|selection| format!("{selection}.sd"))
                })
                .unwrap_or_else(|| "-".into()),
        );
    }
    let effects = combination.effect_values();
    for slot in STOCK_EFFECT_SLOTS {
        values.push(
            effects
                .iter()
                .find(|(assigned, _)| *assigned == slot)
                .map_or("-".into(), |(_, effect)| effect.clone()),
        );
    }
    values
}

/// The factor-value tuples of `strength` factors (and every single value) a
/// combination covers.
fn tuples(values: &[String], strength: usize) -> Vec<Vec<(usize, &str)>> {
    let mut out: Vec<Vec<(usize, &str)>> = values
        .iter()
        .enumerate()
        .map(|(i, v)| vec![(i, v.as_str())])
        .collect();
    if strength >= 2 {
        for i in 0..values.len() {
            for j in i + 1..values.len() {
                out.push(vec![(i, values[i].as_str()), (j, values[j].as_str())]);
            }
        }
    }
    out
}

/// Indices of a subset of `combinations` that covers every tuple some valid
/// combination covers, chosen greedily (most new tuples first, earliest on a
/// tie), so the subset is stable.
fn covering(combinations: &[Vec<String>], strength: usize) -> BTreeSet<usize> {
    let mut ids: std::collections::HashMap<Vec<(usize, &str)>, u32> = Default::default();
    let sets = combinations
        .iter()
        .map(|values| {
            tuples(values, strength)
                .into_iter()
                .map(|tuple| {
                    let next = ids.len() as u32;
                    *ids.entry(tuple).or_insert(next)
                })
                .collect()
        })
        .collect::<Vec<Vec<u32>>>();
    greedy_cover(&sets, ids.len())
}

/// Greedy set cover over sets of element ids below `elements`: the set with
/// the most uncovered elements first, the earliest on a tie. Evaluation is
/// lazy, since a set's gain only falls as others are chosen, which picks the
/// same sets as re-evaluating every set each round.
fn greedy_cover(sets: &[Vec<u32>], elements: usize) -> BTreeSet<usize> {
    use std::{cmp::Reverse, collections::BinaryHeap};
    let mut covered = vec![false; elements];
    let gain = |index: usize, covered: &[bool]| {
        sets[index]
            .iter()
            .filter(|id| !covered[**id as usize])
            .count()
    };
    let mut heap: BinaryHeap<(usize, Reverse<usize>)> = (0..sets.len())
        .map(|index| (gain(index, &covered), Reverse(index)))
        .collect();
    let mut chosen = BTreeSet::new();
    while let Some((bound, Reverse(index))) = heap.pop() {
        if bound == 0 {
            break;
        }
        let now = gain(index, &covered);
        if now == bound {
            for id in &sets[index] {
                covered[*id as usize] = true;
            }
            chosen.insert(index);
        } else if now > 0 {
            heap.push((now, Reverse(index)));
        }
    }
    chosen
}

/// For each factor value other than absent or stock, the earliest
/// combination holding it with the fewest other such values.
fn singles(combinations: &[Vec<String>]) -> BTreeSet<usize> {
    let mut chosen = BTreeSet::new();
    let set = |values: &Vec<String>| values.iter().filter(|v| *v != "-").count();
    let factors = combinations.first().map_or(0, Vec::len);
    for factor in 0..factors {
        let mut seen: Vec<&str> = Vec::new();
        for values in combinations {
            let value = values[factor].as_str();
            if value == "-" || seen.contains(&value) {
                continue;
            }
            seen.push(value);
            let best = combinations
                .iter()
                .enumerate()
                .filter(|(_, other)| other[factor] == value)
                .min_by_key(|(index, other)| (set(other), *index))
                .map(|(index, _)| index);
            chosen.extend(best);
        }
    }
    chosen
}

/// Profile the effective website selection, including separate hosted SD
/// modules and the effect bundle, not the matrix's composed test module.
fn prebuilt_cases(model: Model, all: &Checks) -> Result<Vec<GeneratedCase>, String> {
    prebuilt_cases_with_factors(model, all).map(|(cases, _)| cases)
}

/// [`prebuilt_cases`], with each case's [`factor_values`].
fn prebuilt_cases_with_factors(
    model: Model,
    all: &Checks,
) -> Result<(Vec<GeneratedCase>, Vec<Vec<String>>), String> {
    use patch_core::plan::{Delivery, Plan};

    let mut assignments = vec![(Vec::<String>::new(), Vec::<String>::new())];
    for package in patch_catalog()
        .iter()
        .filter(|p| (p.visible_on_website() || p.emulator_gui) && p.kind == PackageKind::Patch)
    {
        let previous = assignments.clone();
        if !package.wasm_dependency_only && package.wasm_models.contains(&model) {
            for selection in model_selections(package, model) {
                assignments.extend(previous.iter().map(|(firmware, sd)| {
                    let mut firmware = firmware.clone();
                    firmware.push(selection.clone());
                    (firmware, sd.clone())
                }));
            }
        }
        if package.website_sd_models.contains(&model) || package.emulator_sd_models.contains(&model)
        {
            assignments.extend(previous.iter().map(|(firmware, sd)| {
                let mut sd = sd.clone();
                sd.push(package.name.clone());
                (firmware.clone(), sd)
            }));
        }
    }
    let mut fits_loader = std::collections::BTreeMap::new();
    let mut cases = Vec::new();
    let mut factors = Vec::new();
    let mut weights = Vec::new();
    for effects in effect_assignments(model) {
        let bundled = closure(&effect_packages(&effects).into_iter().collect::<Vec<_>>())?;
        for (firmware, sd) in &assignments {
            if firmware.iter().any(|p| bundled.contains(package_name(p)))
                || sd.iter().any(|p| bundled.contains(p))
                || Plan::new(model, Delivery::Browser, firmware, &[]).is_err()
            {
                continue;
            }
            if !sd.is_empty() || !effects.is_empty() {
                let fits = match fits_loader.entry(firmware) {
                    std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        *entry.insert(patch_wasm::firmware_fits_loader(model, firmware)?)
                    }
                };
                if !fits {
                    continue;
                }
            }
            let combination = Combination {
                firmware: firmware.clone(),
                sd: sd.clone(),
                effects: effects.clone(),
                effect_placement: Placement::Sd,
            };
            let id = format!(
                "{}.{MATRIX}.{PREBUILT}.{}",
                model.name(),
                combination.patch_set()
            );
            let mut effective = Combination {
                // Resolve dependencies for the assertions without changing the requested profile.
                firmware: in_package_order(&closure(firmware)?),
                sd: in_package_order(&closure(sd)?),
                effects: effects.clone(),
                effect_placement: Placement::Sd,
            };
            for package in &bundled {
                if !effective.sd.contains(package) {
                    effective.sd.push(package.clone());
                }
            }
            let mut text = String::new();
            let state = if model == Model::L6max {
                "patch-matrix"
            } else {
                "setup-complete"
            };
            header(&mut text, model.name(), state, true);
            let _ = writeln!(text, "patches = {}", quoted_list(firmware));
            if !sd.is_empty() || !effects.is_empty() {
                let _ = writeln!(
                    text,
                    "sd_patches = {}\nsd_bundle_mode = \"website\"",
                    quoted_list(sd)
                );
            }
            if !effects.is_empty() {
                let slots: Vec<_> = effects
                    .iter()
                    .map(|(slot, effect)| format!("{slot} = {effect:?}"))
                    .collect();
                let _ = writeln!(text, "effect_replacements = {{ {} }}", slots.join(", "));
            }
            if !effects.is_empty() {
                text.push_str(
                    "\n[[audio_input]]\nchannel = 1\nloop-tone = { hz = 440.0, seconds = 1.0, amplitude = 0.1 }\n",
                );
            }
            include(
                &mut text,
                "tests/emulator/fragments/patch-matrix-mixer-ready.toml",
            );
            if model == Model::L6max || sd.is_empty() {
                startup_readiness(&mut text, model);
            }
            if !effects.is_empty() {
                step(
                    &mut text,
                    "action = \"audio-input-transport\"\ncommand = \"play\"",
                );
                step(
                    &mut text,
                    "action = \"wait-audio-input\"\nplaying = true\nmin_ms = 250\nmax_ms = 999",
                );
            }
            checks_for(&mut text, &effective, all, true)?;
            include(
                &mut text,
                &format!(
                    "tests/emulator/fragments/patch-matrix-{}-record-play.toml",
                    model.name()
                ),
            );
            rate_check(&mut text, &effective);
            factors.push(factor_values(model, &combination));
            weights.push((
                effects.clone(),
                effective.firmware.len() + effective.sd.len(),
            ));
            cases.push(GeneratedCase {
                id,
                model: model.name(),
                scenario: text,
                campaign: Vec::new(),
                suites: vec![SUITE],
                installs: combination.installed()?,
            });
        }
    }
    let pairwise = covering(&factors, 2);
    for &index in &pairwise {
        cases[index].suites.push(PAIRWISE_SUITE);
    }
    for index in singles(&factors) {
        cases[index].suites.push(SINGLE_SUITE);
    }
    // The bundles users download that exercise every pair, and each effect
    // assignment with the most packages, where heap headroom is lowest.
    for index in pairwise
        .into_iter()
        .chain(heaviest_per_assignment(&weights))
    {
        if !cases[index].suites.contains(&STACK_SUITE) {
            cases[index].suites.push(STACK_SUITE);
        }
    }
    let deep = covering_exact(&factors, DEEP_PREBUILT_STRENGTH);
    for (index, case) in cases.iter_mut().enumerate() {
        if deep.contains(&index) || case.suites.contains(&STACK_SUITE) {
            case.suites.push(DEEP_SUITE);
        }
    }
    Ok((cases, factors))
}

/// For each effect assignment, the earliest case with the most packages.
fn heaviest_per_assignment(weights: &[(Vec<(&'static str, String)>, usize)]) -> BTreeSet<usize> {
    let mut best: Vec<(&Vec<(&'static str, String)>, usize, usize)> = Vec::new();
    for (index, (effects, size)) in weights.iter().enumerate() {
        match best
            .iter_mut()
            .find(|(assigned, _, _)| *assigned == effects)
        {
            Some(entry) if *size > entry.2 => *entry = (effects, index, *size),
            Some(_) => {}
            None => best.push((effects, index, *size)),
        }
    }
    best.into_iter().map(|(_, index, _)| index).collect()
}

/// The factors the stack's 3-way covering uses: each patch's placement, then
/// whether effects are replaced and whether the case takes the legacy check
/// path. Effect assignments get their own cases; see [`stack_combinations`].
fn stack_factor_values(model: Model, combination: &Combination) -> Vec<String> {
    let mut values = factor_values(model, combination);
    values.truncate(values.len() - STOCK_EFFECT_SLOTS.len());
    values.push(
        if combination.effects.is_empty() {
            "-"
        } else if combination.firmware_effects() {
            "effects.fw"
        } else {
            "effects"
        }
        .into(),
    );
    values.push(
        if combination.uses_legacy_checks() {
            "legacy"
        } else {
            "current"
        }
        .into(),
    );
    values
}

/// The factors the deep covering uses: each patch's placement, each slot's
/// effect, where the effects are installed and whether the case takes the
/// legacy check path.
fn deep_factor_values(model: Model, combination: &Combination) -> Vec<String> {
    let mut values = factor_values(model, combination);
    let stack = stack_factor_values(model, combination);
    values.extend_from_slice(&stack[stack.len() - 2..]);
    values
}

/// The `strength`-tuples of factor values `values` holds, as the factor
/// indices followed by the values; a combination with fewer factors holds
/// one tuple of all of them.
fn tuples_exact(values: &[String], strength: usize) -> Vec<Vec<(usize, &str)>> {
    fn choose<'a>(
        values: &'a [String],
        start: usize,
        strength: usize,
        current: &mut Vec<(usize, &'a str)>,
        out: &mut Vec<Vec<(usize, &'a str)>>,
    ) {
        if current.len() == strength.min(values.len()) {
            out.push(current.clone());
            return;
        }
        for index in start..values.len() {
            current.push((index, values[index].as_str()));
            choose(values, index + 1, strength, current, out);
            current.pop();
        }
    }
    let mut out = Vec::new();
    choose(values, 0, strength, &mut Vec::new(), &mut out);
    out
}

/// Indices of a subset in which every `strength` factor values some
/// combination holds appear together, chosen greedily (most new tuples first,
/// earliest on a tie), so the subset is stable.
fn covering_exact(combinations: &[Vec<String>], strength: usize) -> BTreeSet<usize> {
    let mut ids: std::collections::HashMap<Vec<(usize, &str)>, u32> = Default::default();
    let sets = combinations
        .iter()
        .map(|values| {
            tuples_exact(values, strength)
                .into_iter()
                .map(|tuple| {
                    let next = ids.len() as u32;
                    *ids.entry(tuple).or_insert(next)
                })
                .collect()
        })
        .collect::<Vec<Vec<u32>>>();
    greedy_cover(&sets, ids.len())
}

/// Indices of a subset in which every 3 factor values some combination holds
/// appear together, chosen greedily (most new triples first, earliest on a
/// tie).
fn covering_triples(combinations: &[Vec<String>]) -> BTreeSet<usize> {
    use std::collections::HashMap;
    let mut ids: HashMap<(usize, &str, usize, &str, usize, &str), u32> = HashMap::new();
    let triples: Vec<Vec<u32>> = combinations
        .iter()
        .map(|values| {
            let mut out = Vec::new();
            for i in 0..values.len() {
                for j in i + 1..values.len() {
                    for k in j + 1..values.len() {
                        let key = (
                            i,
                            values[i].as_str(),
                            j,
                            values[j].as_str(),
                            k,
                            values[k].as_str(),
                        );
                        let next = ids.len() as u32;
                        out.push(*ids.entry(key).or_insert(next));
                    }
                }
            }
            out
        })
        .collect();
    greedy_cover(&triples, ids.len())
}

/// The stack's subset of one model's combinations: a 3-way covering of
/// [`stack_factor_values`], each effect assignment on its combination with
/// the most packages, and the first combination to show each reviewed
/// Patches screen.
fn stack_combinations(
    model: Model,
    combinations: &[Combination],
    cases: &[GeneratedCase],
) -> BTreeSet<usize> {
    let values: Vec<Vec<String>> = combinations
        .iter()
        .map(|combination| stack_factor_values(model, combination))
        .collect();
    let mut chosen = covering_triples(&values);
    let weights: Vec<_> = combinations
        .iter()
        .map(|c| (c.effect_values(), c.firmware.len() + c.sd.len()))
        .collect();
    chosen.extend(
        heaviest_per_assignment(&weights)
            .into_iter()
            .filter(|index| !combinations[*index].effects.is_empty()),
    );
    let mut screens = BTreeSet::new();
    for (index, case) in cases.iter().enumerate() {
        for image in patches_screen_images(&case.scenario) {
            if screens.insert(image) {
                chosen.insert(index);
            }
        }
    }
    chosen
}

/// The reviewed Patches screens a generated scenario compares, as paths from
/// the repository root.
fn patches_screen_images(scenario: &str) -> Vec<String> {
    let prefix = format!("{MENU_REFERENCES}/patches-suite/");
    scenario
        .match_indices(&prefix)
        .filter_map(|(start, _)| {
            let rest = &scenario[start..];
            rest.find(".png").map(|end| rest[..end + 4].to_owned())
        })
        .collect()
}

/// Every generated case, for both models.
pub fn generate() -> Result<Vec<GeneratedCase>, String> {
    let all = Checks::load()?;
    let mut cases = Vec::new();
    for model in [Model::L6, Model::L6max] {
        let combinations = combinations(model)?;
        let values: Vec<Vec<String>> = combinations
            .iter()
            .map(|combination| factor_values(model, combination))
            .collect();
        let pairwise = covering(&values, 2);
        let single = singles(&values);
        let mut generated = Vec::new();
        for (index, combination) in combinations.iter().enumerate() {
            let mut case = combination_case(model, combination, &all)?;
            if pairwise.contains(&index) {
                case.suites.push(PAIRWISE_SUITE);
            }
            if single.contains(&index) {
                case.suites.push(SINGLE_SUITE);
            }
            generated.push(case);
        }
        for index in stack_combinations(model, &combinations, &generated) {
            generated[index].suites.push(STACK_SUITE);
        }
        let deep_values: Vec<Vec<String>> = combinations
            .iter()
            .map(|combination| deep_factor_values(model, combination))
            .collect();
        let deep = covering_exact(&deep_values, DEEP_STRENGTH);
        for (index, case) in generated.iter_mut().enumerate() {
            if deep.contains(&index) || case.suites.contains(&STACK_SUITE) {
                case.suites.push(DEEP_SUITE);
            }
        }
        cases.extend(generated);
        cases.extend(delivery_cases(model, &all)?);
        let prebuilt = prebuilt_cases(model, &all)?;
        cases.extend(prebuilt);
    }
    Ok(cases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_menu_fragments_preserve_original_expanded_steps() {
        let header = "version = 1\nmodels = [\"l6max\"]\nbackends = [\"headless\"]\n";
        let cases = [
            (
                "tests/emulator/fragments/patch-matrix-menu-open.toml",
                r#"
[[step]]
action = "expect-display-image"
image = "tests/emulator/references/l6max-recorder-home.png"
settle_ms = 500
guest_timeout_ms = 30000
wall_timeout_s = 300
[[step]]
action = "press"
control = "recorder-function-1"
[[step]]
action = "expect-display-image"
image = "tests/smoke/images/l6max-sound-assign/menu-project.png"
guest_timeout_ms = 30000
wall_timeout_s = 300
"#,
            ),
            (
                "tests/emulator/fragments/patch-matrix-dump-notification-clear.toml",
                r#"
[[step]]
action = "wait-memory"
symbol = "notification_busy"
bytes = [0]
guest_timeout_ms = 30000
wall_timeout_s = 120
[[step]]
action = "wait-memory"
symbol = "notification_active"
bytes = [0]
guest_timeout_ms = 30000
wall_timeout_s = 120
"#,
            ),
        ];
        for (path, original) in cases {
            let previous = smoke_core::Scenario::from_text(&format!("{header}{original}")).unwrap();
            let included = smoke_core::Scenario::from_text(&format!(
                "{header}\n[[step]]\naction = \"include\"\npath = {path:?}\n"
            ))
            .unwrap();
            assert_eq!(
                serde_json::to_value(previous.step).unwrap(),
                serde_json::to_value(included.step).unwrap(),
                "{path}"
            );
        }
    }

    #[test]
    fn effect_slot_plan_represents_stock_and_assigned_slots() {
        let combination = Combination {
            firmware: vec![],
            sd: vec![],
            effects: vec![("spring", "plateau".into())],
            effect_placement: Placement::Sd,
        };
        assert_eq!(
            effect_slot_plan(&combination),
            vec![
                EffectSlotPlan {
                    slot_index: 0,
                    expected_effect_type: 1,
                    expected_processor_type: 0,
                    effect: None,
                    require_output: false
                },
                EffectSlotPlan {
                    slot_index: 1,
                    expected_effect_type: 2,
                    expected_processor_type: 2,
                    effect: Some("plateau"),
                    require_output: true
                },
            ]
        );
    }

    #[test]
    fn menu_plan_orders_mixed_placements_and_special_actions() {
        let checks = Checks::load().unwrap();
        let menu_checks = checks.get("menu-loader").unwrap();
        let combination = Combination {
            firmware: vec!["menu-loader".into(), "dump-rom".into()],
            sd: vec!["knob-dialog".into(), "midi-sync".into()],
            effects: vec![("spring", "plateau".into())],
            effect_placement: Placement::Sd,
        };
        let plan = menu_plan(&combination, &checks, &menu_checks.stock_system_items).unwrap();
        assert!(plan.rows[0].starts_with("patch-loader "));
        assert_eq!(plan.items[menu_checks.stock_system_items.len()], "Patches");
        assert!(
            plan.rows
                .iter()
                .any(|row| row.starts_with("dump-rom ") && !row.ends_with(" (SD)"))
        );
        assert!(
            plan.rows
                .iter()
                .any(|row| row.starts_with("midi-sync ") && row.ends_with(" (SD)"))
        );
        assert_eq!(plan.actions.len(), 2);
        let dump = &plan.actions[0];
        let midi = &plan.actions[1];
        assert_eq!(plan.items[dump.index], "Dump ROM");
        assert_eq!(
            dump.after,
            Some("tests/emulator/fragments/patch-matrix-dump-notification-clear.toml")
        );
        assert!(dump.before.is_empty());
        assert_eq!(plan.items[midi.index], "Send MIDI State");
        assert_eq!(
            midi.before,
            ["patches/midi-sync/tests/emulator/fragments/menu-before-dump-rom.toml"]
        );
        assert_eq!(midi.after, None);
        assert_eq!(
            dump.steps,
            "patches/dump-rom/tests/emulator/fragments/dump-files.toml"
        );
        assert_eq!(
            midi.steps,
            "patches/midi-sync/tests/emulator/fragments/send-midi-state.toml"
        );
    }

    #[test]
    fn generated_cases_record_what_they_install_with_dependencies() {
        let cases = generate().unwrap();
        for case in &cases {
            for name in &case.installs {
                let package = patch_package(name).unwrap();
                for dependency in &package.requires {
                    assert!(
                        case.installs.contains(&dependency.name),
                        "{} installs {name} without {}",
                        case.id,
                        dependency.name
                    );
                }
            }
        }
        // A prebuilt effect replacement names its slot, not knob-dialog.
        let plateau = cases
            .iter()
            .find(|case| case.id == "l6max.matrix.prebuilt.fx-plateau@room")
            .unwrap();
        assert!(plateau.installs.contains("efx-plateau"));
        assert!(plateau.installs.contains("knob-dialog"));
        let dump = cases
            .iter()
            .find(|case| case.id == "l6max.matrix.fw-menu-loader_fw-dump-rom")
            .unwrap();
        assert!(dump.installs.contains("menu-loader"));
    }

    #[test]
    fn patch_checks_never_start_in_the_system_menu() {
        // menu-loader's legacy walk ends in the System menu; any patch check
        // after it must first return to the recorder home screen.
        let all = Checks::load().unwrap();
        let checks: Vec<String> = all
            .order
            .iter()
            .filter_map(|(_, patch)| patch.check.clone())
            .map(|path| format!("path = {path:?}"))
            .collect();
        let walk = "path = \"tests/emulator/fragments/patch-matrix-system-enter.toml\"";
        let home = "path = \"tests/emulator/fragments/patch-matrix-l6max-home.toml\"";
        for case in generate().unwrap() {
            let mut in_menu = false;
            for line in case.scenario.lines() {
                if line == walk {
                    in_menu = true;
                } else if line == home {
                    in_menu = false;
                } else if in_menu && checks.iter().any(|check| line == check) {
                    panic!(
                        "{}: a patch check starts in the System menu: {line}",
                        case.id
                    );
                }
            }
        }
    }

    #[test]
    fn the_stack_shows_every_reviewed_patches_screen() {
        let root = l6max_host::paths::repository_root();
        let cases = generate().unwrap();
        let mut shown = BTreeSet::new();
        for case in &cases {
            for image in patches_screen_images(&case.scenario) {
                assert!(
                    root.join(&image).is_file(),
                    "{}: {image} is missing",
                    case.id
                );
                if case.suites.contains(&STACK_SUITE) {
                    shown.insert(image);
                }
            }
        }
        let directory = root.join(MENU_REFERENCES).join("patches-suite");
        for entry in std::fs::read_dir(&directory).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let image = format!("{MENU_REFERENCES}/patches-suite/{name}");
            assert!(
                shown.contains(&image),
                "{image} is not shown by any {STACK_SUITE} case; remove it if no case compares it"
            );
        }
    }

    #[test]
    fn the_stack_covers_every_triple_and_effect_assignment() {
        for model in [Model::L6, Model::L6max] {
            let combinations = combinations(model).unwrap();
            let values: Vec<Vec<String>> = combinations
                .iter()
                .map(|combination| stack_factor_values(model, combination))
                .collect();
            let chosen = covering_triples(&values);
            let triples = |values: &Vec<String>| {
                let mut out = BTreeSet::new();
                for i in 0..values.len() {
                    for j in i + 1..values.len() {
                        for k in j + 1..values.len() {
                            out.insert((
                                i,
                                values[i].clone(),
                                j,
                                values[j].clone(),
                                k,
                                values[k].clone(),
                            ));
                        }
                    }
                }
                out
            };
            let all: BTreeSet<_> = values.iter().flat_map(triples).collect();
            let covered: BTreeSet<_> = chosen
                .iter()
                .flat_map(|index| triples(&values[*index]))
                .collect();
            assert_eq!(all, covered, "{model:?}");
            // A small matrix, such as L6's three patches, can need every
            // combination; a large one must shrink.
            assert!(
                values.len() < 100 || chosen.len() * 10 < values.len(),
                "{model:?}: {}",
                chosen.len()
            );
        }
        let cases = generate().unwrap();
        for model in [Model::L6, Model::L6max] {
            for effects in effect_assignments(model)
                .into_iter()
                .filter(|e| !e.is_empty())
            {
                let suffix: Vec<String> = effects
                    .iter()
                    .map(|(slot, effect)| format!("fx-{effect}@{slot}"))
                    .collect();
                let suffix = suffix.join("_");
                assert!(
                    cases.iter().any(|case| case.model == model.name()
                        && case.suites.contains(&STACK_SUITE)
                        && !is_prebuilt(&case.id)
                        && case.id.ends_with(&suffix)),
                    "{model:?}: no {STACK_SUITE} combination assigns {suffix}"
                );
            }
        }
    }

    /// `deep` runs a covering of the exhaustive matrix, not all of it, so
    /// every 4 factor values some combination holds (each patch's placement,
    /// each slot's effect, the effects' placement and the check path) must
    /// appear together in a deep case, every 3 a prebuilt bundle holds in a
    /// deep bundle, and deep must keep everything the stack runs.
    #[test]
    fn deep_covers_every_four_factor_values_and_the_stack() {
        let cases = generate().unwrap();
        for case in &cases {
            assert!(
                !case.suites.contains(&STACK_SUITE) || case.suites.contains(&DEEP_SUITE),
                "{} is in {STACK_SUITE} but not {DEEP_SUITE}",
                case.id
            );
        }
        let all = Checks::load().unwrap();
        for model in [Model::L6, Model::L6max] {
            let combinations = combinations(model).unwrap();
            let values: Vec<Vec<String>> = combinations
                .iter()
                .map(|combination| deep_factor_values(model, combination))
                .collect();
            let generated: Vec<_> = combinations
                .iter()
                .map(|combination| combination_case(model, combination, &all).unwrap().id)
                .collect();
            let deep: BTreeSet<&str> = cases
                .iter()
                .filter(|case| case.suites.contains(&DEEP_SUITE))
                .map(|case| case.id.as_str())
                .collect();
            let chosen: Vec<usize> = (0..values.len())
                .filter(|index| deep.contains(generated[*index].as_str()))
                .collect();
            let tuples = |values: &Vec<String>| -> BTreeSet<Vec<(usize, String)>> {
                tuples_exact(values, DEEP_STRENGTH)
                    .into_iter()
                    .map(|tuple| tuple.into_iter().map(|(i, v)| (i, v.to_owned())).collect())
                    .collect()
            };
            let every: BTreeSet<_> = values.iter().flat_map(tuples).collect();
            let covered: BTreeSet<_> = chosen.iter().flat_map(|i| tuples(&values[*i])).collect();
            assert_eq!(every.len(), covered.len(), "{model:?}: deep misses a tuple");
            assert!(
                values.len() < 100 || chosen.len() * 10 < values.len(),
                "{model:?}: {} of {}",
                chosen.len(),
                values.len()
            );
            let (prebuilt, factors) = prebuilt_cases_with_factors(model, &all).unwrap();
            let chosen: Vec<usize> = (0..prebuilt.len())
                .filter(|index| deep.contains(prebuilt[*index].id.as_str()))
                .collect();
            let tuples = |values: &Vec<String>| -> BTreeSet<Vec<(usize, String)>> {
                tuples_exact(values, DEEP_PREBUILT_STRENGTH)
                    .into_iter()
                    .map(|tuple| tuple.into_iter().map(|(i, v)| (i, v.to_owned())).collect())
                    .collect()
            };
            let every: BTreeSet<_> = factors.iter().flat_map(tuples).collect();
            let covered: BTreeSet<_> = chosen.iter().flat_map(|i| tuples(&factors[*i])).collect();
            assert_eq!(
                every.len(),
                covered.len(),
                "{model:?}: deep misses a prebuilt tuple"
            );
        }
    }

    #[test]
    fn pairwise_covers_every_pair_and_single_every_value() {
        for model in [Model::L6, Model::L6max] {
            let values: Vec<Vec<String>> = combinations(model)
                .unwrap()
                .iter()
                .map(|c| factor_values(model, c))
                .collect();
            let pairs = |set: &mut dyn Iterator<Item = &Vec<String>>| {
                let mut out = BTreeSet::new();
                for v in set {
                    for i in 0..v.len() {
                        out.insert((i, v[i].clone(), i, v[i].clone()));
                        for j in i + 1..v.len() {
                            out.insert((i, v[i].clone(), j, v[j].clone()));
                        }
                    }
                }
                out
            };
            let pairwise = covering(&values, 2);
            assert_eq!(
                pairs(&mut pairwise.iter().map(|&i| &values[i])),
                pairs(&mut values.iter())
            );
            let single = singles(&values);
            for v in &values {
                for (factor, value) in v.iter().enumerate().filter(|(_, v)| *v != "-") {
                    assert!(single.iter().any(|&i| &values[i][factor] == value));
                }
            }
            assert!(single.len() <= pairwise.len() && pairwise.len() <= values.len());
            if model == Model::L6max {
                assert!(pairwise.len() * 5 < values.len());
            }
        }
    }

    #[test]
    fn midi_update_campaign_keeps_rejection_then_install() {
        let cases = generate().unwrap();
        let case = cases
            .iter()
            .find(|case| case.id == "l6max.matrix.update.midi-sync")
            .unwrap();
        assert_eq!(
            case.campaign
                .iter()
                .map(|member| member.name.as_str())
                .collect::<Vec<_>>(),
            ["stock-checksum-rejection", "patched-midi-install"]
        );
        let first =
            smoke_core::Scenario::load(&crate::catalog::scenario_file(&case.campaign[0].scenario))
                .unwrap();
        let second =
            smoke_core::Scenario::load(&crate::catalog::scenario_file(&case.campaign[1].scenario))
                .unwrap();
        assert_eq!(
            first.update_fixture,
            Some(smoke_core::UpdateFixture::BadChecksumStock)
        );
        assert_eq!(
            second.update_fixture,
            Some(smoke_core::UpdateFixture::PatchedMidi)
        );
        for (id, expected) in [
            (
                "l6max.matrix.update.knob-dialog",
                smoke_core::UpdateFixture::PatchedKnob,
            ),
            (
                "l6max.matrix.update.din-mixer-control",
                smoke_core::UpdateFixture::PatchedDin,
            ),
            (
                "l6max.matrix.update.rate-44k1hz",
                smoke_core::UpdateFixture::PatchedRate,
            ),
            (
                "l6max.matrix.update.midi-recorder",
                smoke_core::UpdateFixture::PatchedMidiRecorder,
            ),
        ] {
            let other = cases.iter().find(|case| case.id == id).unwrap();
            assert_eq!(other.campaign.len(), 2);
            assert_eq!(other.campaign[0].name, "stock-checksum-rejection");
            let second = smoke_core::Scenario::load(&crate::catalog::scenario_file(
                &other.campaign[1].scenario,
            ))
            .unwrap();
            assert_eq!(second.update_fixture, Some(expected));
        }
        assert_eq!(
            cases
                .iter()
                .filter(|case| !case.campaign.is_empty())
                .count(),
            5
        );
    }

    #[test]
    fn combinations_cover_every_placement_and_effect_assignment_once() {
        let cases = generate().unwrap();
        let ids: BTreeSet<&str> = cases.iter().map(|case| case.id.as_str()).collect();
        assert_eq!(ids.len(), cases.len(), "case IDs are unique");
        let l6max = combinations(Model::L6max).unwrap();
        // knob-dialog and midi-sync are absent, in firmware or on SD, and
        // din-mixer-control absent or in firmware: 18 sets, 6 of them with
        // knob-dialog on SD. menu-loader and dump-rom go in firmware only, and
        // dump-rom needs menu-loader: 3 choices. midi-recorder is absent, in
        // firmware or on SD: 3 more. The empty set is not a case. Two effect
        // slots each take stock, Plateau or Velvet: 8 replacement assignments.
        // An assignment in the SD bundle needs knob-dialog on SD, and one in
        // firmware needs knob-dialog in firmware, 6 sets each.
        let legacy_checks = l6max.iter().filter(|c| c.uses_legacy_checks()).count();
        assert_eq!(legacy_checks, (18 + 8 * 6 + 8 * 6) * 3 * 3 - 1);
        assert_eq!(
            l6max
                .iter()
                .filter(|c| c.uses_legacy_checks() && c.firmware_effects())
                .count(),
            8 * 6 * 3 * 3
        );
        assert!(l6max.iter().filter(|c| c.firmware_effects()).all(|c| {
            c.firmware.iter().any(|p| p == "knob-dialog")
                && !c.sd.iter().any(|p| p == "knob-dialog")
        }));
        // On L6, midi-sync and midi-recorder are each absent, in firmware or on
        // SD, and rate-44k1hz absent, fixed or USB host: 27 sets less the
        // empty one.
        assert_eq!(combinations(Model::L6).unwrap().len(), 3 * 3 * 3 - 1);
        assert!(l6max.iter().any(|c| c.installs("config-example")));
        for selection in [
            "rate-44k1hz",
            "rate-44k1hz+selectable-native",
            "rate-44k1hz+usb-host",
        ] {
            assert!(
                l6max
                    .iter()
                    .any(|c| c.firmware.iter().any(|p| p == selection)
                        && c.sd.iter().any(|p| p == "midi-sync")
                        && !c.effects.is_empty())
            );
        }
        assert!(
            l6max
                .iter()
                .all(|c| !(c.firmware.contains(&"dump-rom".into())
                    && !c.firmware.contains(&"menu-loader".into())))
        );
        // The effect packages need knob-dialog beside them.
        assert!(
            l6max
                .iter()
                .all(|c| !c.sd_effects() || c.sd.contains(&"knob-dialog".into()))
        );
        assert!(
            l6max
                .iter()
                .all(|c| !c.firmware_effects() || c.firmware.contains(&"knob-dialog".into()))
        );
    }

    #[test]
    fn matrix_covers_all_feature_modes_and_the_actual_prebuilt_bundles() {
        let model = Model::L6max;
        let cases = prebuilt_cases(model, &Checks::load().unwrap()).unwrap();
        let scenarios = cases
            .iter()
            .map(|c| smoke_core::Scenario::from_text(&c.scenario).unwrap())
            .collect::<Vec<_>>();
        for name in [
            "rate-44k1hz",
            "rate-44k1hz+selectable-native",
            "rate-44k1hz+usb-host",
        ] {
            assert!(
                scenarios
                    .iter()
                    .any(|s| s.patches == [name] && s.sd_patches.is_none())
            );
            assert!(scenarios.iter().any(|s| {
                s.patches == [name]
                    && s.sd_patches
                        .as_deref()
                        .is_some_and(|sd| sd == ["midi-sync"])
                    && s.sd_bundle_mode.as_deref() == Some("website")
                    && s.effect_replacements.get("room").map(String::as_str) == Some("plateau")
            }));
        }
        assert!(scenarios.iter().all(|s| s.step.iter().any(|step| matches!(
            step.action,
            smoke_core::Action::ObserveDuration {
                activity: smoke_core::ObservationActivity::Recording,
                ..
            }
        ))));
        assert!(!scenarios.iter().any(|s| !s.effect_replacements.is_empty()
            && (s.patches.iter().any(|p| p == "knob-dialog")
                || s.sd_patches.iter().flatten().any(|p| p == "knob-dialog"))));
    }

    #[test]
    fn expanded_matrix_preserves_model_specific_startup() {
        use smoke_core::Action;
        for case in generate()
            .unwrap()
            .into_iter()
            .filter(|case| case.suites.contains(&SUITE))
        {
            if case.id.contains(".matrix.update.") || is_prebuilt(&case.id) {
                continue;
            }
            let scenario = smoke_core::Scenario::from_text(&case.scenario).unwrap();
            let mixer = scenario
                .step
                .iter()
                .position(
                    |step| matches!(&step.action, Action::Wait { until } if until == "mixer-ready"),
                )
                .unwrap_or_else(|| panic!("{}: missing mixer readiness", case.id));
            assert_eq!(
                (
                    scenario.step[mixer].guest_timeout_ms,
                    scenario.step[mixer].wall_timeout_s
                ),
                (60_000, 300),
                "{}",
                case.id
            );
            let next = &scenario.step[mixer + 1];
            if case.model == "l6max" {
                assert!(
                    matches!(&next.action, Action::ExpectDisplayImage { image, settle_ms: 0 } if image == std::path::Path::new("tests/emulator/references/l6max-recorder-home.png")),
                    "{}",
                    case.id
                );
                assert_eq!(
                    (next.guest_timeout_ms, next.wall_timeout_s),
                    (30_000, 300),
                    "{}",
                    case.id
                );
            } else if scenario
                .sd_patches
                .as_ref()
                .is_some_and(|patches| !patches.is_empty())
            {
                assert!(matches!(next.action, Action::ExpectSdLoader), "{}", case.id);
                assert!(
                    matches!(
                        scenario.step[mixer + 2].action,
                        Action::CaptureSdModule { loaded: true, .. }
                    ),
                    "{}",
                    case.id
                );
            } else {
                assert!(
                    matches!(next.action, Action::Delay { guest_ms: 8_000 }),
                    "{}",
                    case.id
                );
                assert_eq!(
                    (next.guest_timeout_ms, next.wall_timeout_s),
                    (20_000, 300),
                    "{}",
                    case.id
                );
            }
        }
    }

    #[test]
    fn every_generated_scenario_loads() {
        for case in generate().unwrap() {
            smoke_core::Scenario::from_text(&case.scenario)
                .unwrap_or_else(|error| panic!("{}: {error}\n{}", case.id, case.scenario));
        }
    }

    fn previous_menu_checks(
        text: &mut String,
        combination: &Combination,
        all: &Checks,
        stock_system_items: &[String],
    ) -> Result<(), String> {
        let plan = menu_plan(combination, all, stock_system_items)?;
        let rows = &plan.rows;
        let items = &plan.items;
        // Open the menu from a reviewed, settled recorder screen.
        include(text, "tests/emulator/fragments/patch-matrix-menu-open.toml");
        step(text, "action = \"capture-menu\"\nmenu = \"system\"");
        step(
            text,
            &format!(
                "action = \"expect-menu-items\"\nitems = {}",
                quoted_list(&items)
            ),
        );
        step(
            text,
            "action = \"capture-menu\"\nmenu = \"system\"\npath = [\"Patches\"]",
        );
        step(
            text,
            &format!(
                "action = \"expect-menu-items\"\nitems = {}",
                quoted_list(&rows)
            ),
        );
        include(
            text,
            "tests/emulator/fragments/patch-matrix-system-enter.toml",
        );
        step(
            text,
            &format!(
                "action = \"expect-display-image\"\nimage = \"tests/smoke/images/l6max-patch-menu/system-first-{}.png\"\nguest_timeout_ms = 30000\nwall_timeout_s = 300",
                items.len()
            ),
        );
        // Open System > Patches and compare its rows as drawn; back in System
        // the cursor stays on Patches. Each item a patch adds comes after
        // Patches, so the actions below move down from there.
        select_menu_item(text, "system", "Patches");
        step(
            text,
            &format!(
                "action = \"expect-display-image\"\nimage = \"tests/smoke/images/l6max-patch-menu/system-patches-{}.png\"\nguest_timeout_ms = 30000\nwall_timeout_s = 300",
                items.len()
            ),
        );
        press(text, "recorder-function-4", 1);
        step(
            text,
            &format!(
                "action = \"expect-display-image\"\nimage = {:?}",
                patches_screen_reference(&rows)
            ),
        );
        press(text, "recorder-function-1", 1);
        step(
            text,
            &format!(
                "action = \"expect-display-image\"\nimage = \"tests/smoke/images/l6max-patch-menu/system-patches-{}.png\"\nguest_timeout_ms = 30000\nwall_timeout_s = 300",
                items.len()
            ),
        );
        // Run each item's action in menu order.
        for action in plan.actions {
            let index = action.index;
            select_menu_item(text, "system", action.title);
            delay(text, 500);
            if items[index] == "Send MIDI State" && combination.installs("dump-rom") {
                step(
                    text,
                    "action = \"expect-display-image\"\nimage = \"tests/smoke/images/l6max-patch-menu/system-send-midi-state-10.png\"\nguest_timeout_ms = 30000\nwall_timeout_s = 120",
                );
            }
            press(text, "recorder-function-4", 1);
            include(text, action.steps);
            if items[index] == "Dump ROM" {
                // The file appears before the completion notification clears.
                include(
                    text,
                    "tests/emulator/fragments/patch-matrix-dump-notification-clear.toml",
                );
            }
        }
        Ok(())
    }

    #[test]
    fn generated_menu_combinations_preserve_expanded_checks() {
        let checks = Checks::load().unwrap();
        let stock = &checks.get("menu-loader").unwrap().stock_system_items;
        let mut count = 0;
        for combination in combinations(Model::L6max)
            .unwrap()
            .iter()
            .filter(|c| c.installs("menu-loader") && c.uses_legacy_checks())
        {
            let case = combination_case(Model::L6max, combination, &checks).unwrap();
            let mut current = String::new();
            menu_checks(&mut current, combination, &checks, stock).unwrap();
            let mut previous = String::new();
            previous_menu_checks(&mut previous, combination, &checks, stock).unwrap();
            assert_eq!(case.scenario.matches(&current).count(), 1, "{}", case.id);
            let old_text = case.scenario.replacen(&current, &previous, 1);
            let old = smoke_core::Scenario::from_text(&old_text).unwrap();
            let new = smoke_core::Scenario::from_text(&case.scenario).unwrap();
            assert_eq!(old.step.len(), new.step.len(), "{}", case.id);
            for (index, (old, new)) in old.step.iter().zip(&new.step).enumerate() {
                assert_eq!(
                    serde_json::to_value(old).unwrap(),
                    serde_json::to_value(new).unwrap(),
                    "{} step {}",
                    case.id,
                    index + 1
                );
            }
            count += 1;
        }
        assert!(count > 0);
    }

    #[test]
    fn generated_effect_combinations_preserve_expanded_checks() {
        fn previous_checks(combination: &Combination) -> String {
            let mut text = String::new();
            step(&mut text, "action = \"select-mode\"\nmode = \"efx\"");
            for slot in effect_slot_plan(combination) {
                if slot.slot_index > 0 {
                    press(&mut text, "efx-select", 1);
                }
                let mut body = format!(
                    "expected_effect_type = {}\nexpected_processor_type = {}",
                    slot.expected_effect_type, slot.expected_processor_type
                );
                if let Some(effect) = slot.effect {
                    let _ = write!(
                        body,
                        "\nexpected_effect = {effect:?}\nrequire_output = {}",
                        slot.require_output
                    );
                }
                step(&mut text, &format!("action = \"wait-effect-slot\"\n{body}"));
                step(&mut text, "action = \"capture-effect-state\"");
                step(
                    &mut text,
                    &format!(
                        "action = \"expect-effect-type\"\nvalue = {}",
                        slot.expected_effect_type
                    ),
                );
                step(
                    &mut text,
                    &format!(
                        "action = \"expect-effect-processor\"\nvalue = {}",
                        slot.expected_processor_type
                    ),
                );
                if let Some(effect) = slot.effect {
                    step(
                        &mut text,
                        &format!("action = \"expect-effect-name\"\nname = {effect:?}"),
                    );
                    if slot.require_output {
                        step(&mut text, "action = \"expect-effect-output\"");
                    }
                }
                step(&mut text, "action = \"effect-state-end\"");
            }
            step(&mut text, "action = \"select-mode\"\nmode = \"level\"");
            text
        }
        let checks = Checks::load().unwrap();
        let mut count = 0;
        for model in [Model::L6, Model::L6max] {
            for combination in combinations(model)
                .unwrap()
                .iter()
                .filter(|c| !c.effects.is_empty())
            {
                let case = combination_case(model, combination, &checks).unwrap();
                let mut current = String::new();
                effect_slot_checks(&mut current, combination);
                assert_eq!(case.scenario.matches(&current).count(), 1, "{}", case.id);
                let previous_text =
                    case.scenario
                        .replacen(&current, &previous_checks(combination), 1);
                let previous = smoke_core::Scenario::from_text(&previous_text).unwrap();
                let expanded = smoke_core::Scenario::from_text(&case.scenario).unwrap();
                assert_eq!(
                    serde_json::to_value(previous.step).unwrap(),
                    serde_json::to_value(expanded.step).unwrap(),
                    "{}",
                    case.id
                );
                count += 1;
            }
        }
        assert!(count > 0);
    }

    #[test]
    fn effect_slot_binding_rejects_unrelated_fragments() {
        let scenario = r#"version = 1
models = ["l6max"]
[[step]]
action = "include"
path = "tests/emulator/fragments/sd-module-loaded.toml"
effect_slot = { effect_type = 1, processor_type = 0 }
"#;
        assert!(
            smoke_core::Scenario::from_text(scenario)
                .unwrap_err()
                .contains("effect slot binding requires")
        );
    }

    #[test]
    fn generated_sd_combinations_preserve_expanded_checks() {
        use smoke_core::Action;
        let fragment = "tests/emulator/fragments/sd-module-loaded.toml";
        let original = r#"[[step]]
action = "expect-sd-loader"
[[step]]
action = "capture-sd-module"
loaded = true
[[step]]
action = "expect-sd-allocation"
loaded = true
[[step]]
action = "expect-sd-chains"
loaded = true
[[step]]
action = "expect-sd-continuations"
loaded = true
[[step]]
action = "expect-sd-module-images"
loaded = true
[[step]]
action = "expect-sd-latest-module"
loaded = true
"#;
        let include = format!("[[step]]\naction = \"include\"\npath = {fragment:?}\n");
        let mut checked = 0;
        for case in generate()
            .unwrap()
            .into_iter()
            .filter(|case| case.suites.contains(&SUITE))
        {
            let scenario = smoke_core::Scenario::from_text(&case.scenario).unwrap();
            let has_sd = scenario.sd_bundle_mode.as_deref() != Some("website")
                && scenario.sd_patches.as_ref().is_some_and(|patches| {
                    !patches.is_empty()
                        && (!scenario.sd_effect_replacements().is_empty()
                            || patches.iter().any(|p| p != "config-example"))
                });
            let occurrences = case.scenario.matches(&include).count();
            assert_eq!(occurrences, usize::from(has_sd), "{}", case.id);
            if has_sd {
                let previous =
                    smoke_core::Scenario::from_text(&case.scenario.replace(&include, original))
                        .unwrap();
                assert_eq!(
                    serde_json::to_value(&scenario.step).unwrap(),
                    serde_json::to_value(&previous.step).unwrap(),
                    "{}",
                    case.id
                );
                assert_eq!(
                    scenario
                        .step
                        .iter()
                        .filter(|step| matches!(step.action, Action::ExpectSdLoader))
                        .count(),
                    1,
                    "{}",
                    case.id
                );
                assert_eq!(
                    scenario
                        .step
                        .iter()
                        .filter(|step| matches!(step.action, Action::ExpectSdModuleImages { .. }))
                        .count(),
                    1,
                    "{}",
                    case.id
                );
                assert_eq!(
                    scenario
                        .step
                        .iter()
                        .filter(|step| matches!(step.action, Action::ExpectSdLatestModule { .. }))
                        .count(),
                    1,
                    "{}",
                    case.id
                );
                checked += 1;
            }
        }
        assert!(checked > 0);
    }
}
