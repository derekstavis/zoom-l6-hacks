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
                        [--author GITHUB_USER] [--requires PACKAGE]...

Creates a regular firmware patch by default. Without --model, it selects
every model that supports the requested libraries and delivery mode.
Use --effect to create an L6max SD effect replacement.
Repeat --requires to bundle dependencies at their current catalog versions.
Library aliases are dialog (knob-dialog), config (config-loader), and
menu (menu-loader). Use --author to set GitHub attribution.";

struct Options {
    name: String,
    models: Option<Vec<Model>>,
    firmware: bool,
    module: bool,
    effect: bool,
    category: PatchCategory,
    author: String,
    requires: Vec<String>,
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
        let mut requires = Vec::new();
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--help" | "-h" => return Ok(None),
                "--model" => model = Some(value()?),
                "--delivery" => delivery = Some(value()?),
                "--category" => category = Some(value()?),
                "--author" => author = value()?,
                "--effect" => effect = true,
                "--requires" => requires.push(value()?),
                _ => return Err(format!("unknown l6patch new option {flag}\n\n{HELP}").into()),
            }
        }
        let models = match model.as_deref() {
            Some("both") => Some(Model::ALL.to_vec()),
            Some(value) => Some(vec![value.parse::<Model>()?]),
            None if effect => Some(vec![Model::L6max]),
            None => None,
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
        if effect
            && (models.as_deref() != Some(&[Model::L6max])
                || firmware
                || category != PatchCategory::Effects)
        {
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
            requires,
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

fn library_dependencies(
    packages: &[PatchPackage],
    options: &Options,
) -> Result<Vec<PatchDependency>, String> {
    let mut requires = Vec::<PatchDependency>::new();
    // The effect router uses the dialog display helpers with or without controls.
    let built_in = options.effect.then_some("knob-dialog");
    for name in built_in
        .into_iter()
        .chain(options.requires.iter().map(String::as_str))
    {
        let name = match name {
            "dialog" => "knob-dialog",
            "config" => "config-loader",
            "menu" => "menu-loader",
            name => name,
        };
        if requires.iter().any(|dependency| dependency.name == name) {
            continue;
        }
        let package = packages
            .iter()
            .find(|package| package.name == name && package.kind == PackageKind::Patch)
            .ok_or_else(|| format!("unknown patch dependency {name:?}; see l6patch catalog"))?;
        requires.push(PatchDependency {
            name: package.name.clone(),
            version: package.version.clone(),
        });
    }
    Ok(requires)
}

fn compatible_models(
    packages: &[PatchPackage],
    options: &Options,
    requires: &[PatchDependency],
) -> Result<Vec<Model>, String> {
    let requested = requires
        .iter()
        .map(|dependency| dependency.name.clone())
        .collect::<Vec<_>>();
    let resolved = catalog::resolve_selections(packages, &requested)?;
    let mut supported = Model::ALL.to_vec();
    for selection in resolved {
        let name = catalog::package_name(&selection);
        let package = packages
            .iter()
            .find(|package| package.name == name)
            .ok_or_else(|| format!("missing patch dependency {name:?}"))?;
        let features = catalog::selection_features(package, &selection)?;
        let supports = |model: &Model| {
            (!options.firmware || package.firmware_models.contains(model))
                && (!options.module || package.sd_card_models.contains(model))
                && features
                    .iter()
                    .all(|feature| feature.models.is_empty() || feature.models.contains(model))
        };
        if let Some(models) = &options.models
            && let Some(model) = models.iter().find(|model| !supports(model))
        {
            return Err(format!(
                "dependency {name:?} does not support {} with the requested delivery",
                model.label()
            ));
        }
        supported.retain(supports);
        if supported.is_empty() {
            return Err(format!(
                "dependency {name:?} leaves no compatible model for the requested delivery"
            ));
        }
    }
    Ok(options.models.clone().unwrap_or(supported))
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
    let requires = library_dependencies(&packages, options)?;
    let models = compatible_models(&packages, options, &requires)?;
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
        models: models.clone(),
        firmware_models: if options.firmware {
            models.clone()
        } else {
            vec![]
        },
        sd_card_models: if options.module {
            models.clone()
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
    if let Err(error) = write_package(&target, options, &models, &title, &manifest) {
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
    models: &[Model],
    title: &str,
    manifest: &str,
) -> std::io::Result<()> {
    let name = &options.name;
    let entry = format!("l6_scaffold_{}", name.replace('-', "_"));
    for model in models {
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
    let models = models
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
            for name in [
                "knob-dialog",
                "config-loader",
                "menu-loader",
                "patch-loader",
            ] {
                let directory = Path::new("patches").join(name);
                fs::create_dir_all(root.join(&directory)).unwrap();
                let manifest = directory.join("package.toml");
                fs::copy(
                    crate::prebuilt::repository().join(&manifest),
                    root.join(&manifest),
                )
                .unwrap();
            }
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
        let target = create(
            &checkout.0,
            &options(&["efx-sample", "--effect", "--requires", "dialog"]),
        )
        .unwrap();
        let package = manifest(&target);
        assert_eq!(package.sd_card_models, [Model::L6max]);
        assert!(package.firmware_models.is_empty());
        assert_eq!(package.effects[0].id, "sample");
        assert_eq!(package.requires.len(), 1);
        assert_eq!(package.requires[0].name, "knob-dialog");
        assert!(target.join("l6max/src/payload.rs").is_file());
        assert!(!target.join("l6max/linker").exists());
        assert!(create(&checkout.0, &options(&["sample", "--effect"])).is_err());
        assert!(!checkout.0.join("patches/sample").exists());
    }

    #[test]
    fn defaults_to_regular_firmware_even_with_an_effect_like_name() {
        let checkout = Checkout::new();
        let target = create(&checkout.0, &options(&["efx-demo"])).unwrap();
        let package = manifest(&target);
        assert_eq!(package.firmware_models, Model::ALL);
        assert!(package.sd_card_models.is_empty());
        assert!(package.effects.is_empty());
        assert!(package.requires.is_empty());
    }

    #[test]
    fn pins_libraries_and_uses_compatible_models() {
        let checkout = Checkout::new();
        let target = create(
            &checkout.0,
            &options(&[
                "library-client",
                "--requires",
                "dialog",
                "--requires",
                "knob-dialog",
                "--requires",
                "config",
                "--requires",
                "menu",
            ]),
        )
        .unwrap();
        let package = manifest(&target);
        assert_eq!(package.firmware_models, [Model::L6max]);
        assert!(package.effects.is_empty());
        assert!(!target.join("l6").exists());
        let bundled: Vec<_> = package
            .requires
            .iter()
            .map(|dep| dep.name.as_str())
            .collect();
        assert_eq!(bundled, ["knob-dialog", "config-loader", "menu-loader"]);
        for dependency in package.requires {
            let library = manifest(&checkout.0.join("patches").join(&dependency.name));
            assert_eq!(dependency.version, library.version);
        }
    }

    #[test]
    fn rejects_incompatible_libraries_before_creating_files() {
        let checkout = Checkout::new();
        for flags in [
            &["--model", "both", "--requires", "dialog"][..],
            &["--delivery", "both", "--requires", "menu"],
            &["--effect", "--requires", "config"],
            &["--requires", "missing"],
        ] {
            let mut args = vec!["library-client"];
            args.extend(flags);
            assert!(create(&checkout.0, &options(&args)).is_err(), "{flags:?}");
            assert!(!checkout.0.join("patches/library-client").exists());
        }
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
