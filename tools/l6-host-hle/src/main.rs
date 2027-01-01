//! `l6-host-hle machine`: run the HLE as a machine process behind the host
//! engine, in place of the MAIN and panel QEMU processes.
use clap::{Parser, Subcommand};
use l6_host_hle::{Card, Device, Hardware, Machine, server};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

#[derive(Parser)]
#[command(about = "High-level emulator of the L6 and L6max")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the machine interfaces on inherited descriptors.
    Machine(MachineArgs),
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
    /// The MAIN image the machine boots, unless its NOR holds an installed one.
    #[arg(long)]
    firmware: PathBuf,
    /// A firmware build's `patch.json`: the machine runs the payloads of
    /// the patched MAIN whose build it reports, as its `layout` places them.
    #[arg(long = "layout")]
    layouts: Vec<PathBuf>,
    /// The SD card image.
    #[arg(long)]
    sd: Option<PathBuf>,
    /// The device's persistent state: its MAIN NOR holds the settings.
    #[arg(long)]
    state_dir: Option<PathBuf>,
    /// Guest milliseconds per wall millisecond, at most: a busy or loaded
    /// host slows the guest clock instead of letting it run ahead.
    #[arg(long, default_value_t = 1.0)]
    speed: f64,
    /// The machine's trace log, as QEMU's `-D`: the panel's key reports.
    #[arg(long)]
    trace: Option<PathBuf>,
}

fn machine(args: MachineArgs) -> Result<(), Box<dyn std::error::Error>> {
    let image = std::fs::read(&args.firmware)
        .map_err(|error| format!("read {}: {error}", args.firmware.display()))?;
    // The machine models the image's model, as QEMU does.
    let model = l6fw::model_from_main(&image)?;
    let persistent = args
        .state_dir
        .as_ref()
        .map(|state| persistent_state(model, state, &args.firmware))
        .transpose()?;
    let machine = build_machine(model, &args, &image, persistent, args.sd.as_deref())?;
    let mut device = start(model, machine, args.sd.clone())?;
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
            model,
            &args,
            &image,
            carried.persistent.take(),
            card.as_deref(),
        )
        .map_err(|error| l6_host_hle::Error::Image(error.to_string()))
        .and_then(|machine| resume(model, machine, carried, origin))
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
    model: l6fw::Model,
    args: &MachineArgs,
    image: &[u8],
    persistent: Option<l6_host_hle::settings::Persistent>,
    card: Option<&std::path::Path>,
) -> Result<Machine, Box<dyn std::error::Error>> {
    // The device runs the MAIN installed in its NOR, which an update may
    // have replaced.
    let installed = persistent
        .as_ref()
        .and_then(|persistent| installed_main(model, &persistent.nor));
    let main = installed.as_deref().unwrap_or(image);
    let mut machine = Machine::new(model, main)?;
    if let Some(layout) = layout_for(model, main, &args.layouts)? {
        machine.load_layout(&layout)?;
    }
    if let Some(persistent) = persistent {
        machine.set_persistent(persistent);
    }
    if let Some(sd) = card {
        machine.insert_card(Card::from_image(sd)?);
    }
    Ok(machine)
}

fn main() {
    let result = match Cli::parse().command {
        Command::Machine(args) => machine(args),
    };
    if let Err(error) = result {
        eprintln!("l6-host-hle: {error}");
        std::process::exit(3);
    }
}

/// The layout of `main`'s payloads, from the build among `reports` that
/// made it: none for the stock firmware.
fn layout_for(
    model: l6fw::Model,
    main: &[u8],
    reports: &[PathBuf],
) -> Result<Option<patch_core::layout::Layout>, Box<dyn std::error::Error>> {
    let digest = format!("{:x}", Sha256::digest(main));
    // A case that composed nothing, such as a synthetic update of stock
    // code, has no payloads to load.
    if digest == model.stock_main_sha256() || reports.is_empty() {
        return Ok(None);
    }
    for path in reports {
        let report: serde_json::Value = serde_json::from_slice(
            &std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?,
        )?;
        if report["patched_sha256"].as_str() == Some(digest.as_str()) {
            let layout = serde_json::from_value(report[patch_core::layout::REPORT_KEY].clone())
                .map_err(|error| format!("{}: layout: {error}", path.display()))?;
            return Ok(Some(layout));
        }
    }
    Err(format!("no --layout reports the build of the MAIN to run (sha256 {digest})").into())
}

/// The `model` MAIN image installed in `nor`, as long as its package footer
/// gives it.
fn installed_main(model: l6fw::Model, nor: &[u8]) -> Option<Vec<u8>> {
    const FOOTER: usize = 0x1f7fc0;
    let length =
        u32::from_le_bytes(nor.get(FOOTER + 0x38..FOOTER + 0x3c)?.try_into().ok()?) as usize;
    if l6fw::model_from_main_nor(nor).ok()? != model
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
    model: l6fw::Model,
    state: &std::path::Path,
    firmware: &std::path::Path,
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
        None => match firmware.parent() {
            Some(directory) => (
                Some(l6nor::nor::MainNor::seed(directory)?.bytes().to_vec()),
                true,
            ),
            None => (None, false),
        },
    };
    let (resource, resource_seeded) = match (model, read(l6nor::device::RESOURCE_NOR_FILE)?) {
        (l6fw::Model::L6max, _) => (None, false),
        (l6fw::Model::L6, Some(resource)) => (Some(resource), false),
        (l6fw::Model::L6, None) => match firmware.parent() {
            Some(directory) => (Some(l6nor::nor::seed_resource(directory)?), true),
            None => (None, false),
        },
    };
    let rtc = read("panel-rtc.bin")?;
    let panel = read(l6nor::state::PANEL_FLASH_FILE)?;
    let mut persistent =
        l6_host_hle::settings::Persistent::new(model, nor, resource, rtc.as_deref())?;
    persistent.panel_flash = panel;
    persistent.nor_changed = seeded;
    persistent.resource_changed = resource_seeded;
    persistent.rtc_changed = rtc.is_none();
    Ok(persistent)
}

/// Boot `model`'s device on `machine`.
fn start(
    model: l6fw::Model,
    machine: Machine,
    card: Option<std::path::PathBuf>,
) -> Result<Box<dyn Hardware>, l6_host_hle::Error> {
    Ok(match model {
        l6fw::Model::L6 => Box::new(l6_host_hle::l6::L6Device::start(machine, card)?),
        l6fw::Model::L6max => Box::new(Device::start(machine, card)?),
    })
}

/// Boot `model`'s device on `machine` after a warm reset at `origin` ms.
fn resume(
    model: l6fw::Model,
    machine: Machine,
    carried: l6_host_hle::Carried,
    origin: u64,
) -> Result<Box<dyn Hardware>, l6_host_hle::Error> {
    Ok(match model {
        l6fw::Model::L6 => Box::new(l6_host_hle::l6::L6Device::resume(machine, carried, origin)?),
        l6fw::Model::L6max => Box::new(Device::resume(machine, carried, origin)?),
    })
}
