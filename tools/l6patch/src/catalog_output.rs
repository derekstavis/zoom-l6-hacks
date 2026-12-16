//! Catalog facts for consumers, kept separate from build selection.
use crate::prebuilt::STOCK_EFFECT;
use l6fw::Model;
use patch_core::catalog::{
    EFFECT_REPLACEMENT_ROUTER_PACKAGE, PatchPackage, SD_PATCH_LOADER_PACKAGE, STOCK_EFFECT_SLOTS,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const EFFECT_MODEL: Model = Model::L6max;
const MODEL_GUIDES: &str = include_str!("../../../docs/guides/install/models.json");

fn relation(package: &PatchPackage, target: &str, kind: &str) -> Value {
    json!({ "from": package.name, "to": target, "kind": kind })
}

fn relationships(package: &PatchPackage, model: Option<Model>) -> Vec<Value> {
    let mut edges = Vec::new();
    for dependency in &package.requires {
        edges.push(relation(package, &dependency.name, "bundled"));
    }
    for feature in &package.features {
        let models = feature
            .models
            .iter()
            .map(|model| model.label())
            .collect::<Vec<_>>();
        for dependency in &feature.requires {
            let mut edge = relation(package, &dependency.name, "bundled");
            edge["when"] = json!({ "feature": feature.id });
            if !models.is_empty() {
                edge["when"]["models"] = json!(models);
            }
            edges.push(edge);
        }
    }
    for peer in &package.peers {
        let mut edge = relation(
            package,
            &peer.package,
            if peer.optional {
                "peer-optional"
            } else {
                "peer-required"
            },
        );
        edge["purpose"] = json!(peer.purpose);
        if !peer.models.is_empty() {
            edge["when"] = json!({ "models": peer.models.iter().map(|model| model.label()).collect::<Vec<_>>() });
        }
        edges.push(edge);
    }
    if !package.sd_card_models.is_empty() {
        let mut edge = relation(package, SD_PATCH_LOADER_PACKAGE, "installer-provided");
        edge["when"] = json!({
            "install_method": "sd-card",
            "models": package.sd_card_models.iter().map(|model| model.label()).collect::<Vec<_>>(),
        });
        edges.push(edge);
    }
    if !package.effects.is_empty() {
        edges.push(relation(
            package,
            EFFECT_REPLACEMENT_ROUTER_PACKAGE,
            "installer-provided",
        ));
    }
    edges.retain(|edge| {
        model.is_none_or(|model| {
            edge["when"]["models"].as_array().is_none_or(|models| {
                models
                    .iter()
                    .any(|value| value.as_str() == Some(model.label()))
            })
        })
    });
    edges
}

pub(crate) fn catalog(model: Option<Model>) -> Value {
    let guides: Value = serde_json::from_str(MODEL_GUIDES).expect("valid model guide JSON");
    let models = Model::ALL
        .into_iter()
        .filter(|entry| model.is_none_or(|m| m == *entry))
        .map(|model| {
            let id = model.label();
            let mut guide = guides
                .get(id)
                .unwrap_or_else(|| panic!("missing guide for {id}"))
                .clone();
            guide["id"] = json!(id);
            let slots = if model == EFFECT_MODEL {
                STOCK_EFFECT_SLOTS.as_slice()
            } else {
                &[]
            };
            guide["effect_slots"] = json!(
                slots
                    .iter()
                    .map(|slot| {
                        let label = format!("{}{}", slot[..1].to_uppercase(), &slot[1..]);
                        json!({ "id": slot, "label": label })
                    })
                    .collect::<Vec<_>>()
            );
            guide
        })
        .collect::<Vec<_>>();
    let packages = patch_core::patch_catalog()
        .iter()
        .filter(|package| model.is_none_or(|model| package.models.contains(&model)))
        .collect::<Vec<_>>();
    let names = packages
        .iter()
        .map(|package| package.name.as_str())
        .collect::<BTreeSet<_>>();
    let edges = packages
        .iter()
        .flat_map(|package| relationships(package, model))
        .filter(|edge| {
            edge["to"]
                .as_str()
                .is_some_and(|target| names.contains(target))
        })
        .collect::<Vec<_>>();
    let packages = packages
        .into_iter()
        .map(|package| {
            let mut entry = json!(package);
            entry["standalone"] = json!(package.visible_on_website());
            entry
        })
        .collect::<Vec<_>>();
    let effect_order = patch_core::patch_package(EFFECT_REPLACEMENT_ROUTER_PACKAGE)
        .expect("effect replacement router is in the catalog")
        .order;
    json!({
        "packages": packages, "relationships": edges, "models": models,
        "stock_effect": STOCK_EFFECT, "effect_bundle_order": effect_order,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_names_visibility_and_conditional_relationships() {
        let catalog = catalog(None);
        let packages = catalog["packages"].as_array().unwrap();
        let mut public = packages
            .iter()
            .filter(|package| package["standalone"] == true)
            .collect::<Vec<_>>();
        public.sort_by_key(|package| package["website_order"].as_u64().unwrap());
        let public = public
            .iter()
            .map(|package| package["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            public,
            [
                "knob-dialog",
                "din-mixer-control",
                "midi-sync",
                "midi-recorder",
                "rate-44k1hz",
                "looper"
            ]
        );
        assert!(packages.iter().any(|p| p["name"] == "menu-loader"
            && p["title"] == "Custom menus"
            && p["category"] == "system"));
        let edges = catalog["relationships"].as_array().unwrap();
        let has = |from: &str, to: &str, kind: &str| {
            edges
                .iter()
                .any(|edge| edge["from"] == from && edge["to"] == to && edge["kind"] == kind)
        };
        assert!(has("midi-sync", "menu-loader", "peer-optional"));
        assert!(!has("midi-sync", "menu-loader", "bundled"));
        assert!(has("efx-velvet", "efx-loader", "installer-provided"));
        assert!(edges.iter().any(|edge| edge["from"] == "knob-dialog"
            && edge["to"] == "patch-loader"
            && edge["when"]["install_method"] == "sd-card"));
        assert!(edges.iter().any(|edge| edge["from"] == "rate-44k1hz"
            && edge["to"] == "menu-loader"
            && edge["when"]["feature"] == "selectable-native"));
        assert!(
            !patch_core::resolve_patch_dependencies(&["midi-sync".into()])
                .unwrap()
                .iter()
                .any(|id| id == "menu-loader")
        );
    }
}
