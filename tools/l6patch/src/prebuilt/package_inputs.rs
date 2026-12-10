//! The package fields used by the builder and bundle composer. Do not hash
//! catalog presentation here. An effect title is different from a package
//! title because it is compiled into the generated effect router data.
use patch_core::catalog::{PackageFile, PatchPackage};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

pub(super) fn is_manifest(path: &Path) -> bool {
    let parts = path.components().collect::<Vec<_>>();
    parts.len() == 3 && parts[0].as_os_str() == "patches" && parts[2].as_os_str() == "package.toml"
}

pub(super) fn read(path: &Path, include_publication: bool) -> Result<Vec<u8>, String> {
    let contents =
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let file: PackageFile =
        toml::from_str(&contents).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut value = project(&file.into_package(), include_publication);
    value.sort_all_objects();
    serde_json::to_vec(&value).map_err(|error| format!("{}: {error}", path.display()))
}

pub(super) fn manifests(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(root.join("patches"))? {
        let path = entry?.path().join("package.toml");
        if path.is_file() {
            paths.push(path);
        }
    }
    Ok(paths)
}

fn project(package: &PatchPackage, include_publication: bool) -> Value {
    let labels = |models: &[l6fw::Model]| {
        models
            .iter()
            .map(|model| model.label())
            .collect::<BTreeSet<_>>()
    };
    let features = package
        .features
        .iter()
        .map(|feature| {
            json!({
                "id": feature.id,
                "group": feature.group,
                "models": labels(&feature.models),
                "requires": feature.requires,
                "conflicts": feature.conflicts,
                "aliases": feature.aliases,
            })
        })
        .collect::<Vec<_>>();
    let groups = package
        .feature_groups
        .iter()
        .map(|group| {
            json!({
                "id": group.id,
                "default": group.default,
                "selection": group.selection,
            })
        })
        .collect::<Vec<_>>();
    let effects = package
        .effects
        .iter()
        .map(|effect| {
            json!({
                "id": effect.id,
                "title": effect.title,
                "controls": effect.controls,
                "tap_action": effect.tap_action,
            })
        })
        .collect::<Vec<_>>();
    let mut value = json!({
        "name": package.name,
        "version": package.version,
        "kind": package.kind,
        "order": package.order,
        "models": labels(&package.models),
        "firmware_models": labels(&package.firmware_models),
        "sd_card_models": labels(&package.sd_card_models),
        "wasm_models": labels(&package.wasm_models),
        "wasm_dependency_only": package.wasm_dependency_only,
        "requires": package.requires,
        "features": features,
        "feature_groups": groups,
        "effects": effects,
    });
    if include_publication {
        let published_sd = package
            .website_sd_models
            .iter()
            .chain(&package.emulator_sd_models)
            .map(|model| model.label())
            .collect::<BTreeSet<_>>();
        value["published_sd_models"] = json!(published_sd);
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use patch_core::{PatchCategory, PatchDependency};

    #[test]
    fn display_metadata_is_not_a_build_or_accounting_input() {
        let baseline = patch_core::patch_package("rate-44k1hz").unwrap();
        let mut changed = baseline.clone();
        changed.title = "Different title".into();
        changed.summary = "Different summary".into();
        changed.category = Some(PatchCategory::System);
        changed.visible = !changed.visible;
        changed.website_order += 1;
        changed.features[0].label = "Different option label".into();
        assert_ne!(json!(baseline), json!(changed));
        for publication in [false, true] {
            assert_eq!(
                project(baseline, publication),
                project(&changed, publication)
            );
            changed.features[0].requires.push(PatchDependency {
                name: "menu-loader".into(),
                version: "1.0.0".into(),
            });
            assert_ne!(
                project(baseline, publication),
                project(&changed, publication)
            );
            changed.features[0].requires.pop();
        }
    }

    #[test]
    fn compiled_effect_titles_and_published_models_are_relevant_to_their_consumers() {
        let baseline = patch_core::patch_package("efx-velvet").unwrap();
        let mut changed = baseline.clone();
        changed.effects[0].title = "Different title on the mixer".into();
        for publication in [false, true] {
            assert_ne!(
                project(baseline, publication),
                project(&changed, publication)
            );
        }
        let baseline = patch_core::patch_package("knob-dialog").unwrap();
        let mut changed = baseline.clone();
        changed.website_sd_models.clear();
        changed.emulator_sd_models.clear();
        assert_ne!(project(baseline, true), project(&changed, true));
        assert_eq!(project(baseline, false), project(&changed, false));
    }
}
