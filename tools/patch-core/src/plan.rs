//! What one build installs: the requested patches, the effect map, and every
//! package they need, checked against the model and the way they are
//! delivered.
use l6fw::Model;

use crate::catalog::{
    self, EFFECT_REPLACEMENT_ROUTER_PACKAGE, PackageKind, PatchPackage,
    effect_replacement_file_name, effect_replacement_packages, normalized_selection, package_name,
    resolve_selections, selection_features,
};

/// How patches reach the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Applied to the firmware by `l6patch`.
    Firmware,
    /// Applied to the firmware by the browser patcher.
    Browser,
    /// One module on the SD card, loaded by the Patch loader.
    SdCard,
}

impl Delivery {
    fn models(self, package: &PatchPackage) -> &[Model] {
        match self {
            Delivery::Firmware => &package.firmware_models,
            Delivery::Browser => &package.wasm_models,
            Delivery::SdCard => &package.sd_card_models,
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Delivery::Firmware => "firmware",
            Delivery::Browser => "in the browser patcher",
            Delivery::SdCard => "SD cards",
        }
    }
}

/// A validated selection. Every package in it is a patch the model supports
/// for the delivery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub model: Model,
    pub delivery: Delivery,
    /// The patches asked for, then the packages the effect map needs.
    pub requested: Vec<String>,
    /// `requested` and everything it requires, in package order with every
    /// dependency before the patches that need it.
    pub patches: Vec<String>,
    /// `(stock_slot, effect_id)` pairs. An SD card module or a firmware
    /// build replaces effects; the browser patcher does not.
    pub effects: Vec<(String, String)>,
}

impl Plan {
    pub fn new(
        model: Model,
        delivery: Delivery,
        patches: &[String],
        effects: &[(String, String)],
    ) -> Result<Plan, String> {
        let catalog = crate::patch_catalog();
        if !effects.is_empty() && delivery == Delivery::Browser {
            return Err("effect replacements are not available in the browser patcher".into());
        }
        for name in patches {
            let selection = normalized_selection(catalog, name)?;
            let package = catalog::package(catalog, package_name(&selection))?;
            if !package.effects.is_empty() || package.name == EFFECT_REPLACEMENT_ROUTER_PACKAGE {
                return Err(format!(
                    "`{name}` is installed through the effect map; assign its effect to a slot"
                ));
            }
        }
        let mut requested = Vec::<String>::new();
        for name in patches
            .iter()
            .cloned()
            .chain(effect_replacement_packages(effects, catalog)?)
        {
            let name = normalized_selection(catalog, &name)?;
            if !requested.contains(&name) {
                requested.push(name);
            }
        }
        if requested.is_empty() && delivery == Delivery::SdCard {
            return Err("an SD card module needs at least one patch".into());
        }
        let resolved = resolve_selections(catalog, &requested)?;
        for name in &resolved {
            let package = catalog::package(catalog, package_name(name))?;
            if package.kind != PackageKind::Patch {
                return Err(format!("`{name}` is not a patch"));
            }
            if !delivery.models(package).contains(&model)
                || (delivery == Delivery::Browser
                    && package.wasm_dependency_only
                    && requested.contains(name))
                || selection_features(package, name)?
                    .iter()
                    .any(|f| !f.models.is_empty() && !f.models.contains(&model))
            {
                return Err(format!(
                    "patch `{name}` is not available for {} {}",
                    model.label(),
                    delivery.describe()
                ));
            }
        }
        Ok(Plan {
            model,
            delivery,
            requested,
            patches: resolved,
            effects: effects.to_vec(),
        })
    }

    /// The requested patches, then the packages only they require.
    pub fn members(&self) -> Vec<&str> {
        let mut members = Vec::<&str>::new();
        for name in self.requested.iter().chain(&self.patches) {
            if !members.contains(&name.as_str()) {
                members.push(name);
            }
        }
        members
    }

    /// The packages a firmware build compiles into one composed unit: the
    /// effect router, the selected effects and every package they require,
    /// in `patches` order. Empty without an effect map, and for an SD card
    /// module, which composes every patch.
    pub fn effect_unit(&self) -> Result<Vec<String>, String> {
        if self.effects.is_empty() || self.delivery == Delivery::SdCard {
            return Ok(Vec::new());
        }
        let catalog = crate::patch_catalog();
        let members = catalog::resolve_dependencies(
            catalog,
            &effect_replacement_packages(&self.effects, catalog)?,
        )?;
        Ok(self
            .patches
            .iter()
            .filter(|name| members.iter().any(|member| member == package_name(name)))
            .cloned()
            .collect())
    }

