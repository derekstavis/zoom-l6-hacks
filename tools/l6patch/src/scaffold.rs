//! Create an unpublished patch package with a starting payload and build notes.
use l6fw::Model;
use patch_core::catalog::{
    self, EffectPackage, PackageFile, PackageKind, PatchCategory, PatchDependency, PatchPackage,
    TapAction,
};
use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
};

const HELP: &str =
    "Usage: l6patch new NAME [--model l6|l6max|both] [--delivery firmware|module|both]
                        [--effect] [--category display|midi|effects|audio|system]
                        [--author GITHUB_USER]

Creates patches/NAME in this checkout. Defaults to both models and firmware
delivery. --effect defaults to an L6max SD module and takes no other model or
delivery. Use --author to set the package's GitHub attribution.";

struct Options {
    name: String,
    models: Vec<Model>,
    firmware: bool,
    module: bool,
    effect: bool,
    category: PatchCategory,
    author: String,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Self>, Box<dyn Error>> {
        let first = args.next().ok_or(HELP)?;
        if matches!(first.as_str(), "--help" | "-h") {
            return Ok(None);
        }
        validate_name(&first)?;
        let mut model = None;
        let mut delivery = None;
        let mut category = None;
        let mut author = "unassigned".to_owned();
        let mut effect = false;
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--help" | "-h" => return Ok(None),
                "--model" => model = Some(value()?),
                "--delivery" => delivery = Some(value()?),
                "--category" => category = Some(value()?),
                "--author" => author = value()?,
                "--effect" => effect = true,
                _ => return Err(format!("unknown l6patch new option {flag}\n\n{HELP}").into()),
            }
        }
        let models = match model
            .as_deref()
            .unwrap_or(if effect { "l6max" } else { "both" })
        {
            "both" => Model::ALL.to_vec(),
            value => vec![value.parse::<Model>()?],
        };
        let (firmware, module) =
            match delivery
                .as_deref()
                .unwrap_or(if effect { "module" } else { "firmware" })
            {
                "firmware" => (true, false),
                "module" => (false, true),
                "both" => (true, true),
                other => {
                    return Err(format!(
                        "unknown delivery {other:?}, use firmware, module or both"
                    )
                    .into());
                }
            };
        let category =
            match category
                .as_deref()
                .unwrap_or(if effect { "effects" } else { "system" })
            {
                "display" => PatchCategory::Display,
                "midi" => PatchCategory::Midi,
                "effects" => PatchCategory::Effects,
                "audio" => PatchCategory::Audio,
                "system" => PatchCategory::System,
                other => return Err(format!("unknown patch category {other:?}").into()),
            };
        if effect && (models != [Model::L6max] || firmware || category != PatchCategory::Effects) {
            return Err("--effect requires L6max, module delivery and the effects category".into());
        }
        if effect && effect_id(&first) == "stock" {
            return Err("stock is reserved for the built-in effect".into());
        }
        Ok(Some(Self {
            name: first,
            models,
            firmware,
            module,
            effect,
            category,
            author,
        }))
    }
}

fn validate_name(name: &str) -> Result<(), String> {
    // PatchRecord reserves 32 bytes including the NUL, and the composer uses
    // the name as a Rust module identifier with hyphens converted to underscores.
    const KEYWORDS: &str = "abstract as async await become box break const continue crate do dyn else enum extern false final fn for gen if impl in let loop macro match mod move mut override priv pub ref return self static struct super trait true try type unsafe unsized use virtual where while yield";
    if name.len() >= 32
        || !name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        || !name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
        || KEYWORDS.split_whitespace().any(|keyword| keyword == name)
    {
        Err("use a lowercase kebab-case patch name starting with a letter, up to 31 bytes, and avoid Rust keywords".into())
    } else {
        Ok(())
    }
}

fn effect_id(name: &str) -> &str {
    name.strip_prefix("efx-").unwrap_or(name)
}

pub(crate) fn run(args: impl Iterator<Item = String>) -> Result<(), Box<dyn Error>> {
    let Some(options) = Options::parse(args)? else {
        println!("{HELP}");
        return Ok(());
    };
    let root = crate::prebuilt::repository().canonicalize()?;
    let path = create(&root, &options)?;
    println!("Created {}", path.display());
    if options.author == "unassigned" {
        println!("Set the GitHub author in package.toml.");
    }
    println!("See docs/development.md in the new package for the build workflow.");
    Ok(())
}

