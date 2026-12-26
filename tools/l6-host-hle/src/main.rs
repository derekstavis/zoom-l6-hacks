//! `l6-host-hle machine`: run the HLE as a machine process behind the host
//! engine, in place of the MAIN and panel QEMU processes.
use clap::{Parser, Subcommand};
use l6_host_hle::{Bundle, Card, Device, Machine, server};
use std::path::PathBuf;

#[derive(Parser)]
#[command(about = "High-level emulator of the L6max")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build a selection of patches for a machine.
    Build(BuildArgs),
    /// Serve the machine interfaces on inherited descriptors.
    Machine(MachineArgs),
}

#[derive(clap::Args)]
struct BuildArgs {
    /// Where to build: `firmware/` and one `card-*/` per card module.
    #[arg(long)]
    build_dir: PathBuf,
    /// Build the firmware with the Patch loader.
    #[arg(long)]
    loader: bool,
    /// A firmware patch.
    #[arg(long = "patch")]
    patches: Vec<String>,
    /// A member of the card's composed module, which holds every card patch
    /// and effect assignment: build its twin.
    #[arg(long = "card-patch")]
    card_patches: Vec<String>,
    /// An effect assignment in the card's composed module, `SLOT=EFFECT`.
    #[arg(long = "effect")]
    effects: Vec<String>,
    /// A patch on the card in a module of its own, as hosted modules are:
    /// build its module's twin.
    #[arg(long = "hosted-patch")]
    hosted_patches: Vec<String>,
    /// An effect assignment the firmware carries, `SLOT=EFFECT`.
    #[arg(long = "firmware-effect")]
    firmware_effects: Vec<String>,
    /// The unpacked stock firmware the device's image was patched from,
    /// when no build report came with that image: build the same image
    /// natively into `native/` for its report.
    #[arg(long)]
    stock_firmware: Option<PathBuf>,
}

#[derive(clap::Args)]
struct MachineArgs {
    /// MAIN input channel.
    #[arg(long)]
    main_input_fd: i32,
    /// Panel input channel.
    #[arg(long)]
    panel_input_fd: i32,
    /// A QMP socket: management, panel management or resource monitor.
    #[arg(long = "qmp-fd")]
    qmp_fds: Vec<i32>,
    /// The two display frame slots.
    #[arg(long)]
    display_fd: i32,
    /// The USB link.
    #[arg(long)]
    usb_fd: Option<i32>,
    /// The MIDI IN/OUT jacks.
    #[arg(long)]
    din_fd: Option<i32>,
    /// A stream the HLE does not model yet; its input is dropped.
    #[arg(long = "drain-fd")]
    drain_fds: Vec<i32>,
    /// A MAIN image: check the stock facts against it and rasterize frames.
    #[arg(long)]
    firmware: Option<PathBuf>,
    /// An `l6patch hle --loader` or firmware build to load.
    #[arg(long = "bundle")]
    bundles: Vec<PathBuf>,
    /// An `l6patch hle --module` build of a module on the card.
    #[arg(long = "card-module")]
    card_modules: Vec<PathBuf>,
    /// A `build` output to load: its firmware units and card module twins.
    #[arg(long)]
    build_dir: Option<PathBuf>,
    /// The SD card image.
    #[arg(long)]
    sd: Option<PathBuf>,
    /// The device's persistent state: its MAIN NOR holds the settings.
    #[arg(long)]
    state_dir: Option<PathBuf>,
    /// The card build's report: where each module's exports sit in its
    /// ARM image.
    #[arg(long)]
    card_report: Option<PathBuf>,
    /// The firmware build's report: where the patched image continues each
    /// dynamically dispatched stock function.
    #[arg(long)]
    firmware_report: Option<PathBuf>,
    /// Guest milliseconds per wall millisecond. Scenarios observe guest-time
    /// windows in wall time, as on QEMU, which runs in real time.
    #[arg(long, default_value_t = 1.0)]
    speed: f64,
    /// The machine's trace log, as QEMU's `-D`: the panel's key reports.
    #[arg(long)]
    trace: Option<PathBuf>,
}

use patch_compile::hle::CARD_SLOT;

/// Where `build` puts the native build of an image patched without a report.
const NATIVE_BUILD: &str = "native";

