//! The patch tool: builds patched firmware and SD modules from stock
//! firmware, lists the patch catalog, and regenerates the prebuilt files.
//! Never edits its input.
mod catalog_output;
pub mod hook_report;
pub mod prebuilt;
mod scaffold;
use patch_compile::{
    FunctionHookSiteMetadata, HookRegistration, compile, compile_l6_patch_loader,
    compile_sd_relocatable_composed, compile_static_composed, compile_with_continuations,
    decode_thumb_bl_target, function_hook_sites, hook_registrations, symbol,
};
use patch_core::{
    compose::{Continuation, Image, Loader, LoaderHook, Unit, UnitHook, compose},
    verify_firmware_for,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};
#[derive(Debug)]
struct ResolvedHook {
    address: u32,
    symbol: String,
    target: u32,
    length: usize,
    absolute: bool,
    guard_sha256: String,
    continuation_site: Option<String>,
    continuation_handler: Option<String>,
}

fn resolve_compiled_hooks(
    firmware: &[u8],
    firmware_base: u32,
    symbols: &str,
    sites: &[FunctionHookSiteMetadata],
    registrations: &[HookRegistration],
) -> Result<Vec<ResolvedHook>, Box<dyn std::error::Error>> {
    let mut hooks = Vec::new();
    let mut call_dispatch_sites = std::collections::BTreeSet::new();
    for registration in registrations {
        if let HookRegistration::CallPre { function, .. }
        | HookRegistration::CallPost { function, .. } = registration
        {
            if !call_dispatch_sites.insert(function.as_str()) {
                continue;
            }
            let site = sites
                .iter()
                .find(|candidate| candidate.name == *function)
                .ok_or_else(|| {
                    format!("call hook function {function} is absent from define_function_hooks!")
                })?;
            let length = usize::from(site.displaced_len);
            let offset = usize::try_from(
                site.address
                    .checked_sub(firmware_base)
                    .ok_or("hook before firmware")?,
            )?;
            let region = firmware
                .get(offset..offset.checked_add(length).ok_or("hook length overflow")?)
                .ok_or_else(|| format!("hook region outside firmware at {:#x}", site.address))?;
            let guard_sha256 = format!("{:x}", Sha256::digest(region));
            if guard_sha256 != site.guard_sha256 {
                return Err(format!("function hook guard failed: {function}").into());
            }
            hooks.push(ResolvedHook {
                address: site.address,
                symbol: format!("call_dispatch:{function}"),
                target: symbol(symbols, &format!("__l6_call_dispatch_{function}"))?,
                length,
                absolute: false,
                guard_sha256,
                continuation_site: Some(function.clone()),
                continuation_handler: None,
            });
            continue;
        }
        let (site_name, address, handler, target_symbol) = match registration {
            HookRegistration::Entry { site, handler } => {
                let site = sites
                    .iter()
                    .find(|candidate| candidate.name == *site)
                    .ok_or_else(|| {
                        format!("entry hook {site} is absent from define_function_hooks!")
                    })?;
                (site.name.as_str(), site.address, handler, handler.clone())
            }
            HookRegistration::Offset {
                function,
                offset,
                handler,
                ..
            } => {
                let site = sites
                    .iter()
                    .find(|candidate| candidate.name == *function)
                    .ok_or_else(|| {
                        format!(
                            "offset hook function {function} is absent from define_function_hooks!"
                        )
                    })?;
                let address = site
                    .address
                    .checked_add(*offset)
                    .ok_or("offset hook address overflow")?;
                (
                    site.name.as_str(),
                    address,
                    handler,
                    format!("__l6_offset_veneer_{handler}"),
                )
            }
            HookRegistration::CallPre { .. } | HookRegistration::CallPost { .. } => unreachable!(),
        };
        let site = sites
            .iter()
            .find(|candidate| candidate.name == site_name)
            .ok_or_else(|| {
                format!("hook site {site_name} is absent from define_function_hooks!")
            })?;
        let length = match registration {
            HookRegistration::Offset { displaced_len, .. } => usize::from(*displaced_len),
            _ => usize::from(site.displaced_len),
        };
        let offset = usize::try_from(
            address
                .checked_sub(firmware_base)
                .ok_or("hook before firmware")?,
        )?;
        let region = firmware
            .get(offset..offset.checked_add(length).ok_or("hook length overflow")?)
            .ok_or_else(|| format!("hook region outside firmware at {address:#x}"))?;
        let guard_sha256 = format!("{:x}", Sha256::digest(region));
        match registration {
            HookRegistration::Entry { .. } if guard_sha256 != site.guard_sha256 => {
                return Err(format!("function hook guard failed: {site_name}").into());
            }
            HookRegistration::Offset {
                guard_sha256: expected,
                ..
            } if guard_sha256 != *expected => {
                return Err(
                    format!("offset hook guard failed: {site_name} at {address:#x}").into(),
                );
            }
            _ => {}
        }
        hooks.push(ResolvedHook {
            address,
            symbol: handler.clone(),
            target: symbol(symbols, &target_symbol)?,
            length,
            absolute: matches!(registration, HookRegistration::Entry { .. }) && site.absolute(),
            guard_sha256,
            continuation_site: match registration {
                HookRegistration::Entry { site, .. } => Some(site.clone()),
                HookRegistration::Offset { .. } => None,
                HookRegistration::CallPre { .. } | HookRegistration::CallPost { .. } => {
                    unreachable!()
                }
            },
            continuation_handler: match registration {
                HookRegistration::Entry { handler, .. } => Some(handler.clone()),
                HookRegistration::Offset { .. } => None,
                HookRegistration::CallPre { .. } | HookRegistration::CallPost { .. } => {
                    unreachable!()
                }
            },
        });
    }
    Ok(hooks)
}
/// Name of the composed firmware unit that holds the effect router, the
/// selected effects and the packages they require.
pub const EFFECT_UNIT_NAME: &str = "effect-replacements";