    /// The versioned name of the SD card module this plan builds.
    pub fn file_name(&self) -> Result<String, String> {
        let catalog = crate::patch_catalog();
        if self.delivery != Delivery::SdCard {
            return Err("only an SD card module has a file name".into());
        }
        if self.effects.is_empty() {
            catalog::composed_file_name(catalog, &self.requested)
        } else {
            effect_replacement_file_name(catalog, &self.effects)
        }
    }
}

/// Browser combinations, in catalog order, without ever combining two
/// alternatives of one package. Includes the empty loader-only profile.
pub fn browser_profiles(model: Model) -> Result<Vec<Vec<String>>, String> {
    let mut profiles = vec![vec![]];
    for name in crate::WASM_PATCHES {
        let package = crate::patch_package(name).unwrap();
        if !package.wasm_models.contains(&model) {
            continue;
        }
        let previous = profiles.clone();
        for selection in catalog::model_selections(package, model) {
            for prefix in &previous {
                let mut profile = prefix.clone();
                profile.push(selection.clone());
                // Don't offer profiles with dependencies unavailable for this model.
                if Plan::new(model, Delivery::Browser, &profile, &[]).is_ok() {
                    profiles.push(profile);
                }
            }
        }
    }
    Ok(profiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn select(model: Model, mode: &str) -> Result<Plan, String> {
        Plan::new(model, Delivery::Browser, &[mode.to_owned()], &[])
    }

    #[test]
    fn fixed_audio_does_not_pull_a_menu_or_preferences() {
        for model in Model::ALL {
            let plan = select(model, "rate-44k1hz").unwrap();
            assert_eq!(plan.patches, ["rate-44k1hz"]);
            assert_eq!(select(model, "rate-44k1hz+fixed-native").unwrap(), plan);
        }
    }

    #[test]
    fn selectable_audio_pulls_dependencies_and_is_l6max_only() {
        let selected = select(Model::L6max, "rate-44k1hz+selectable-native").unwrap();
        assert_eq!(
            selected.patches,
            [
                "menu-loader",
                "config-loader",
                "rate-44k1hz+selectable-native"
            ]
        );
        assert_eq!(select(Model::L6max, "rate-select").unwrap(), selected);
        assert!(select(Model::L6, "rate-44k1hz+selectable-native").is_err());
        assert!(select(Model::L6max, "config-loader").is_err());
    }

    #[test]
    fn invalid_or_multiple_selections_are_rejected() {
        assert!(select(Model::L6max, "rate-44k1hz+fixed-native+selectable-native").is_err());
        assert!(select(Model::L6max, "rate-44k1hz+bogus").is_err());
        assert!(
            Plan::new(
                Model::L6max,
                Delivery::Firmware,
                &["rate-44k1hz".into(), "rate-select".into()],
                &[],
            )
            .is_err()
        );
    }

    #[test]
    fn independent_feature_conflicts_and_both_dependency_scopes_apply() {
        let mut catalog = crate::patch_catalog().to_vec();
        let package = catalog
            .iter_mut()
            .find(|p| p.name == "rate-44k1hz")
            .unwrap();
        package.requires.push(catalog::PatchDependency {
            name: "midi-sync".into(),
            version: "1.0.0".into(),
        });
        package.features.push(catalog::PatchFeature {
            id: "extra".into(),
            label: "Extra".into(),
            description: None,
            group: None,
            models: vec![],
            requires: vec![],
            conflicts: vec!["selectable-native".into()],
            aliases: vec![],
        });
        assert!(
            catalog::choose_feature(package, "rate-44k1hz+extra", "selectable-native", true)
                .is_err()
        );
        assert!(catalog::choose_feature(package, "rate-44k1hz", "extra", true).is_ok());
        assert_eq!(
            resolve_selections(&catalog, &["rate-44k1hz".into()]).unwrap(),
            ["midi-sync", "rate-44k1hz"]
        );
        let result =
            resolve_selections(&catalog, &["rate-44k1hz+selectable-native".into()]).unwrap();
        for expected in ["midi-sync", "menu-loader", "config-loader"] {
            assert!(result.iter().any(|name| name == expected));
        }
    }
}
