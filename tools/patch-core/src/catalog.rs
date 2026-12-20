//! The patch catalog: every package's `package.toml`, typed and validated.
//!
//! The build script includes this file to read and check the packages, and
//! the library includes it to use them, so both read the same types and name
//! files with the same code.
use l6fw::Model;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Stable identifiers for L6max MAIN 1.10 stock effect slots exposed to
/// build-time replacement. Names are also used in package metadata.
pub const STOCK_EFFECT_SLOTS: [&str; 2] = ["room", "spring"];
pub const SD_PATCH_LOADER_PACKAGE: &str = "patch-loader";
pub const EFFECT_REPLACEMENT_ROUTER_PACKAGE: &str = "efx-loader";

/// A `package.toml` file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageFile {
    pub package: PatchPackage,
    #[serde(default)]
    pub effects: Vec<EffectPackage>,
}

/// One patch or loader package.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PatchPackage {
    pub name: String,
    pub version: String,
    pub kind: PackageKind,
    /// Qualifies in focused tests before joining the release patch matrix.
    #[serde(default, skip_serializing_if = "is_false")]
    pub experimental: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<PatchCategory>,
    pub order: u32,
    pub title: String,
    /// A GitHub username.
    pub author: String,
    pub summary: String,
    pub description: String,
    /// Every model the package supports; the lists below are subsets.
    #[serde(with = "labels")]
    pub models: Vec<Model>,
    /// Models whose firmware `l6patch` can patch with it.
    #[serde(with = "labels")]
    pub firmware_models: Vec<Model>,
    /// Models that can load it from the SD card.
    #[serde(with = "labels")]
    pub sd_card_models: Vec<Model>,
    /// Models the browser patcher can patch with it.
    #[serde(with = "labels")]
    pub wasm_models: Vec<Model>,
    /// May be offered as a standalone card if its delivery is published.
    pub visible: bool,
    pub website_order: u32,
    /// Models the website offers its SD module for.
    #[serde(with = "labels")]
    pub website_sd_models: Vec<Model>,
    pub emulator_gui: bool,
    pub emulator_order: u32,
    /// Models the emulator bundles its SD module for.
    #[serde(with = "labels")]
    pub emulator_sd_models: Vec<Model>,
    pub readme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub demo_image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_command: Option<String>,
    pub requires: Vec<PatchDependency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<PatchPeer>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub wasm_dependency_only: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feature_groups: Vec<FeatureGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<PatchFeature>,
    /// The SD module file name, from [`composed_file_name`]. Filled in by
    /// the build script.
    #[serde(default)]
    pub file_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectPackage>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PackageKind {
    Patch,
    Loader,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PatchDependency {
    pub name: String,
    pub version: String,
}

/// A runtime relationship that does not add a package to the build.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PatchPeer {
    pub package: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    #[serde(default, with = "labels", skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
    pub purpose: String,
}

/// A group selects exactly one member, with a default when omitted.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FeatureGroup {
    pub id: String,
    pub label: String,
    pub default: String,
    pub selection: FeatureSelection,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum FeatureSelection {
    One,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PatchFeature {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, with = "labels", skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<PatchDependency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

/// User-facing category used to organize selectable patches.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PatchCategory {
    Display,
    Midi,
    Effects,
    Audio,
    System,
}

/// Build-time registration metadata for a custom effect implementation.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EffectPackage {
    /// A lowercase kebab-case identifier, unique across the catalog.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<EffectLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learn_more: Option<EffectLink>,
    #[serde(default)]
    pub controls: Vec<EffectControl>,
    #[serde(default)]
    pub tap_action: TapAction,
}

/// Optional attribution or background link for an effect package.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EffectLink {
    pub title: String,
    /// An HTTPS URL.
    pub url: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum EffectControl {
    EncoderParameters,
    TapTempo,
}

/// What tapping the effect's slot does.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TapAction {
    #[default]
    Stock,
    /// Open or close the effect's parameter editor; needs
    /// [`EffectControl::EncoderParameters`].
    ToggleEditor,
    /// Tap a tempo; needs [`EffectControl::TapTempo`].
    Tempo,
}

impl TapAction {
    /// The value efx-loader's generated `tap_action` returns.
    pub fn code(self) -> u32 {
        match self {
            TapAction::Stock => 0,
            TapAction::ToggleEditor => 1,
            TapAction::Tempo => 2,
        }
    }
}