/// Build target selected for a patch package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildMode {
    Firmware,
    /// One composed SD module.
    Module,
    PatchLoader,
}

/// Request for the shared patch builder.
pub struct BuildRequest {
    pub source: PathBuf,
    pub output: PathBuf,
    pub patches: Vec<String>,
    pub effect_replacements: Vec<(String, String)>,
    pub version: Option<String>,
    pub mode: BuildMode,
}

/// Each patch's source root for `model`: its model directory when it has
/// one, else the package root.
fn patch_roots(model: l6fw::Model, patches: &[String]) -> std::io::Result<Vec<PathBuf>> {
    patches
        .iter()
        .map(|name| {
            let patch_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../patches")
                .join(patch_core::catalog::package_name(name));
            let model_root = patch_root.join(model.name());
            let patch_root = if model_root.join("src/payload.rs").is_file() {
                model_root
            } else {
                patch_root
            };
            if !patch_root.join("src/payload.rs").is_file() {
                let model_name = model.label();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("patch `{name}` has no {model_name} implementation"),
                ));
            }
            patch_root.canonicalize()
        })
        .collect()
}

/// Static units in placement order. Each patch is its own unit, except the
/// effect router, the selected effects and the packages they require, which
/// share one composed unit placed where its first member would be.
fn unit_members(
    plan: &patch_core::Plan,
    patches: &[String],
    roots: &[PathBuf],
) -> Result<Vec<(String, Vec<(String, PathBuf)>)>, Box<dyn std::error::Error>> {
    let effect_unit = plan.effect_unit()?;
    let mut unit_members = Vec::<(String, Vec<(String, PathBuf)>)>::new();
    for (name, root) in patches.iter().zip(roots) {
        if !effect_unit.contains(name) {
            unit_members.push((name.clone(), vec![(name.clone(), root.clone())]));
        } else if let Some((_, members)) = unit_members
            .iter_mut()
            .find(|(unit, _)| unit == EFFECT_UNIT_NAME)
        {
            members.push((name.clone(), root.clone()));
        } else {
            unit_members.push((
                EFFECT_UNIT_NAME.to_owned(),
                vec![(name.clone(), root.clone())],
            ));
        }
    }
    Ok(unit_members)
}

/// Request for a host-emulator build: the wasm units a firmware or module
/// build would place, with no firmware needed.
pub struct HleRequest {
    pub model: l6fw::Model,
    pub output: PathBuf,
    pub patches: Vec<String>,
    pub effect_replacements: Vec<(String, String)>,
    pub mode: BuildMode,
    /// The module slot of the first unit; later units take the next slots.
    pub first_slot: u32,
}

