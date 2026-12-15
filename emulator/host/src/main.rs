//! Run the device host without creating a graphical application.
use l6max_host::{engine::Options, headless::Headless};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

#[derive(clap::Parser)]
#[command(
    about = "Run the LiveTrak emulator headless",
    args_override_self = true
)]
struct Cli {
    /// Stop after this many guest seconds.
    #[arg(long, value_name = "GUEST_SECONDS")]
    seconds: Option<u32>,
    /// Press CH4 MONO twice during L6 startup for the direct MIDI scenario.
    #[arg(long)]
    auto_usb_unlock: bool,
    #[command(flatten)]
    engine: l6max_host::engine::EngineArgs,
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    use clap::Parser;
    let Cli {
        seconds,
        auto_usb_unlock,
        engine,
    } = Cli::parse();
    let seconds = seconds
        .map(|seconds| seconds.checked_mul(1000).ok_or("duration is too large"))
        .transpose()?;
    let options = Options::from_cli(engine)?;
    unsafe {
        libc::signal(libc::SIGINT, stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, stop as *const () as libc::sighandler_t);
    }
    let host = Headless::start(&options)?;
    let inputs = host.engine.inputs.as_ref().unwrap();
    eprintln!("Device host started; logs: {}", options.logs.display());
    let mut last_guest_ms = host.guest_ms();
    let mut progressed_at = Instant::now();
    // The two CH4 MONO presses `l6-direct-midi-sync`'s scenario already does
    // at these exact guest-ms thresholds, in case a long-running instance
    // needs them instead of clicking them by hand in the GUI window. Live
    // testing found basic USB MIDI editor connect works without this at
    // all (it just needs to wait out USB enumeration, which can take up to
    // ~90s from a cold volatile boot) — what `l6-direct-midi-sync` actually
    // needs these presses for is still unconfirmed.
    let mut usb_unlock_presses_sent = 0;
    while !STOP.load(Ordering::Relaxed) {
        let guest_ms = host.guest_ms();
        if seconds.is_some_and(|end| guest_ms >= end) || inputs.main.snapshot().powered_off {
            break;
        }
        if auto_usb_unlock {
            let threshold = if usb_unlock_presses_sent == 0 {
                40_000
            } else {
                41_950
            };
            if usb_unlock_presses_sent < 2 && guest_ms >= threshold {
                inputs.panel.tap(3, 50)?;
                usb_unlock_presses_sent += 1;
                eprintln!("CH4 MONO press {usb_unlock_presses_sent}/2 sent at {guest_ms} guest ms");
            }
        }
        host.sample_display()?;
        if guest_ms != last_guest_ms {
            last_guest_ms = guest_ms;
            progressed_at = Instant::now();
        } else if progressed_at.elapsed() > Duration::from_secs(120) {
            return Err("guest stopped advancing; inspect QEMU logs".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    eprintln!("Device host stopped at {} guest ms", host.guest_ms());
    // Engine's Drop shuts down and reaps QEMU, including when interrupted.
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("l6max-host: {error}");
        std::process::exit(1);
    }
}