/// Model lists are written with their labels, `L6` and `L6max`.
mod labels {
    use l6fw::Model;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(models: &[Model], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(models.iter().map(|model| model.label()))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Model>, D::Error> {
        Vec::<String>::deserialize(deserializer)?
            .iter()
            .map(|label| {
                Model::from_label(label)
                    .ok_or_else(|| D::Error::custom(format!("unsupported model {label}")))
            })
            .collect()
    }
}

impl PatchPackage {
    pub fn visible_on_website(&self) -> bool {
        self.visible
            && self.category != Some(PatchCategory::System)
            && ((!self.wasm_dependency_only && !self.wasm_models.is_empty())
                || !self.website_sd_models.is_empty())
    }
}

impl PackageFile {
    /// The package with its effects, before [`finish`] names its file.
    pub fn into_package(self) -> PatchPackage {
        PatchPackage {
            effects: self.effects,
            ..self.package
        }
    }
}

/// Sort the packages, check them and name each one's SD module file.
pub fn finish(mut packages: Vec<PatchPackage>) -> Result<Vec<PatchPackage>, String> {
    packages.sort_by(|left, right| (left.order, &left.name).cmp(&(right.order, &right.name)));
    validate(&packages)?;
    let names = packages
        .iter()
        .map(|package| composed_file_name(&packages, std::slice::from_ref(&package.name)))
        .collect::<Result<Vec<_>, _>>()?;
    for (package, file_name) in packages.iter_mut().zip(names) {
        package.file_name = file_name;
    }
    Ok(packages)
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Every rule a catalog must follow beyond what its types enforce.
pub fn validate(packages: &[PatchPackage]) -> Result<(), String> {
    let mut names = BTreeSet::new();
    let mut effect_ids = BTreeSet::new();
    for package in packages {
        let name = &package.name;
        if !names.insert(name.as_str()) {
            return Err(format!("duplicate package name {name}"));
        }
        if !valid_version(&package.version) {
            return Err(format!("{name}: invalid version {}", package.version));
        }
        if package.kind == PackageKind::Patch
            && package.category.is_none()
            && (!package.experimental || package.visible || package.emulator_gui)
        {
            return Err(format!("{name}: a patch needs a category"));
        }
        if !valid_github_username(&package.author) {
            return Err(format!(
                "{name}: invalid GitHub username `{}`",
                package.author
            ));
        }
        for (list, models) in [
            ("firmware_models", &package.firmware_models),
            ("sd_card_models", &package.sd_card_models),
            ("wasm_models", &package.wasm_models),
            ("website_sd_models", &package.website_sd_models),
            ("emulator_sd_models", &package.emulator_sd_models),
        ] {
            if models.iter().any(|model| !package.models.contains(model)) {
                return Err(format!("{name}: {list} must be a subset of models"));
            }
        }
        for effect in &package.effects {
            validate_effect(name, effect)?;
            if !effect_ids.insert(effect.id.as_str()) {
                return Err(format!("duplicate effect implementation id {}", effect.id));
            }
        }
    }
    let mut aliases = BTreeSet::new();
    for package in packages {
        validate_features(package, &names, &mut aliases)?;
        let mut peer_names = BTreeSet::new();
        for peer in &package.peers {
            let target = packages
                .iter()
                .find(|target| target.name == peer.package)
                .ok_or_else(|| format!("{} has unknown peer {}", package.name, peer.package))?;
            if target.name == package.name
                || !peer_names.insert(&peer.package)
                || peer.purpose.trim().is_empty()
            {
                return Err(format!(
                    "{} has invalid or duplicate peer {}",
                    package.name, peer.package
                ));
            }
            let models = if peer.models.is_empty() {
                &package.models
            } else {
                &peer.models
            };
            if models
                .iter()
                .any(|model| !package.models.contains(model) || !target.models.contains(model))
            {
                return Err(format!(
                    "{} and peer {} must both support the peer's models",
                    package.name, peer.package
                ));
            }
        }
        for dependency in package.requires.iter().chain(
            package
                .features
                .iter()
                .flat_map(|feature| &feature.requires),
        ) {
            let required = packages
                .iter()
                .find(|other| other.name == dependency.name)
                .ok_or_else(|| {
                    format!(
                        "{} requires missing package {}",
                        package.name, dependency.name
                    )
                })?;
            if required.version != dependency.version {
                return Err(format!(
                    "{} requires {} version {}, but the catalog has {}",
                    package.name, dependency.name, dependency.version, required.version
                ));
            }
            if required.kind != package.kind {
                return Err(format!(
                    "{} requires {}, which is a different kind of package",
                    package.name, dependency.name
                ));
            }
        }
    }
    for package in packages {
        resolve_selections(packages, std::slice::from_ref(&package.name))?;
    }
    Ok(())
}

fn feature_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn validate_features<'a>(
    package: &'a PatchPackage,
    names: &BTreeSet<&str>,
    aliases: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    let fail = |message: &str| Err(format!("{}: {message}", package.name));
    if !package.features.is_empty() && !package.sd_card_models.is_empty() {
        return fail("feature selections are not supported in SD bundles yet");
    }
    if package.wasm_dependency_only && package.wasm_models.is_empty() {
        return fail("a browser dependency needs supported browser models");
    }
    let mut groups = BTreeSet::new();
    for group in &package.feature_groups {
        if !feature_id(&group.id) || !groups.insert(&group.id) || group.label.trim().is_empty() {
            return fail("invalid or duplicate feature group");
        }
        let default = package
            .features
            .iter()
            .find(|f| f.id == group.default && f.group.as_deref() == Some(group.id.as_str()));
        if !default.is_some_and(|f| {
            f.models.is_empty() || package.models.iter().all(|m| f.models.contains(m))
        }) {
            return fail("feature group needs a default available on every package model");
        }
    }
    let mut ids = BTreeSet::new();
    for feature in &package.features {
        if !feature_id(&feature.id) || !ids.insert(&feature.id) || feature.label.trim().is_empty() {
            return fail("invalid or duplicate feature id");
        }
        if feature.group.as_ref().is_some_and(|g| !groups.contains(g))
            || feature.models.iter().any(|m| !package.models.contains(m))
        {
            return fail("unknown feature group or unsupported feature model");
        }
        if feature
            .conflicts
            .iter()
            .any(|id| id == &feature.id || !package.features.iter().any(|f| f.id == *id))
        {
            return fail("feature has an unknown conflict or conflicts with itself");
        }
        for alias in &feature.aliases {
            if !feature_id(alias) || names.contains(alias.as_str()) || !aliases.insert(alias) {
                return fail("invalid or duplicate feature alias");
            }
        }
    }
    Ok(())
}

pub fn package_name(selection: &str) -> &str {
    selection.split('+').next().unwrap_or(selection)
}

pub fn selection_features<'a>(
    package: &'a PatchPackage,
    selection: &str,
) -> Result<Vec<&'a PatchFeature>, String> {
    let mut active = BTreeSet::new();
    for id in selection.split('+').skip(1) {
        if !package.features.iter().any(|f| f.id == id) {
            return Err(format!("{}: unknown feature `{id}`", package.name));
        }
        active.insert(id);
    }
    for group in &package.feature_groups {
        let selected = package
            .features
            .iter()
            .filter(|f| f.group.as_ref() == Some(&group.id) && active.contains(f.id.as_str()))
            .count();
        match selected {
            0 => {
                active.insert(&group.default);
            }
            1 => {}
            _ => {
                return Err(format!(
                    "{}: features in `{}` are mutually exclusive",
                    package.name, group.id
                ));
            }
        }
    }
    let selected: Vec<_> = package
        .features
        .iter()
        .filter(|f| active.contains(f.id.as_str()))
        .collect();
    for feature in &selected {
        if let Some(other) = feature
            .conflicts
            .iter()
            .find(|id| active.contains(id.as_str()))
        {
            return Err(format!(
                "{}: feature `{}` conflicts with `{other}`",
                package.name, feature.id
            ));
        }
    }
    Ok(selected)
}