/// Build `request`'s units for l6-host-hle into `<output>/hle/` and write
/// `hle/manifest.json`, which lists firmware units in placement order or the
/// SD module and the card file it stands in for.
pub fn build_hle(request: HleRequest) -> Result<(), Box<dyn std::error::Error>> {
    use patch_compile::hle::{Unit as HleUnit, compile_unit};
    let model = request.model;
    let plan = plan(
        model,
        request.mode,
        &request.patches,
        &request.effect_replacements,
    )?;
    let patches = plan.patches.clone();
    let roots = patch_roots(model, &patches)?;
    fs::create_dir_all(&request.output)?;
    let output = request.output.canonicalize()?;
    let manifest = if request.mode == BuildMode::Module {
        let root_refs = patches
            .iter()
            .zip(&roots)
            .map(|(name, root)| (name.as_str(), root.as_path()))
            .collect::<Vec<_>>();
        let link_name = "composed-patches";
        let unit = HleUnit::Module {
            roots: &root_refs,
            effect_replacements: &request.effect_replacements,
        };
        compile_unit(model, unit, &output, link_name, request.first_slot)?;
        serde_json::json!({
            "model": model.name(),
            "modules": [{
                "file": format!("PATCHES/{}", plan.file_name()?),
                "members": patches,
                "wasm": format!("{link_name}.wasm"),
            }],
        })
    } else {
        let mut units = Vec::new();
        let mut slot = request.first_slot;
        if request.mode == BuildMode::PatchLoader {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../patches/patch-loader")
                .canonicalize()?;
            compile_unit(
                model,
                HleUnit::Single { root: &root },
                &output,
                "patch-loader",
                slot,
            )?;
            slot += 1;
            units.push(serde_json::json!({
                "name": "patch-loader",
                "members": ["patch-loader"],
                "wasm": "patch-loader.wasm",
            }));
        }
        for (name, members) in unit_members(&plan, &patches, &roots)? {
            let member_roots = members
                .iter()
                .map(|(member, root)| (member.as_str(), root.as_path()))
                .collect::<Vec<_>>();
            let unit = if name == EFFECT_UNIT_NAME {
                HleUnit::Composed {
                    roots: &member_roots,
                    effect_replacements: &request.effect_replacements,
                }
            } else {
                HleUnit::Single {
                    root: &members[0].1,
                }
            };
            compile_unit(model, unit, &output, &name, slot)?;
            slot += 1;
            units.push(serde_json::json!({
                "name": name,
                "members": members.iter().map(|(member, _)| member).collect::<Vec<_>>(),
                "wasm": format!("{name}.wasm"),
            }));
        }
        serde_json::json!({ "model": model.name(), "units": units })
    };
    fs::write(
        output.join("hle/manifest.json"),
        serde_json::to_string_pretty(&manifest)? + "\n",
    )?;
    Ok(())
}

/// Run the command-line interface using process arguments.
#[derive(clap::Parser)]
#[command(about = "Build, inspect and scaffold LiveTrak patches")]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(clap::Subcommand)]
enum CliCommand {
    /// Build a firmware update from an unpacked stock package.
    Firmware {
        #[command(flatten)]
        build: BuildArgs,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        loader: bool,
        #[arg(long, value_name = "SLOT=ID", value_parser = effect_assignment)]
        effect: Vec<(String, String)>,
    },
    /// Build one hosted SD module.
    Module {
        #[command(flatten)]
        build: BuildArgs,
        #[arg(long, value_name = "SLOT=ID", value_parser = effect_assignment)]
        effect: Vec<(String, String)>,
    },
    /// Build patches for the host emulator (l6-host-hle). Needs no firmware.
    Hle(HleArgs),
    /// List catalog entries.
    Catalog {
        #[arg(long)]
        model: Option<l6fw::Model>,
        #[arg(long, default_value = "text", value_parser = ["text", "json"])]
        format: String,
    },
    /// Scaffold a patch package.
    New(scaffold::NewArgs),
    /// Generate or validate shipped patches.
    Prebuilt(PrebuiltArgs),
}

#[derive(clap::Args)]
struct BuildArgs {
    stock_dir: PathBuf,
    output_dir: PathBuf,
    #[arg(long, value_name = "NAME")]
    patch: Vec<String>,
}

#[derive(clap::Args)]
struct HleArgs {
    output_dir: PathBuf,
    #[arg(long, default_value = "l6max")]
    model: l6fw::Model,
    #[arg(long, value_name = "NAME")]
    patch: Vec<String>,
    /// Firmware units behind the Patch loader, as `firmware --loader` builds.
    #[arg(long, conflicts_with = "module")]
    loader: bool,
    /// One SD module, as `module` builds.
    #[arg(long)]
    module: bool,
    #[arg(long, value_name = "SLOT=ID", value_parser = effect_assignment)]
    effect: Vec<(String, String)>,
    /// The first module slot the units use.
    #[arg(long, default_value_t = 0)]
    slot: u32,
}

#[derive(clap::Args)]
struct PrebuiltArgs {
    #[arg(long)]
    config: Option<PathBuf>,
    #[arg(long)]
    l6max: Option<PathBuf>,
    #[arg(long)]
    l6: Option<PathBuf>,
    #[arg(long, conflicts_with = "skip_accounting")]
    check: bool,
    #[arg(long)]
    skip_accounting: bool,
}

fn effect_assignment(value: &str) -> Result<(String, String), String> {
    value
        .split_once('=')
        .filter(|(slot, id)| !slot.is_empty() && !id.is_empty())
        .map(|(slot, id)| (slot.to_owned(), id.to_owned()))
        .ok_or_else(|| "--effect takes SLOT=ID".into())
}