fn create(root: &Path, options: &Options) -> Result<PathBuf, Box<dyn Error>> {
    let patches = root.join("patches");
    let target = patches.join(&options.name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(format!("{} already exists", target.display()).into());
    }
    let mut packages = Vec::new();
    for entry in fs::read_dir(&patches)? {
        let path = entry?.path().join("package.toml");
        if path.is_file() {
            let manifest: PackageFile = toml::from_str(&fs::read_to_string(&path)?)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            packages.push(manifest.into_package());
        }
    }
    if packages.iter().any(|package| {
        package
            .effects
            .iter()
            .any(|effect| effect.id == options.name)
            || (options.effect && package.name == effect_id(&options.name))
    }) {
        return Err(
            "the patch name or effect ID would conflict with an existing catalog entry".into(),
        );
    }
    let order = packages
        .iter()
        .map(|package| package.order)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("no available patch order")?;
    let mut title = options.name.replace('-', " ");
    title[..1].make_ascii_uppercase();
    let effects: Vec<EffectPackage> = if options.effect {
        vec![EffectPackage {
            id: effect_id(&options.name).into(),
            title: title.clone(),
            based_on: None,
            learn_more: None,
            controls: vec![],
            tap_action: TapAction::Stock,
        }]
    } else {
        vec![]
    };
    let requires = if options.effect {
        // The effect router shares Knob Dialog's display helpers, even for
        // replacements without a parameter editor.
        let dialog = packages
            .iter()
            .find(|package| package.name == "knob-dialog")
            .ok_or("effect scaffolds need the knob-dialog package")?;
        vec![PatchDependency {
            name: dialog.name.clone(),
            version: dialog.version.clone(),
        }]
    } else {
        vec![]
    };
    let package = PatchPackage {
        name: options.name.clone(),
        version: "0.1.0".into(),
        kind: PackageKind::Patch,
        experimental: true,
        category: Some(options.category),
        order,
        title: title.clone(),
        author: options.author.clone(),
        summary: format!("Experimental {title} patch."),
        description: "Describe the intended behavior and any model-specific limitations.".into(),
        models: options.models.clone(),
        firmware_models: if options.firmware {
            options.models.clone()
        } else {
            vec![]
        },
        sd_card_models: if options.module {
            options.models.clone()
        } else {
            vec![]
        },
        wasm_models: vec![],
        visible: false,
        website_order: order,
        website_sd_models: vec![],
        emulator_gui: false,
        emulator_order: order,
        emulator_sd_models: vec![],
        readme: "README.md".into(),
        demo_image: None,
        request_command: None,
        requires,
        peers: vec![],
        wasm_dependency_only: false,
        feature_groups: vec![],
        features: vec![],
        file_name: String::new(),
        effects: effects.clone(),
    };
    packages.push(package.clone());
    catalog::validate(&packages)?;

    let mut document = toml::Table::new();
    let mut metadata: toml::Table = toml::Value::try_from(package)?.try_into()?;
    metadata.remove("file_name");
    metadata.remove("effects");
    document.insert("package".into(), toml::Value::Table(metadata));
    if !effects.is_empty() {
        document.insert("effects".into(), toml::Value::try_from(effects)?);
    }
    let manifest = toml::to_string_pretty(&document)?;
    // create_dir reserves the name atomically. Write the manifest last so
    // catalog readers cannot see an incomplete package.
    fs::create_dir(&target).map_err(|error| format!("{}: {error}", target.display()))?;
    if let Err(error) = write_package(&target, options, &title, &manifest) {
        let cleanup = fs::remove_dir_all(&target);
        return Err(match cleanup {
            Ok(()) => format!("{}: {error}", target.display()),
            Err(cleanup_error) => format!(
                "{}: {error}. Could not remove incomplete scaffold: {cleanup_error}",
                target.display()
            ),
        }
        .into());
    }
    Ok(target)
}