fn canonical(package: &PatchPackage, selection: &str) -> Result<String, String> {
    let mut name = package.name.clone();
    for feature in selection_features(package, selection)? {
        if !package
            .feature_groups
            .iter()
            .any(|g| g.default == feature.id)
        {
            name.push('+');
            name.push_str(&feature.id);
        }
    }
    Ok(name)
}

pub fn normalized_selection(catalog: &[PatchPackage], selection: &str) -> Result<String, String> {
    if let Some((package, feature)) = catalog.iter().find_map(|package| {
        package
            .features
            .iter()
            .find(|f| f.aliases.iter().any(|a| a == selection))
            .map(|feature| (package, feature))
    }) {
        return canonical(package, &format!("{}+{}", package.name, feature.id));
    }
    canonical(package(catalog, package_name(selection))?, selection)
}

/// Apply one UI action without dropping unrelated feature choices. A grouped
/// feature replaces its peer, an independent feature can be turned off.
pub fn choose_feature(
    package: &PatchPackage,
    selection: &str,
    id: &str,
    enabled: bool,
) -> Result<String, String> {
    let feature = package
        .features
        .iter()
        .find(|f| f.id == id)
        .ok_or_else(|| format!("{}: unknown feature `{id}`", package.name))?;
    if feature.group.is_some() && !enabled {
        return Err(format!("{}: choose a replacement for `{id}`", package.name));
    }
    let mut next = package.name.clone();
    for current in selection_features(package, selection)? {
        if current.id != id && (feature.group.is_none() || feature.group != current.group) {
            next.push('+');
            next.push_str(&current.id);
        }
    }
    if enabled {
        next.push('+');
        next.push_str(id);
    }
    canonical(package, &next)
}