/// Build the selected patches for the HLE: the firmware units, then the
/// twin of each card module.
fn build(args: BuildArgs) -> Result<(), Box<dyn std::error::Error>> {
    use l6patch::{BuildMode, HleRequest, build_hle};
    let effect = |text: &String| {
        text.split_once('=')
            .map(|(slot, effect)| (slot.to_owned(), effect.to_owned()))
            .ok_or_else(|| format!("{text} is not SLOT=EFFECT"))
    };
    let effects = args
        .effects
        .iter()
        .map(effect)
        .collect::<Result<Vec<_>, _>>()?;
    let firmware_effects = args
        .firmware_effects
        .iter()
        .map(effect)
        .collect::<Result<Vec<_>, _>>()?;
    let directory = args.build_dir;
    if directory.exists() {
        std::fs::remove_dir_all(&directory)?;
    }
    std::fs::create_dir_all(&directory)?;
    let mut requests = Vec::new();
    let firmware_mode = if args.loader {
        BuildMode::PatchLoader
    } else {
        BuildMode::Firmware
    };
    if let Some(stock) = &args.stock_firmware {
        l6patch::build(l6patch::BuildRequest {
            source: stock.clone(),
            output: directory.join(NATIVE_BUILD),
            patches: args.patches.clone(),
            effect_replacements: firmware_effects.clone(),
            version: None,
            mode: firmware_mode,
        })
        .map_err(|error| format!("native build from {}: {error}", stock.display()))?;
    }
    if args.loader || !args.patches.is_empty() || !firmware_effects.is_empty() {
        requests.push((
            directory.join("firmware"),
            args.patches,
            firmware_effects,
            firmware_mode,
            0,
        ));
    }
    let mut slot = CARD_SLOT;
    if !args.card_patches.is_empty() || !effects.is_empty() {
        let output = directory.join(format!("card-{slot}"));
        requests.push((output, args.card_patches, effects, BuildMode::Module, slot));
        slot += 1;
    }
    for patch in args.hosted_patches {
        let output = directory.join(format!("card-{slot}"));
        requests.push((output, vec![patch], vec![], BuildMode::Module, slot));
        slot += 1;
    }
    for (output, patches, effect_replacements, mode, first_slot) in requests {
        build_hle(HleRequest {
            model: l6fw::Model::L6max,
            output: output.clone(),
            patches,
            effect_replacements,
            mode,
            first_slot,
        })
        .map_err(|error| format!("{}: {error}", output.display()))?;
    }
    Ok(())
}

fn machine(mut args: MachineArgs) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(directory) = &args.build_dir {
        let mut cards = Vec::new();
        for entry in std::fs::read_dir(directory)? {
            let path = entry?.path();
            match path.file_name().and_then(|name| name.to_str()) {
                Some("firmware") => args.bundles.push(path),
                Some(name) if name.starts_with("card-") => cards.push(path),
                _ => {}
            }
        }
        cards.sort();
        args.card_modules.extend(cards);
    }
    let image = args.firmware.as_ref().map(std::fs::read).transpose()?;
    // Without a report from the image's build, the native build of the same
    // selection reports it, if it built that very image.
    if args.firmware_report.is_none()
        && let (Some(directory), Some(image)) = (&args.build_dir, &image)
    {
        let report = directory.join(NATIVE_BUILD).join("patch.json");
        if report.is_file() {
            use sha2::{Digest, Sha256};
            let text = std::fs::read(&report)?;
            let parsed: serde_json::Value = serde_json::from_slice(&text)?;
            let digest = format!("{:x}", Sha256::digest(image));
            if parsed["patched_sha256"].as_str() != Some(digest.as_str()) {
                return Err(format!(
                    "{}: the native build differs from the image the device runs",
                    report.display()
                )
                .into());
            }
            args.firmware_report = Some(report);
        }
    }
    let persistent = args
        .state_dir
        .as_ref()
        .map(|state| persistent_state(state, args.firmware.as_deref()))
        .transpose()?;
    let machine = build_machine(&args, image.as_deref(), persistent, args.sd.as_deref())?;
    let mut device = Device::start(machine, args.sd.clone())?;
    if let Some(state) = &args.state_dir {
        device.persist_in(state.clone());
    }
    // QEMU writes its SAI output where this names; so does the HLE.
    if let Some(path) = std::env::var_os("L6_AUDIO_RAW_CAPTURE") {
        device.capture_to(std::path::Path::new(&path))?;
    }
    if std::env::var_os("L6_AUDIO_SAMPLE_TRACE").is_some() {
        device.trace_samples();
    }
    // SAFETY: the engine passes each descriptor to this process alone.
    let channels = unsafe {
        server::Channels::from_fds(
            args.main_input_fd,
            args.panel_input_fd,
            &args.qmp_fds,
            args.display_fd,
            args.usb_fd,
            args.din_fd,
            &args.drain_fds,
        )
    };
    let (speed, trace) = (args.speed, args.trace.clone());
    // A warm reset boots a new machine from the same selection.
    let reboot = move |mut carried: l6_host_hle::Carried, origin: u64| {
        let card = carried.card.clone();
        build_machine(
            &args,
            image.as_deref(),
            carried.persistent.take(),
            card.as_deref(),
        )
        .map_err(|error| l6_host_hle::Error::Image(error.to_string()))
        .and_then(|machine| Device::resume(machine, carried, origin))
    };
    let mut server = server::Server::new(device, channels, speed)?;
    server.reboot_with(Box::new(reboot));
    if let Some(path) = &trace {
        server.trace_to(
            std::fs::File::create(path)
                .map_err(|error| format!("create {}: {error}", path.display()))?,
        );
    }
    server.run()?;
    Ok(())
}

