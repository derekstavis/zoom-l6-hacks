//! Resolve and stage inputs for a disposable diagnostic run.
use crate::{Recipe, Step};
use l6max_host::{engine::Options, paths::repository_root};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs,
    io::{self, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CATALOG: &[(&str, &str)] = &[
    ("heap-load-l6", "recipes/heap-load-l6.toml"),
    ("heap-load-l6max", "recipes/heap-load-l6max.toml"),
    ("menu-loader-l6max", "recipes/menu-loader-l6max.toml"),
    ("startup-l6", "example.toml"),
    ("usb-modes-l6max", "recipes/usb-modes-l6max.toml"),
];

fn resolve(selector: &OsString) -> Result<PathBuf, String> {
    let path = Path::new(selector);
    if path.components().count() > 1 || path.extension().is_some_and(|ext| ext == "toml") {
        return path
            .canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()));
    }
    CATALOG
        .iter()
        .find(|(name, _)| selector == *name)
        .map(|(_, path)| repository_root().join("tools/l6dbg").join(path))
        .ok_or_else(|| format!("unknown recipe {}; see l6dbg list", path.display()))
}

#[derive(Default)]
struct Launch {
    config: Option<PathBuf>,
    firmware_package: Option<PathBuf>,
    firmware_dir: Option<PathBuf>,
    qemu: Option<PathBuf>,
    logs: Option<PathBuf>,
    audio_input: Option<PathBuf>,
    no_build: bool,
    trace_sd: bool,
    patches: Vec<String>,
}
impl Launch {
    fn parse(args: &[OsString]) -> Result<Self, String> {
        let mut launch = Self::default();
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            let mut path = || {
                args.next()
                    .map(PathBuf::from)
                    .ok_or_else(|| format!("{} needs a value", flag.to_string_lossy()))
            };
            match flag.to_str() {
                Some("--config") => launch.config = Some(path()?),
                Some("--firmware-package") => launch.firmware_package = Some(path()?),
                Some("--firmware-dir") => launch.firmware_dir = Some(path()?),
                Some("--qemu") => launch.qemu = Some(path()?),
                Some("--logs") => launch.logs = Some(path()?),
                Some("--audio-input-dir") => launch.audio_input = Some(path()?),
                Some("--patch") => launch.patches.push(
                    path()?
                        .into_os_string()
                        .into_string()
                        .map_err(|_| "patch name must be UTF-8")?,
                ),
                Some("--no-build") => launch.no_build = true,
                Some("--trace-sd") => launch.trace_sd = true,
                _ => return Err(format!("unknown run option {}", flag.to_string_lossy())),
            }
        }
        if launch.firmware_package.is_some() && launch.firmware_dir.is_some() {
            return Err("--firmware-package conflicts with --firmware-dir".into());
        }
        Ok(launch)
    }
}