/// Resolve feature edges before topologically ordering packages. Dependencies
/// select the default features unless the caller chose an explicit variant.
pub fn resolve_selections(
    catalog: &[PatchPackage],
    requested: &[String],
) -> Result<Vec<String>, String> {
    let mut selections = BTreeMap::<String, String>::new();
    for value in requested {
        let normalized = normalized_selection(catalog, value)?;
        let name = package_name(&normalized).to_owned();
        if let Some(previous) = selections.insert(name.clone(), normalized.clone())
            && previous != normalized
        {
            return Err(format!(
                "`{name}` was requested with incompatible feature selections"
            ));
        }
    }
    // Keep the dependency sort and cycle checks identical to ordinary packages.
    let mut expanded = catalog.to_vec();
    for package in &mut expanded {
        let selection = selections.get(&package.name).unwrap_or(&package.name);
        let dependencies: Vec<_> = selection_features(package, selection)?
            .into_iter()
            .flat_map(|feature| feature.requires.iter().cloned())
            .collect();
        package.requires.extend(dependencies);
    }
    let names = selections.keys().cloned().collect::<Vec<_>>();
    Ok(resolve_dependencies(&expanded, &names)?
        .into_iter()
        .map(|name| selections.remove(&name).unwrap_or(name))
        .collect())
}

/// All valid configurations of a single package on a model, including defaults.
pub fn model_selections(package: &PatchPackage, model: Model) -> Vec<String> {
    let supported = |f: &&PatchFeature| f.models.is_empty() || f.models.contains(&model);
    let mut selections = vec![package.name.clone()];
    for group in &package.feature_groups {
        let mut options = Vec::new();
        for feature in package
            .features
            .iter()
            .filter(supported)
            .filter(|f| f.group.as_ref() == Some(&group.id))
        {
            options.extend(selections.iter().map(|s| format!("{s}+{}", feature.id)));
        }
        selections = options;
    }
    for feature in package
        .features
        .iter()
        .filter(supported)
        .filter(|f| f.group.is_none())
    {
        let extra: Vec<_> = selections
            .iter()
            .map(|s| format!("{s}+{}", feature.id))
            .collect();
        selections.extend(extra);
    }
    selections
        .into_iter()
        .filter_map(|selection| canonical(package, &selection).ok())
        .collect()
}

fn validate_effect(name: &str, effect: &EffectPackage) -> Result<(), String> {
    let id = &effect.id;
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(format!(
            "{name}: effect id {id} must be lowercase kebab-case"
        ));
    }
    if effect.title.trim().is_empty() {
        return Err(format!("{name}: effect {id} needs a title"));
    }
    for (field, link) in [
        ("based_on", &effect.based_on),
        ("learn_more", &effect.learn_more),
    ] {
        if let Some(link) = link
            && (link.title.trim().is_empty()
                || !link.url.starts_with("https://")
                || link.url.len() == "https://".len())
        {
            return Err(format!(
                "{name}: effect {id} {field} needs a title and an HTTPS URL"
            ));
        }
    }
    if effect.controls.iter().collect::<BTreeSet<_>>().len() != effect.controls.len() {
        return Err(format!("{name}: effect {id} lists a control twice"));
    }
    let needs = match effect.tap_action {
        TapAction::Stock => None,
        TapAction::ToggleEditor => Some(EffectControl::EncoderParameters),
        TapAction::Tempo => Some(EffectControl::TapTempo),
    };
    if needs.is_some_and(|control| !effect.controls.contains(&control)) {
        return Err(format!(
            "{name}: effect {id}'s tap action needs {needs:?} controls"
        ));
    }
    Ok(())
}