pub fn run_cli() -> Result<(), Box<dyn std::error::Error>> {
    use clap::Parser;
    match Cli::parse().command {
        CliCommand::Firmware {
            build: args,
            version,
            loader,
            effect,
        } => build(BuildRequest {
            source: args.stock_dir,
            output: args.output_dir,
            patches: args.patch,
            effect_replacements: effect,
            version,
            mode: if loader {
                BuildMode::PatchLoader
            } else {
                BuildMode::Firmware
            },
        }),
        CliCommand::Module {
            build: args,
            effect,
        } => build(BuildRequest {
            source: args.stock_dir,
            output: args.output_dir,
            patches: args.patch,
            effect_replacements: effect,
            version: None,
            mode: BuildMode::Module,
        }),
        CliCommand::Hle(args) => build_hle(HleRequest {
            model: args.model,
            output: args.output_dir,
            patches: args.patch,
            effect_replacements: args.effect,
            mode: if args.module {
                BuildMode::Module
            } else if args.loader {
                BuildMode::PatchLoader
            } else {
                BuildMode::Firmware
            },
            first_slot: args.slot,
        }),
        CliCommand::Catalog { model, format } => catalog(model, format == "json"),
        CliCommand::New(args) => scaffold::run(args),
        CliCommand::Prebuilt(args) => prebuilt(args),
    }
}

fn catalog(model: Option<l6fw::Model>, json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let packages = patch_core::patch_catalog()
        .iter()
        .filter(|package| model.is_none_or(|model| package.models.contains(&model)));
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&catalog_output::catalog(model))?
        );
        return Ok(());
    }
    let labels = |models: &[l6fw::Model]| {
        models
            .iter()
            .map(|model| model.label())
            .collect::<Vec<_>>()
            .join(",")
    };
    for package in packages {
        let mut delivery = Vec::new();
        if !package.firmware_models.is_empty() {
            delivery.push(format!("firmware {}", labels(&package.firmware_models)));
        }
        if !package.sd_card_models.is_empty() {
            delivery.push(format!("module {}", labels(&package.sd_card_models)));
        }
        // Effect packages are installed through `--effect`, not `--patch`.
        let kind = match package.kind {
            patch_core::PackageKind::Loader => "loader",
            patch_core::PackageKind::Patch
                if !package.effects.is_empty()
                    || package.name == patch_core::EFFECT_REPLACEMENT_ROUTER_PACKAGE =>
            {
                "effect"
            }
            patch_core::PackageKind::Patch => "patch",
        };
        println!(
            "{:<20} {:<8} {:<8} {}",
            package.name,
            package.version,
            kind,
            delivery.join("; ")
        );
    }
    Ok(())
}

fn prebuilt(args: PrebuiltArgs) -> Result<(), Box<dyn std::error::Error>> {
    let PrebuiltArgs {
        config,
        l6max,
        l6,
        check,
        skip_accounting,
    } = args;
    if check {
        prebuilt::check()?;
        println!("The prebuilt files match the current sources.");
        return Ok(());
    }
    let stock = match (config, l6max, l6) {
        (None, Some(l6max), Some(l6)) => prebuilt::Stock::Unpacked { l6max, l6 },
        (config, None, None) => prebuilt::Stock::Config(
            config.unwrap_or_else(|| prebuilt::repository().join("config.toml")),
        ),
        _ => return Err("pass --config, or both --l6max and --l6".into()),
    };
    prebuilt::generate(stock, skip_accounting)
}

/// What a build of `patches` composes: the requested patches, with the
/// model's default when a firmware build names none, and their dependencies.
fn plan(
    model: l6fw::Model,
    mode: BuildMode,
    patches: &[String],
    effect_replacements: &[(String, String)],
) -> Result<patch_core::Plan, String> {
    let delivery = if mode == BuildMode::Module {
        patch_core::Delivery::SdCard
    } else {
        patch_core::Delivery::Firmware
    };
    let default_build =
        patches.is_empty() && effect_replacements.is_empty() && mode == BuildMode::Firmware;
    let requested = match model {
        l6fw::Model::L6 if default_build => vec!["midi-sync".to_owned()],
        l6fw::Model::L6max if default_build => vec!["knob-dialog".to_owned()],
        _ => patches.to_vec(),
    };
    patch_core::Plan::new(model, delivery, &requested, effect_replacements)
}

/// The patch packages a build compiles, by directory name under `patches/`:
/// what [`build`] reads besides the sources every build shares. See
/// [`prebuilt::Sources`].
pub fn compiled_packages(
    model: l6fw::Model,
    mode: BuildMode,
    patches: &[String],
    effect_replacements: &[(String, String)],
) -> Result<Vec<String>, String> {
    let mut packages = plan(model, mode, patches, effect_replacements)?
        .patches
        .iter()
        .map(|name| patch_core::catalog::package_name(name).to_owned())
        .collect::<Vec<_>>();
    if mode == BuildMode::PatchLoader {
        packages.push("patch-loader".into());
    }
    packages.sort();
    packages.dedup();
    Ok(packages)
}