fn write_package(
    target: &Path,
    options: &Options,
    title: &str,
    manifest: &str,
) -> std::io::Result<()> {
    let name = &options.name;
    let entry = format!("l6_scaffold_{}", name.replace('-', "_"));
    for model in &options.models {
        let model = target.join(model.name());
        fs::create_dir_all(model.join("src"))?;
        let payload = if options.effect {
            include_str!("scaffold/effect.rs").to_owned()
        } else if options.firmware {
            format!(
                "//! Starting payload. Add a guarded hook for the observed firmware path.\n\n#[unsafe(no_mangle)]\npub extern \"C\" fn {entry}() {{}}\n"
            )
        } else {
            "//! Starting payload. Add a hook on a dynamic dispatch site.\n".into()
        };
        fs::write(model.join("src/payload.rs"), payload)?;
        if options.firmware {
            fs::create_dir(model.join("linker"))?;
            let linker = include_str!("scaffold/link.ld").replace("SCAFFOLD_ENTRY", &entry);
            fs::write(model.join("linker/link.ld"), linker)?;
        }
    }
    let models = options
        .models
        .iter()
        .map(|model| model.label())
        .collect::<Vec<_>>()
        .join(", ");
    fs::write(
        target.join("README.md"),
        format!(
            "# {title}\n\nExperimental patch for {models}. Describe what it changes and how to use it.\n\n[Development notes](docs/development.md)\n"
        ),
    )?;
    fs::create_dir(target.join("docs"))?;
    let mut build = String::new();
    if options.firmware {
        build.push_str(&format!(
            "cargo l6patch firmware STOCK_DIR firmware-{name}-test --patch {name}\n"
        ));
    }
    if options.module {
        let selection = if options.effect {
            format!("--effect room={}", effect_id(name))
        } else {
            format!("--patch {name}")
        };
        build.push_str(&format!(
            "cargo l6patch module STOCK_DIR firmware-{name}-sd {selection}\n"
        ));
    }
    fs::write(
        target.join("docs/development.md"),
        format!(
            "# {title} development\n\nStart with the [patch authoring guide](../../../docs/development/creating-a-patch.md). Record the stock model and revision, hook or effect contract, and the scenario that checks the intended behavior.\n\nRun from the repository root with an unpacked stock package for the chosen model and a fresh output directory.\n\n```sh\n{build}```\n"
        ),
    )?;
    let pending_manifest = target.join(".package.toml.tmp");
    fs::write(&pending_manifest, manifest)?;
    fs::rename(pending_manifest, target.join("package.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Checkout(PathBuf);
    impl Checkout {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "l6patch-new-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&root).unwrap();
            fs::create_dir_all(root.join("patches/knob-dialog")).unwrap();
            fs::copy(
                crate::prebuilt::repository().join("patches/knob-dialog/package.toml"),
                root.join("patches/knob-dialog/package.toml"),
            )
            .unwrap();
            Self(root)
        }
    }

    impl Drop for Checkout {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn options(args: &[&str]) -> Options {
        Options::parse(args.iter().map(|arg| (*arg).into()))
            .unwrap()
            .unwrap()
    }

    fn manifest(target: &Path) -> PatchPackage {
        let text = fs::read_to_string(target.join("package.toml")).unwrap();
        toml::from_str::<PackageFile>(&text).unwrap().into_package()
    }

    #[test]
    fn scaffolds_both_models_and_preserves_an_existing_directory() {
        let checkout = Checkout::new();
        let options = options(&[
            "sample-patch",
            "--delivery",
            "both",
            "--author",
            "patch-author",
        ]);
        let target = create(&checkout.0, &options).unwrap();
        let package = manifest(&target);
        assert_eq!(package.firmware_models, Model::ALL);
        assert_eq!(package.sd_card_models, Model::ALL);
        assert!(package.experimental);
        assert!(!package.visible && package.wasm_models.is_empty());
        for model in Model::ALL {
            let profile = target.join(model.name());
            assert!(profile.join("src/payload.rs").is_file());
            assert!(profile.join("linker/link.ld").is_file());
        }
        let readme = target.join("README.md");
        fs::write(&readme, "Existing notes").unwrap();
        assert!(create(&checkout.0, &options).is_err());
        assert_eq!(fs::read_to_string(readme).unwrap(), "Existing notes");
    }

    #[test]
    fn scaffolds_an_l6max_effect_with_its_router_dependency() {
        let checkout = Checkout::new();
        let target = create(&checkout.0, &options(&["efx-sample", "--effect"])).unwrap();
        let package = manifest(&target);
        assert_eq!(package.sd_card_models, [Model::L6max]);
        assert!(package.firmware_models.is_empty());
        assert_eq!(package.effects[0].id, "sample");
        assert_eq!(package.requires[0].name, "knob-dialog");
        assert!(target.join("l6max/src/payload.rs").is_file());
        assert!(!target.join("l6max/linker").exists());
        assert!(create(&checkout.0, &options(&["sample", "--effect"])).is_err());
        assert!(!checkout.0.join("patches/sample").exists());
    }

    #[test]
    fn rejects_invalid_names_and_effect_modes() {
        for args in [
            &["../escape"][..],
            &["no--segments"][..],
            &["type"][..],
            &["a-name-with-too-many-bytes-for-the-record"][..],
            &["sample", "--effect", "--model", "l6"][..],
            &["sample", "--effect", "--delivery", "firmware"][..],
            &["efx-stock", "--effect"][..],
        ] {
            assert!(
                Options::parse(args.iter().map(|arg| (*arg).into())).is_err(),
                "{args:?}"
            );
        }
    }
}