fn check(recipe: &Recipe, extra: &[String]) -> Result<(), String> {
    let mut names = std::collections::BTreeSet::new();
    for name in recipe.patches.iter().chain(&recipe.sd_patches).chain(extra) {
        if !names.insert(patch_core::catalog::package_name(name)) {
            return Err(format!("duplicate patch selection {name}"));
        }
    }
    let patches = recipe
        .patches
        .iter()
        .chain(extra)
        .cloned()
        .collect::<Vec<_>>();
    let firmware =
        patch_core::Plan::new(recipe.model, patch_core::Delivery::Firmware, &patches, &[])?;
    if !recipe.sd_patches.is_empty() {
        let hosted = patch_core::Plan::new(
            recipe.model,
            patch_core::Delivery::SdCard,
            &recipe.sd_patches,
            &[],
        )?;
        let names = hosted.members();
        if let Some(name) = firmware.members().iter().find(|name| names.contains(name)) {
            return Err(format!("{name} resolves to both firmware and SD"));
        }
    }
    if let Some(path) = &recipe.state {
        if l6nor::StateSpec::load(&repository_root().join(path))?.model()? != recipe.model {
            return Err("state spec model differs from recipe".into());
        }
    }
    if let Some(path) = &recipe.card {
        sd_image::spec::CardSpec::load_for(&repository_root().join(path), recipe.model.name())?;
    }
    if !recipe.sd_patches.is_empty() && recipe.card.is_none() {
        return Err("SD patches require a card spec".into());
    }
    let mut enumerated = false;
    for (index, step) in recipe.step.iter().enumerate() {
        match step {
            Step::UsbDescriptors { .. } => enumerated = true,
            Step::UsbMidi { .. } if !enumerated => {
                return Err(format!(
                    "step {} needs a preceding usb-descriptors step",
                    index + 1
                ));
            }
            Step::UsbControl { setup, .. }
                if !enumerated || u16::from_le_bytes([setup[6], setup[7]]) > 16384 =>
            {
                return Err(format!(
                    "step {} needs an enumerated USB device and a data stage of at most 16384 bytes",
                    index + 1
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn write_json(path: &Path, value: &serde_json::Value) -> Result<(), String> {
    let partial = path.with_extension("json.partial");
    fs::write(
        &partial,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .and_then(|()| fs::rename(partial, path))
    .map_err(|error| format!("{}: {error}", path.display()))
}

fn digest(path: &Path) -> Result<String, String> {
    let mut hash = Sha256::new();
    io::copy(
        &mut fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?,
        &mut hash,
    )
    .map_err(|error| error.to_string())?;
    Ok(format!("{:x}", hash.finalize()))
}

fn build_patch(
    source: &Path,
    output: &Path,
    patches: Vec<String>,
    mode: l6patch::BuildMode,
) -> Result<(), String> {
    l6patch::build(l6patch::BuildRequest {
        source: source.to_path_buf(),
        output: output.to_path_buf(),
        patches,
        effect_replacements: Vec::new(),
        version: None,
        mode,
    })
    .map_err(|error| error.to_string())
}

fn prepare(recipe: &Recipe, launch: Launch, logs: &Path) -> Result<Options, String> {
    let root = repository_root();
    let qemu = if let Some(qemu) = launch.qemu {
        qemu
    } else {
        let existing = qemu_build::default_binary(root);
        if !launch.no_build && qemu_build::is_stale(root, &existing) {
            qemu_build::build_locked(&qemu_build::Request {
                repository: root.to_path_buf(),
                source: None,
                minimal: false,
                plugins: false,
                optimization: qemu_build::Optimization::Standard,
            })?
        } else {
            existing
        }
    };
    let pinned_qemu = logs.join("qemu-system-arm");
    fs::copy(&qemu, &pinned_qemu).map_err(|error| format!("{}: {error}", qemu.display()))?;
    let (stock, package) = match launch.firmware_dir {
        Some(dir) => {
            // Copy package segments so boot and hashing see the same files.
            let staged = logs.join("stock");
            fs::create_dir(&staged).map_err(|error| error.to_string())?;
            for entry in
                fs::read_dir(&dir).map_err(|error| format!("{}: {error}", dir.display()))?
            {
                let entry = entry.map_err(|error| error.to_string())?;
                let path = entry.path();
                if (path.extension().is_some_and(|ext| ext == "bin")
                    || entry.file_name() == "manifest.json")
                    && path.is_file()
                {
                    fs::copy(path, staged.join(entry.file_name()))
                        .map_err(|error| error.to_string())?;
                }
            }
            (staged, None)
        }
        None => {
            let package = match launch.firmware_package {
                Some(path) => path,
                None => {
                    let config = launch
                        .config
                        .unwrap_or_else(|| PathBuf::from("config.toml"));
                    l6max_host::config::Config::load(&config)?
                        .firmware(recipe.model)
                        .cloned()
                        .ok_or_else(|| {
                            format!(
                                "{} needs a [firmware] entry for {}",
                                config.display(),
                                recipe.model.name()
                            )
                        })?
                }
            };
            let staged = logs.join("package.bin");
            fs::copy(&package, &staged)
                .map_err(|error| format!("{}: {error}", package.display()))?;
            let unpacked = logs.join("stock");
            l6fw::unpack(&staged, &unpacked)?;
            (unpacked, Some(staged))
        }
    };
    let model = l6fw::model_from_main(
        &fs::read(stock.join("main_firmware.bin")).map_err(|e| e.to_string())?,
    )?;
    if model != recipe.model {
        return Err("recipe model differs from firmware".into());
    }
    let patches = recipe
        .patches
        .iter()
        .chain(&launch.patches)
        .cloned()
        .collect::<Vec<_>>();
    let resolved_patches =
        patch_core::Plan::new(model, patch_core::Delivery::Firmware, &patches, &[])?.patches;
    let resolved_sd_patches = if recipe.sd_patches.is_empty() {
        Vec::new()
    } else {
        patch_core::Plan::new(model, patch_core::Delivery::SdCard, &recipe.sd_patches, &[])?.patches
    };
    let mut modules = Vec::new();
    let firmware = if patches.is_empty() && recipe.sd_patches.is_empty() {
        stock.clone()
    } else {
        let output = logs.join("firmware");
        let mode = if recipe.sd_patches.is_empty() {
            l6patch::BuildMode::Firmware
        } else {
            l6patch::BuildMode::PatchLoader
        };
        build_patch(&stock, &output, patches.clone(), mode)?;
        output
    };
    let state = recipe
        .state
        .as_ref()
        .map(|path| {
            let directory = logs.join("state");
            let spec = l6nor::StateSpec::load(&root.join(path))?;
            let applied = l6nor::state::apply(&spec, Some(&firmware), &directory)?;
            write_json(
                &logs.join("state.json"),
                &serde_json::json!({"spec": spec, "applied": applied}),
            )?;
            Ok::<_, String>(directory)
        })
        .transpose()?;
    let card = recipe
        .card
        .as_ref()
        .map(|path| {
            let mut spec = sd_image::spec::CardSpec::load_for(&root.join(path), model.name())?;
            if !recipe.sd_patches.is_empty() {
                let output = logs.join("sd-module");
                build_patch(
                    &stock,
                    &output,
                    recipe.sd_patches.clone(),
                    l6patch::BuildMode::Module,
                )?;
                let mut files = fs::read_dir(output.join("PATCHES"))
                    .map_err(|error| error.to_string())?
                    .map(|entry| entry.map(|entry| entry.path()))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|error| error.to_string())?;
                files.sort();
                for (index, path) in files.into_iter().enumerate() {
                    if !path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
                    {
                        continue;
                    }
                    let destination = format!("PATCHES/{:02}-DIAG.BIN", index + 10);
                    if spec
                        .file
                        .iter()
                        .any(|file| file.path.eq_ignore_ascii_case(&destination))
                    {
                        return Err(format!("card spec already contains {destination}"));
                    }
                    modules
                        .push(serde_json::json!({"path": destination, "sha256": digest(&path)?}));
                    spec.file.push(sd_image::spec::File {
                        path: destination,
                        content: sd_image::spec::Content::Copy(path),
                    });
                }
            }
            write_json(
                &logs.join("card.json"),
                &serde_json::to_value(&spec).map_err(|error| error.to_string())?,
            )?;
            let card = logs.join("card.img");
            spec.build(&card, root).map_err(|error| error.to_string())?;
            Ok::<_, String>(card)
        })
        .transpose()?;
    let audio = logs.join("audio-input");
    fs::create_dir(&audio).map_err(|error| error.to_string())?;
    if let Some(source) = launch.audio_input {
        for entry in fs::read_dir(source).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            if entry
                .file_type()
                .map_err(|error| error.to_string())?
                .is_file()
            {
                fs::copy(entry.path(), audio.join(entry.file_name()))
                    .map_err(|error| error.to_string())?;
            }
        }
    }
    write_json(
        &logs.join("inputs.json"),
        &serde_json::json!({
            "model": model.name(), "recipe_sha256": digest(&logs.join("recipe.toml"))?,
            "qemu": qemu, "qemu_sha256": digest(&pinned_qemu)?, "qemu_source_attested": false,
            "package_sha256": package.as_deref().map(digest).transpose()?,
            "prepared_main_sha256": digest(&firmware.join("main_firmware.bin"))?,
            "state_spec_sha256": recipe.state.as_ref().map(|p| digest(&root.join(p))).transpose()?,
            "initial_main_nor_sha256": state.as_ref().map(|p| digest(&p.join("main-nor.bin"))).transpose()?,
            "card_spec_sha256": recipe.card.as_ref().map(|p| digest(&root.join(p))).transpose()?,
            "initial_card_sha256": card.as_deref().map(digest).transpose()?,
            "patches": resolved_patches, "sd_patches": resolved_sd_patches, "hosted_modules": modules,
        }),
    )?;
    let mut options = Options::parse_args([
        "--no-auto-setup".into(),
        "--volatile".into(),
        "--no-patches".into(),
    ])?;
    options.qemu = Some(pinned_qemu);
    options.firmware_dir = firmware;
    options.model = Some(model);
    options.logs = logs.to_path_buf();
    options.state_dir = state;
    options.sd_image = card;
    options.no_sd = options.sd_image.is_none();
    options.trace_sd = launch.trace_sd;
    options.audio_input_dir = Some(audio);
    Ok(options)
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
extern "C" fn interrupt(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

struct RunChild(Child);
impl Drop for RunChild {
    fn drop(&mut self) {
        let group = -(self.0.id() as libc::pid_t);
        unsafe {
            libc::kill(group, libc::SIGTERM);
        }
        let grace = Instant::now() + Duration::from_secs(2);
        while matches!(self.0.try_wait(), Ok(None)) && Instant::now() < grace {
            thread::sleep(Duration::from_millis(20));
        }
        unsafe {
            libc::kill(group, libc::SIGKILL);
        }
        let _ = self.0.wait();
    }
}

fn supervise(source: &Path, args: &[OsString], recipe: &Recipe, logs: &Path) -> Result<(), String> {
    let sockets = recipe
        .needs_gdb()
        .then(|| tempfile::Builder::new().prefix("l6dbg-").tempdir_in("/tmp"))
        .transpose()
        .map_err(|error| error.to_string())?;
    let socket = sockets
        .as_ref()
        .map(|dir| dir.path().join("main.sock"))
        .unwrap_or_default();
    let mut command = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    command
        .arg("_managed")
        .arg(source)
        .arg(logs)
        .arg(socket)
        .args(args)
        .stdout(Stdio::null())
        .process_group(0);
    for (key, _) in std::env::vars_os() {
        let key_text = key.to_string_lossy();
        if key_text.starts_with("L6_") || key_text.starts_with("L6MAX_") {
            command.env_remove(key);
        }
    }
    unsafe {
        libc::signal(libc::SIGINT, interrupt as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, interrupt as *const () as libc::sighandler_t);
    }
    let mut child = RunChild(command.spawn().map_err(|error| error.to_string())?);
    let mut deadline = Instant::now() + Duration::from_secs(900);
    let mut phase = "prepare";
    let result = loop {
        if INTERRUPTED.load(Ordering::Relaxed) {
            break Err("diagnostic interrupted".to_string());
        }
        if let Some(status) = child.0.try_wait().map_err(|error| error.to_string())? {
            break if status.success() {
                Ok(())
            } else {
                Err("diagnostic failed".into())
            };
        }
        if phase == "prepare" && logs.join("launching").is_file() {
            phase = "launch";
            deadline = Instant::now() + Duration::from_secs(30);
        }
        if phase == "launch" && logs.join("recipe-running").is_file() {
            phase = "recipe";
            deadline = Instant::now() + Duration::from_secs(recipe.wall_timeout_s + 10);
        }
        if Instant::now() >= deadline {
            break Err(format!("diagnostic {phase} exceeded its wall limit"));
        }
        thread::sleep(Duration::from_millis(25));
    };
    drop(child);
    let path = logs.join("diagnostic.json");
    if let Err(error) = result {
        let mut report = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .unwrap_or_else(|| serde_json::json!({"schema": 1, "model": recipe.model.name(), "recipe": source, "main_sha256": null, "events": [], "failed_step": null}));
        if report["outcome"] != "error" {
            if report["phase"].is_null() {
                report["phase"] = phase.into();
            }
            report["outcome"] = "error".into();
            report["error"] = error.clone().into();
            write_json(&path, &report)?;
        }
        return Err(report["error"].as_str().unwrap_or(&error).to_owned());
    }
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&bytes)
        .and_then(|()| stdout.write_all(b"\n"))
        .map_err(|error| error.to_string())
}

pub(crate) fn execute(command: &Path, args: Vec<OsString>) -> Result<(), String> {
    if command == Path::new("list") {
        if !args.is_empty() {
            return Err("usage: l6dbg list".into());
        }
        for (name, _) in CATALOG {
            println!("{name}");
        }
        return Ok(());
    }
    if command == Path::new("_managed") {
        let [source, logs, socket, args @ ..] = args.as_slice() else {
            return Err("missing managed run inputs".into());
        };
        let logs = Path::new(logs);
        let recipe = Recipe::load(&logs.join("recipe.toml"))?;
        let model = recipe.model;
        let path = logs.join("diagnostic.json");
        let mut phase = "prepare";
        let result = (|| {
            let mut options = prepare(&recipe, Launch::parse(args)?, logs)?;
            options.gdb_socket = (!socket.is_empty()).then(|| PathBuf::from(socket));
            phase = "launch";
            fs::write(logs.join("launching"), []).map_err(|error| error.to_string())?;
            crate::run_recipe(Path::new(source), recipe, options, true)?;
            Ok::<_, String>(())
        })();
        if let Err(error) = &result {
            let mut report = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                .unwrap_or_else(|| serde_json::json!({"schema": 1, "model": model.name(), "recipe": source, "main_sha256": null, "events": [], "failed_step": null}));
            if report["outcome"] != "error" {
                report["phase"] = phase.into();
                report["outcome"] = "error".into();
                report["error"] = error.as_str().into();
                write_json(&path, &report)?;
            }
        }
        return result;
    }
    let [selector, args @ ..] = args.as_slice() else {
        return Err("missing recipe; see l6dbg list".into());
    };
    let source = resolve(selector)?;
    let contents = fs::read_to_string(&source).map_err(|error| error.to_string())?;
    let recipe = Recipe::parse(&contents)?;
    if command == Path::new("check") {
        if !args.is_empty() {
            return Err("usage: l6dbg check RECIPE".into());
        }
        check(&recipe, &[])?;
        println!("{}: valid", source.display());
        return Ok(());
    }
    let launch = Launch::parse(args)?;
    check(&recipe, &launch.patches)?;
    let logs = launch.logs.unwrap_or_else(|| {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        repository_root()
            .join("emulator/logs")
            .join(format!("l6dbg-{now}-{}", std::process::id()))
    });
    crate::create_logs(&logs)?;
    let logs = logs.canonicalize().map_err(|error| error.to_string())?;
    eprintln!("l6dbg artifacts: {}", logs.display());
    fs::write(logs.join("recipe.toml"), contents).map_err(|error| error.to_string())?;
    supervise(&source, args, &recipe, &logs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_resolves_and_checks_without_local_configuration() {
        for (name, _) in CATALOG {
            let path = resolve(&OsString::from(name)).unwrap();
            let recipe = Recipe::load(&path).unwrap();
            check(&recipe, &[]).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }

    #[test]
    fn managed_usb_control_requires_an_enumeration() {
        let recipe = Recipe::parse(
            "version=1\nmodel='l6max'\n[[step]]\naction='usb-control'\nname='read'\nsetup=[128,6,0,1,0,0,18,0]",
        ).unwrap();
        assert!(check(&recipe, &[]).unwrap_err().contains("enumerated"));
    }
}