fn valid_version(version: &str) -> bool {
    let parts = version.split('.').collect::<Vec<_>>();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn valid_github_username(username: &str) -> bool {
    let bytes = username.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 39
        && bytes[0].is_ascii_alphanumeric()
        && bytes[bytes.len() - 1].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        && !username.contains("--")
}

pub(crate) fn package<'a>(
    catalog: &'a [PatchPackage],
    name: &str,
) -> Result<&'a PatchPackage, String> {
    catalog
        .iter()
        .find(|package| package.name == name)
        .ok_or_else(|| format!("patch `{name}` has no patches/{name}/package.toml"))
}

/// The requested packages and everything they require, in package order
/// with every dependency before the packages that need it.
pub fn resolve_dependencies(
    catalog: &[PatchPackage],
    requested: &[String],
) -> Result<Vec<String>, String> {
    fn visit<'a>(
        catalog: &'a [PatchPackage],
        name: &str,
        active: &mut BTreeSet<String>,
        complete: &mut BTreeSet<&'a str>,
    ) -> Result<(), String> {
        let package = package(catalog, name)?;
        if complete.contains(name) {
            return Ok(());
        }
        if !active.insert(name.to_owned()) {
            return Err(format!("patch dependency cycle at `{name}`"));
        }
        for dependency in &package.requires {
            visit(catalog, &dependency.name, active, complete)?;
        }
        active.remove(name);
        complete.insert(&package.name);
        Ok(())
    }

    let mut complete = BTreeSet::new();
    for name in requested {
        visit(catalog, name, &mut BTreeSet::new(), &mut complete)?;
    }
    // The catalog is in package order, so the first package whose
    // dependencies are all placed is the next one.
    let mut result = Vec::<String>::with_capacity(complete.len());
    while result.len() < complete.len() {
        let next = catalog
            .iter()
            .find(|package| {
                complete.contains(package.name.as_str())
                    && !result.contains(&package.name)
                    && package
                        .requires
                        .iter()
                        .all(|dependency| result.contains(&dependency.name))
            })
            .ok_or("patch dependency cycle")?;
        result.push(next.name.clone());
    }
    Ok(result)
}

/// The versioned file name of a module composed from `requested`: requested
/// packages first, then the packages they require, in resolved order.
pub fn composed_file_name(
    catalog: &[PatchPackage],
    requested: &[String],
) -> Result<String, String> {
    let ordered = resolve_dependencies(catalog, requested)?;
    let mut members = Vec::<&PatchPackage>::new();
    for name in requested.iter().chain(&ordered) {
        let package = package(catalog, name)?;
        if !members.iter().any(|member| member.name == package.name) {
            members.push(package);
        }
    }
    if members.is_empty() {
        return Err("composed bundle needs at least one patch name".into());
    }
    Ok(format!("{}.bin", stems(&members)))
}

fn stems(members: &[&PatchPackage]) -> String {
    members
        .iter()
        .map(|package| format!("{}-{}", package.name, package.version))
        .collect::<Vec<_>>()
        .join("-")
}

/// Validate a slot-to-effect map against a package catalog and return the
/// distinct selected effect package names in first-assignment order, after
/// the efx-loader router.
pub fn effect_replacement_packages(
    replacements: &[(String, String)],
    catalog: &[PatchPackage],
) -> Result<Vec<String>, String> {
    let mut slots = BTreeSet::new();
    let mut packages = Vec::new();
    if !replacements.is_empty() {
        package(catalog, EFFECT_REPLACEMENT_ROUTER_PACKAGE).map_err(|_| {
            format!(
                "missing effect replacement router package `{EFFECT_REPLACEMENT_ROUTER_PACKAGE}`"
            )
        })?;
        packages.push(EFFECT_REPLACEMENT_ROUTER_PACKAGE.to_owned());
    }
    for (slot, effect_id) in replacements {
        if !STOCK_EFFECT_SLOTS.contains(&slot.as_str()) {
            return Err(format!("unknown stock effect slot `{slot}`"));
        }
        if !slots.insert(slot) {
            return Err(format!(
                "stock effect slot `{slot}` has multiple replacements"
            ));
        }
        let package = catalog
            .iter()
            .find(|package| package.effects.iter().any(|effect| effect.id == *effect_id))
            .ok_or_else(|| format!("unknown effect implementation `{effect_id}`"))?;
        if !packages.contains(&package.name) {
            packages.push(package.name.clone());
        }
    }
    Ok(packages)
}