/// Build the machine `args` select, with persistent state `persistent` and
/// the card image at `card`.
fn build_machine(
    args: &MachineArgs,
    image: Option<&[u8]>,
    persistent: Option<l6_host_hle::settings::Persistent>,
    card: Option<&std::path::Path>,
) -> Result<Machine, Box<dyn std::error::Error>> {
    // The device runs the MAIN installed in its NOR, which an update may
    // have replaced.
    let installed = persistent
        .as_ref()
        .and_then(|persistent| installed_main(&persistent.nor));
    let mut machine = Machine::l6max(installed.as_deref().or(image))?;
    for bundle in &args.bundles {
        machine.load_bundle(&Bundle::read(bundle)?)?;
    }
    if let Some(persistent) = persistent {
        machine.set_persistent(persistent);
    }
    if let Some(report) = &args.firmware_report {
        let text =
            std::fs::read(report).map_err(|error| format!("read {}: {error}", report.display()))?;
        let report = serde_json::from_slice(&text)
            .map_err(|error| format!("parse {}: {error}", report.display()))?;
        machine.read_continuations(&report);
        machine.alias_firmware_units(&report)?;
    }
    if let Some(report) = &args.card_report {
        let text =
            std::fs::read(report).map_err(|error| format!("read {}: {error}", report.display()))?;
        let report = serde_json::from_slice(&text)
            .map_err(|error| format!("parse {}: {error}", report.display()))?;
        machine.read_image_exports(&report);
    }
    if let Some(sd) = card {
        machine.insert_card(Card::from_image(sd)?);
    }
    // A card inserted later may carry the modules too.
    for module in &args.card_modules {
        machine.offer_modules(&Bundle::read(module)?)?;
    }
    Ok(machine)
}

fn main() {
    let result = match Cli::parse().command {
        Command::Build(args) => build(args),
        Command::Machine(args) => machine(args),
    };
    if let Err(error) = result {
        eprintln!("l6-host-hle: {error}");
        std::process::exit(3);
    }
}

/// The L6max MAIN image installed in `nor`, as long as its package footer
/// gives it.
fn installed_main(nor: &[u8]) -> Option<Vec<u8>> {
    const FOOTER: usize = 0x1f7fc0;
    let length =
        u32::from_le_bytes(nor.get(FOOTER + 0x38..FOOTER + 0x3c)?.try_into().ok()?) as usize;
    if l6fw::model_from_main_nor(nor).ok()? != l6fw::Model::L6max
        || !(8..=l6nor::nor::MAIN_IMAGE_CAPACITY).contains(&length)
    {
        return None;
    }
    Some(nor[l6nor::nor::MAIN_IMAGE..l6nor::nor::MAIN_IMAGE + length].to_vec())
}

/// The device's NOR and RTC from state directory `state`. A missing NOR is
/// seeded from the firmware beside `firmware`, as QEMU's first persistent
/// boot does, and written back once the device changes it.
fn persistent_state(
    state: &std::path::Path,
    firmware: Option<&std::path::Path>,
) -> Result<l6_host_hle::settings::Persistent, Box<dyn std::error::Error>> {
    let read = |name: &str| -> Result<Option<Vec<u8>>, Box<dyn std::error::Error>> {
        let path = state.join(name);
        Ok(match std::fs::read(&path) {
            Ok(bytes) if !bytes.is_empty() => Some(bytes),
            Ok(_) => None,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("read {}: {error}", path.display()).into()),
        })
    };
    let (nor, seeded) = match read(l6nor::device::MAIN_NOR_FILE)? {
        Some(nor) => (Some(nor), false),
        None => match firmware.and_then(std::path::Path::parent) {
            Some(directory) => (
                Some(l6nor::nor::MainNor::seed(directory)?.bytes().to_vec()),
                true,
            ),
            None => (None, false),
        },
    };
    let rtc = read("panel-rtc.bin")?;
    let panel = read(l6nor::state::PANEL_FLASH_FILE)?;
    let mut persistent = l6_host_hle::settings::Persistent::l6max(nor, rtc.as_deref())?;
    persistent.panel_flash = panel;
    persistent.nor_changed = seeded;
    persistent.rtc_changed = rtc.is_none();
    Ok(persistent)
}