/// Build firmware or SD patch artifacts directly, without spawning the CLI.
pub fn build(options: BuildRequest) -> Result<(), Box<dyn std::error::Error>> {
    let source = options.source.canonicalize()?;
    if options.output.exists() {
        return Err("output must be a new directory".into());
    }
    let mut firmware = fs::read(source.join("main_firmware.bin"))?;
    let stock_firmware = firmware.clone();
    let original_length = firmware.len();
    let model = l6fw::model_from_main(&firmware)?;
    let (firmware_base, slot_end) = (model.main_base(), model.slot_end());
    let (resident_limit, reserve_end) = model.sd_loader_limits();
    let plan = plan(
        model,
        options.mode,
        &options.patches,
        &options.effect_replacements,
    )?;
    let patches = plan.patches.clone();
    let version = match options.version {
        Some(version) => parse_version(&version)?,
        None => model.patched_version(),
    };
    verify_firmware_for(model, &firmware)?;
    let digest = format!("{:x}", Sha256::digest(&firmware));
    // Validate every hook region before compiling or modifying the output image.
    let roots = patch_roots(model, &patches)?;
    if options.mode == BuildMode::Module {
        fs::create_dir_all(&options.output)?;
        let output = options.output.canonicalize()?;
        let patch_dir = output.join("PATCHES");
        fs::create_dir_all(&patch_dir)?;

        // Dependencies run before their dependents, followed by the user's
        // requested patch order. That order defines same-site hook chains.
        let module_roots = patches.iter().zip(&roots).collect::<Vec<_>>();
        let root_refs = module_roots
            .iter()
            .map(|(name, root)| (name.as_str(), root.as_path()))
            .collect::<Vec<_>>();
        let bundle_name = plan.members().join("-");
        let link_name = "composed-patches";
        let (module, memory_len, symbols, relocations) = compile_sd_relocatable_composed(
            &source,
            &root_refs,
            &options.effect_replacements,
            &output,
            link_name,
            0,
        )?;
        let sites = function_hook_sites(&output.join(format!("{link_name}.payload.elf")))?;
        let registrations = hook_registrations(&symbols)?;
        let firmware_base = model.main_base();
        let image = fs::read(source.join("main_firmware.bin"))?;
        let mut handlers = Vec::with_capacity(registrations.len());
        let mut pass_through = Vec::with_capacity(registrations.len());
        for registration in &registrations {
            let (site_name, handler_symbol, continuation_handler) = match registration {
                HookRegistration::Entry { site, handler } => {
                    (site.as_str(), handler.clone(), handler.clone())
                }
                HookRegistration::CallPre {
                    function,
                    address,
                    handler,
                    ..
                }
                | HookRegistration::CallPost {
                    function,
                    address,
                    handler,
                    ..
                } => {
                    let target = decode_thumb_bl_target(&image, firmware_base, *address)?;
                    let function_site = sites
                        .iter()
                        .find(|site| site.name == *function)
                        .ok_or_else(|| {
                            format!("call hook function {function} is missing from define_function_hooks!")
                        })?;
                    if target != function_site.address {
                        return Err(format!(
                            "dynamic call hook at {address:#x} targets {target:#x}, expected {} at {:#x}",
                            function, function_site.address
                        )
                        .into());
                    }
                    let phase = match registration {
                        HookRegistration::CallPre { .. } => "pre",
                        HookRegistration::CallPost { .. } => "post",
                        _ => unreachable!(),
                    };
                    (
                        function.as_str(),
                        format!("__l6_dynamic_call_{phase}_{handler}"),
                        handler.clone(),
                    )
                }
                HookRegistration::Offset { .. } => {
                    return Err("function-offset hooks are static-only".into());
                }
            };
            let site = sites
                .iter()
                .find(|site| site.name == site_name && site.dynamic_dispatch)
                .ok_or_else(|| format!("dynamic hook {site_name} is not a dynamic catalog site"))?;
            let next_slot = symbol(
                &symbols,
                &format!("dynamic_next_{}_{}_slot", site.name, continuation_handler),
            )?;
            handlers.push((site.address, symbol(&symbols, &handler_symbol)?, next_slot));
            pass_through.push(symbol(
                &symbols,
                &format!("original_{}_{}", site.name, continuation_handler),
            )?);
        }
        let sd_module = patch_abi::dynamic::Module {
            code: module,
            memory_len,
            hooks: handlers
                .iter()
                .map(
                    |&(address, entry_offset, next_slot_offset)| patch_abi::dynamic::Hook {
                        address,
                        entry_offset,
                        next_slot_offset,
                    },
                )
                .collect(),
            relocations,
        };
        let file = sd_module.encode()?;
        let filename = plan.file_name()?;
        fs::write(patch_dir.join(&filename), &file)?;
        let report_patch = serde_json::json!({
            "name": bundle_name,
            "members": patches,
            "effect_replacements": options.effect_replacements.iter().map(|(slot, id)| (slot, id)).collect::<std::collections::BTreeMap<_, _>>(),
            "file": format!("PATCHES/{filename}"),
            "payload_length": sd_module.code.len(),
            "memory_length": memory_len,
            "relocation_count": sd_module.relocations.len(),
            "exports": exported_symbol_offsets(&symbols),
            "writable_data": {
                "offset": symbol(&symbols, "__module_data_start")?,
                "length": symbol(&symbols, "__module_data_end")?
                    .checked_sub(symbol(&symbols, "__module_data_start")?)
                    .ok_or("writable data range underflow")?,
            },
            "pass_through_entry_offsets": pass_through,
            "hooks": handlers.iter().map(|(address, offset, next_offset)| serde_json::json!({"address":format!("{address:#x}"),"entry_offset":offset,"next_slot_offset":next_offset})).collect::<Vec<_>>(),
            "file_length": file.len(),
        });
        let report = serde_json::json!({
            "version": patch_abi::dynamic::FORMAT_VERSION,
            "loader_abi": patch_abi::dynamic::LOADER_ABI,
            "model": model.label(),
            "source_sha256": digest,
            "patches": [report_patch],
        });
        fs::write(
            output.join("patch.json"),
            serde_json::to_vec_pretty(&report)?,
        )?;
        println!("Wrote one composed module under {}", patch_dir.display());
        return Ok(());
    }
    fs::create_dir_all(&options.output)?;
    let output = options.output.canonicalize()?;
    let padding = fs::read(source.join("padding_before_secondary.bin"))?;
    // Payloads are placed back to back, each aligned to 16 bytes.
    let mut end = model.first_payload(original_length);
    let initial_payload = end;
    let mut applied = Vec::new();
    let mut loader = None;
    if options.mode == BuildMode::PatchLoader {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../patches/patch-loader")
            .canonicalize()?;
        let (payload, symbols) = if model == l6fw::Model::L6 {
            compile_l6_patch_loader(&source, &root, &output, "patch-loader", end, &[])?
        } else {
            compile_with_continuations(&source, &root, &[], &output, "patch-loader", end)?
        };
        let catalog = function_hook_sites(&output.join("patch-loader.payload.elf"))?;
        let registrations = hook_registrations(&symbols)?;
        let hooks = resolve_compiled_hooks(
            &stock_firmware,
            firmware_base,
            &symbols,
            &catalog,
            &registrations,
        )?;
        let installed_hooks = hooks
            .iter()
            .map(|hook| {
                serde_json::json!({
                    "address": hook.address,
                    "symbol": hook.symbol,
                    "target": hook.target,
                    "displaced_length": hook.length,
                    "displaced_sha256": hook.guard_sha256,
                })
            })
            .collect::<Vec<_>>();
        let mut loader_hooks = hooks
            .iter()
            .map(|hook| LoaderHook {
                address: hook.address,
                target: hook.target,
                length: hook.length,
                dispatch: false,
            })
            .collect::<Vec<_>>();
        let mut dispatch_sites = Vec::new();
        for site in catalog.iter().filter(|site| site.dynamic_dispatch) {
            let address = site.address;
            let length = usize::from(site.displaced_len);
            let offset = usize::try_from(
                address
                    .checked_sub(firmware_base)
                    .ok_or("hook before firmware")?,
            )?;
            let region = stock_firmware
                .get(offset..offset.checked_add(length).ok_or("hook length overflow")?)
                .ok_or_else(|| format!("function hook outside firmware at {address:#x}"))?;
            if format!("{:x}", Sha256::digest(region)) != site.guard_sha256 {
                return Err(format!("function hook guard failed: {}", site.name).into());
            }
            let dispatch = symbol(&symbols, &format!("dispatch_{}", site.name))?;
            let fallback = symbol(&symbols, &format!("original_{}", site.name))?;
            loader_hooks.push(LoaderHook {
                address,
                target: dispatch,
                length,
                dispatch: true,
            });
            dispatch_sites.push(serde_json::json!({"address":address,"target":dispatch,"fallback":fallback,"length":length,"function":site.name}));
        }
        applied.push(serde_json::json!({"name":"patch-loader", "payload_address":format!("{end:#x}"), "payload_length":payload.len(), "hooks":installed_hooks, "original_midi_in":format!("{:#x}", symbol(&symbols, "original_midi_in")?)}));
        applied.push(serde_json::json!({"name":"dynamic-dispatch", "sites":dispatch_sites}));
        let loader_base = end;
        end = (end + payload.len() as u32 + 15) & !15;
        loader = Some(Loader {
            base: loader_base,
            payload,
            hooks: loader_hooks,
            identity: symbol(&symbols, patch_compile::PATCH_INFO_SYMBOL)?,
            resident_limit,
            reserve_end,
        });
    }
    // Each patch is its own unit, except the effect router, the selected
    // effects and the packages they require, which share one composed unit
    // placed where its first member would be.
    let unit_members = unit_members(&plan, &patches, &roots)?;
    let mut units = Vec::new();
    let mut compiled = Vec::new();
    let mut base = end;
    for (name, members) in &unit_members {
        let (payload, symbols) = if name == EFFECT_UNIT_NAME {
            let member_roots = members
                .iter()
                .map(|(member, root)| (member.as_str(), root.as_path()))
                .collect::<Vec<_>>();
            compile_static_composed(
                &source,
                &member_roots,
                &options.effect_replacements,
                &output,
                name,
                base,
            )?
        } else {
            compile(&source, &members[0].1, &output, name, base)?
        };
        let elf = output.join(format!("{name}.payload.elf"));
        let sites = function_hook_sites(&elf)?;
        let registrations = hook_registrations(&symbols)?;
        let hooks = resolve_compiled_hooks(
            &stock_firmware,
            firmware_base,
            &symbols,
            &sites,
            &registrations,
        )?;
        let unit_hooks = hooks
            .iter()
            .map(|hook| {
                let continuation = hook
                    .continuation_site
                    .as_ref()
                    .map(|site| -> Result<_, Box<dyn std::error::Error>> {
                        let slot = symbol(
                            &symbols,
                            &patch_compile::continuation_slot_symbol(
                                site,
                                hook.continuation_handler.as_deref(),
                            ),
                        )?;
                        let slot = slot
                            .checked_sub(base)
                            .ok_or("continuation slot precedes its payload")?;
                        Ok(Continuation {
                            site: site.clone(),
                            slot: slot as usize,
                        })
                    })
                    .transpose()?;
                Ok(UnitHook {
                    address: hook.address,
                    target: hook.target,
                    length: hook.length,
                    absolute: hook.absolute,
                    continuation,
                })
            })
            .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
        let next = (base + payload.len() as u32 + 15) & !15;
        units.push(Unit {
            name: name.clone(),
            base,
            payload,
            hooks: unit_hooks,
            workspaces: patch_compile::startup_workspaces(&elf, base)?,
            identity: symbol(&symbols, patch_compile::PATCH_INFO_SYMBOL)?,
        });
        let knob_callback = if members.iter().any(|(member, _)| member == "knob-dialog") {
            Some(symbol(&symbols, "knob_dialog_display_tick")?)
        } else {
            None
        };
        let unit_symbols = (name == EFFECT_UNIT_NAME).then(|| symbols.clone());
        compiled.push((registrations, hooks, knob_callback, unit_symbols));
        base = next;
    }
    let image = Image {
        model,
        firmware: &mut firmware,
        original_length,
        padding: &padding,
        firmware_base,
        slot_end,
    };
    let composition = compose(image, loader.as_ref(), units)?;
    for (((name, members), placed), (registrations, hooks, knob_callback, unit_symbols)) in
        unit_members.iter().zip(composition.placed).zip(compiled)
    {
        let applied_hooks = placed
            .installed
            .iter()
            .map(|&index| {
                let hook = &hooks[index];
                serde_json::json!({"address":hook.address,"symbol":hook.symbol,"target":hook.target,"displaced_length":hook.length,"displaced_sha256":hook.guard_sha256})
            })
            .collect::<Vec<_>>();
        let call_site_hooks = registrations
            .iter()
            .filter_map(|registration| match registration {
                HookRegistration::CallPre { function, address, handler, .. } => Some(serde_json::json!({"phase":"pre","function":function,"address":format!("{address:#x}"),"handler":handler})),
                HookRegistration::CallPost { function, address, handler, .. } => Some(serde_json::json!({"phase":"post","function":function,"address":format!("{address:#x}"),"handler":handler})),
                _ => None,
            })
            .collect::<Vec<_>>();
        if let Some(callback) = knob_callback {
            let payload_end = placed
                .base
                .checked_add(u32::try_from(placed.payload_len)?)
                .ok_or("knob payload range overflow")?;
            if callback < placed.base
                || callback.checked_add(32).is_none_or(|end| end > payload_end)
            {
                return Err("knob callback outside placed payload".into());
            }
        }
        let mut entry = serde_json::json!({"name":name,"payload_address":format!("{:#x}", placed.base),"payload_length":placed.payload_len,"hooks":applied_hooks,"call_site_hooks":call_site_hooks});
        if let Some(symbols) = unit_symbols {
            // Offsets from the unit's address, as an SD module reports them.
            let base = placed.base;
            let relative = |name: &str| -> Result<u32, Box<dyn std::error::Error>> {
                Ok(symbol(&symbols, name)?
                    .checked_sub(base)
                    .ok_or("unit symbol precedes its payload")?)
            };
            let mut exports = exported_symbol_offsets(&symbols);
            if let Some(exports) = exports.as_object_mut() {
                exports.retain(|_, value| {
                    value.as_u64().is_some_and(|address| {
                        address >= u64::from(base)
                            && address < u64::from(base) + placed.payload_len as u64
                    })
                });
                for value in exports.values_mut() {
                    *value = serde_json::json!(value.as_u64().unwrap() - u64::from(base));
                }
            }
            entry["exports"] = exports;
            entry["writable_data"] = serde_json::json!({
                "offset": relative("__module_data_start")?,
                "length": relative("__module_data_end")? - relative("__module_data_start")?,
            });
            entry["members"] =
                serde_json::json!(members.iter().map(|(member, _)| member).collect::<Vec<_>>());
            entry["effect_replacements"] = serde_json::json!(
                options
                    .effect_replacements
                    .iter()
                    .map(|(slot, id)| (slot, id))
                    .collect::<std::collections::BTreeMap<_, _>>()
            );
        }
        if let Some(callback) = knob_callback {
            entry["knob_callback"] = serde_json::json!(callback);
        }
        if !placed.workspaces.is_empty() {
            entry["workspaces"] = serde_json::json!(placed.workspaces);
        }
        applied.push(entry);
    }
    // The output holds the unpacked patched package and the package itself.
    let (mut manifest, mut segments) = l6fw::read_unpacked(&source)?;
    l6fw::replace_main(&mut manifest, &mut segments, firmware.clone(), version)?;
    for (name, bytes) in &segments {
        fs::write(output.join(name), bytes)?;
    }
    fs::write(
        output.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;
    let packed = l6fw::repack_modified(&manifest, &segments)?;
    let (update_name, trailer_offset) = (model.package_file_name(), model.main_trailer_offset());
    fs::write(output.join(update_name), &packed)?;
    let version_range = trailer_offset + 4..trailer_offset + 8;
    let report = serde_json::json!({"model":model.label(),"source_sha256":digest,"patched_sha256":format!("{:x}",Sha256::digest(&firmware)),"image_length":firmware.len(),"resident_free_bytes":composition.resident_free_bytes,"payload_address":format!("{initial_payload:#x}"),"patches":applied,"update_package":update_name,"update_sha256":format!("{:x}",Sha256::digest(&packed)),"version":String::from_utf8_lossy(&packed[version_range]),"usage":"Repacked update for emulator validation; physical bootloader acceptance unverified"});
    fs::write(
        output.join("patch.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    println!(
        "MAIN image grew by {} bytes ({}); patched firmware: {}",
        firmware.len() - original_length,
        patches.join(" + "),
        output.display()
    );
    Ok(())
}

fn exported_symbol_offsets(symbols: &str) -> serde_json::Value {
    let mut exports = serde_json::Map::new();
    for line in symbols.lines() {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        if fields.len() < 4 || fields[2].len() != 1 {
            continue;
        }
        let Ok(address) = u32::from_str_radix(fields[0], 16) else {
            continue;
        };
        let Some(kind) = fields[2].chars().next() else {
            continue;
        };
        if kind.is_ascii_uppercase() {
            exports.insert(fields[3..].join(" "), serde_json::json!(address & !1));
        }
    }
    serde_json::Value::Object(exports)
}

// Thumb-branch encoding is tested in `patch-core`, which owns `branch()`.

#[cfg(test)]
mod manifest_tests {
    use super::*;

    #[test]
    fn a_build_compiles_its_patches_and_their_dependencies() {
        let names = |patches: &[&str]| {
            patches
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>()
        };
        let room = [("room".to_owned(), "plateau".to_owned())];
        for mode in [BuildMode::Module, BuildMode::Firmware] {
            assert_eq!(
                compiled_packages(l6fw::Model::L6max, mode, &[], &room).unwrap(),
                names(&["efx-loader", "efx-plateau", "knob-dialog"]),
                "{mode:?}"
            );
        }
        assert_eq!(
            compiled_packages(l6fw::Model::L6, BuildMode::Firmware, &[], &[]).unwrap(),
            names(&["midi-sync"])
        );
        assert!(
            compiled_packages(l6fw::Model::L6max, BuildMode::PatchLoader, &[], &[])
                .unwrap()
                .contains(&"patch-loader".to_owned())
        );
    }

    #[test]
    fn exported_symbol_offsets_keep_global_data_and_clear_thumb_bits() {
        let exports = exported_symbol_offsets(
            "00000011 00000008 T hook_entry\n00000020 00000004 B state_word\n00000030 00000004 b local_state\n",
        );

        assert_eq!(exports["hook_entry"], 0x10);
        assert_eq!(exports["state_word"], 0x20);
        assert!(!exports.as_object().unwrap().contains_key("local_state"));
    }
}

#[cfg(test)]
#[path = "../../../patches/knob-dialog/src/values.rs"]
mod values;

#[cfg(test)]
#[path = "../../../patches/midi-sync/l6max/src/parameters.rs"]
mod parameters;

#[cfg(test)]
#[path = "../../../patches/midi-sync/common/sync_request.rs"]
mod sync_request;

/// An override of the patched version: four ASCII digits, e.g. 0115.
fn parse_version(version: &str) -> Result<[u8; 4], Box<dyn std::error::Error>> {
    version
        .as_bytes()
        .try_into()
        .ok()
        .filter(|digits: &[u8; 4]| digits.iter().all(u8::is_ascii_digit))
        .ok_or_else(|| "update version must be exactly four ASCII digits, e.g. 0115".into())
}