/// Whether a package is built only inside a firmware effect unit: the
/// effect router and the packages that implement effects. Every other patch
/// is compiled on its own.
pub fn builds_in_effect_unit(package: &PatchPackage) -> bool {
    package.name == EFFECT_REPLACEMENT_ROUTER_PACKAGE || !package.effects.is_empty()
}

/// Every non-empty effect map firmware can carry on `model`: each stock
/// slot keeps its effect or takes one an effect package installs in this
/// model's firmware, in a stable order.
pub fn firmware_effect_maps(catalog: &[PatchPackage], model: Model) -> Vec<Vec<(String, String)>> {
    let effects = catalog
        .iter()
        .filter(|package| package.firmware_models.contains(&model))
        .flat_map(|package| package.effects.iter().map(|effect| effect.id.clone()))
        .collect::<Vec<_>>();
    let mut maps = vec![Vec::new()];
    for slot in STOCK_EFFECT_SLOTS {
        let previous = maps.clone();
        for effect in &effects {
            maps.extend(previous.iter().map(|map| {
                let mut map = map.clone();
                map.push((slot.to_owned(), effect.clone()));
                map
            }));
        }
    }
    maps.retain(|map| !map.is_empty());
    maps
}

/// The name a firmware effect unit's payload length is recorded under:
/// `effects` and each `slot=effect`, in slot order.
pub fn effect_unit_label(replacements: &[(String, String)]) -> String {
    let mut assignments = replacements
        .iter()
        .map(|(slot, effect)| format!("{slot}={effect}"))
        .collect::<Vec<_>>();
    assignments.sort();
    std::iter::once("effects".to_owned())
        .chain(assignments)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The versioned file name of a composed effect-replacement map. Every
/// member, the efx-loader router included, is named with its version, so a
/// change to any of them gives a new file. Stock slots are written
/// explicitly so each supported mapping has a unique SD asset name.
pub fn effect_replacement_file_name(
    catalog: &[PatchPackage],
    replacements: &[(String, String)],
) -> Result<String, String> {
    let requested = effect_replacement_packages(replacements, catalog)?;
    if requested.is_empty() {
        return Err("effect replacement bundle needs at least one assigned effect".into());
    }
    let effects = resolve_dependencies(catalog, &requested)?
        .iter()
        .filter(|name| name.as_str() != EFFECT_REPLACEMENT_ROUTER_PACKAGE)
        .map(|name| package(catalog, name))
        .collect::<Result<Vec<_>, _>>()?;
    let router = package(catalog, EFFECT_REPLACEMENT_ROUTER_PACKAGE)?;
    let assignment = |slot: &str| {
        replacements
            .iter()
            .find(|(selected, _)| selected == slot)
            .map_or("stock", |(_, id)| id.as_str())
    };
    Ok(format!(
        "{}-{}-room-{}-spring-{}.bin",
        stems(&[router]),
        stems(&effects),
        assignment("room"),
        assignment("spring")
    ))
}

/// Every assignment of the catalog's effects to the stock slots that
/// replaces at least one slot, room-major, with effects by id.
pub fn effect_assignments(catalog: &[PatchPackage]) -> Vec<Vec<(String, String)>> {
    let mut effects = catalog
        .iter()
        .flat_map(|package| package.effects.iter().map(|effect| effect.id.as_str()))
        .collect::<Vec<_>>();
    effects.sort();
    let choices = std::iter::once(None)
        .chain(effects.into_iter().map(Some))
        .collect::<Vec<_>>();
    let mut assignments = Vec::new();
    for room in &choices {
        for spring in &choices {
            let assignment = STOCK_EFFECT_SLOTS
                .into_iter()
                .zip([room, spring])
                .filter_map(|(slot, effect)| effect.map(|id| (slot.to_owned(), id.to_owned())))
                .collect::<Vec<_>>();
            if !assignment.is_empty() {
                assignments.push(assignment);
            }
        }
    }
    assignments
}
