//! Capture the live emulator panel through GPUI's offscreen renderer.
use l6max_host::{engine::Options, headless::Headless};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

#[derive(clap::Args)]
pub struct Args {
    #[arg(long, value_name = "FILE.png")]
    out: PathBuf,
    #[arg(long, default_value_t = 45_000, value_parser = clap::value_parser!(u32).range(1..=600_000))]
    wait_guest_ms: u32,
    #[command(flatten)]
    engine: l6max_host::engine::EngineArgs,
}

pub fn run(args: Args) -> Result<(), String> {
    let Args {
        out: output,
        wait_guest_ms,
        mut engine,
    } = args;
    if output.extension().and_then(|ext| ext.to_str()) != Some("png") {
        return Err("--out path must end in .png".into());
    }
    if output.exists() {
        return Err(format!("refusing to overwrite {}", output.display()));
    }
    if !engine.has_state_choice() {
        return Err("specify --volatile or a disposable --state-dir".into());
    }
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    if !engine.has_log_directory() {
        let logs = output.with_extension("logs");
        if logs.exists() {
            return Err(format!(
                "refusing to overwrite log directory {}",
                logs.display()
            ));
        }
        engine.set_default_logs(logs);
    }
    let options = Options::from_cli(engine)?;
    let guest = Headless::start(&options)?;
    if guest.engine.model() != l6fw::Model::L6max {
        return Err("GUI capture requires L6max firmware".into());
    }
    let deadline = Instant::now() + Duration::from_secs(180);
    while guest.guest_ms() < wait_guest_ms {
        guest.sample_display().map_err(|error| error.to_string())?;
        if Instant::now() > deadline {
            return Err("guest clock stalled during GUI capture".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    guest.sample_display().map_err(|error| error.to_string())?;
    // Let the indicator sampler publish one complete frame at the selected state.
    let stable_until = guest.guest_ms().saturating_add(1000);
    while guest.guest_ms() < stable_until {
        guest.sample_display().map_err(|error| error.to_string())?;
        if Instant::now() > deadline {
            return Err("guest clock stalled while settling the panel".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    let panel = l6ctl::OwnedControl::new(&guest.engine)
        .input_snapshot(l6ctl::InputSource::Panel)
        .map_err(|error| error.to_string())?;
    let display = guest
        .sample_display()
        .map_err(|error| error.to_string())?
        .unwrap_or([0; 1024]);
    let data_path = output.with_extension("panel.json");
    if data_path.exists() {
        return Err(format!("refusing to overwrite {}", data_path.display()));
    }
    fs::write(
        &data_path,
        serde_json::to_vec_pretty(&json!({
            "indicators": panel.indicators,
            "indicator_levels": panel.indicator_levels,
            "switches": vec![false; 54],
            "analog": panel.analog_positions,
            "powered": true,
            "display": display.to_vec(),
        }))
        .map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;

    let root = l6max_host::paths::repository_root();
    let build = Command::new("cargo")
        .current_dir(&root)
        .args([
            "build",
            "--offline",
            "--locked",
            "-p",
            "l6max-gui",
            "--features",
            "headless-screenshots",
        ])
        .output()
        .map_err(|error| format!("build GPUI screenshot renderer: {error}"))?;
    if !build.status.success() {
        return Err(format!(
            "build GPUI screenshot renderer failed: {}",
            String::from_utf8_lossy(&build.stderr)
        ));
    }
    let metadata = Command::new("cargo")
        .current_dir(&root)
        .args([
            "metadata",
            "--offline",
            "--locked",
            "--no-deps",
            "--format-version",
            "1",
        ])
        .output()
        .map_err(|error| error.to_string())?;
    if !metadata.status.success() {
        return Err("cargo metadata failed while locating l6max-gui".into());
    }
    let metadata: serde_json::Value =
        serde_json::from_slice(&metadata.stdout).map_err(|error| error.to_string())?;
    let binary = PathBuf::from(
        metadata["target_directory"]
            .as_str()
            .ok_or("cargo metadata omitted target directory")?,
    )
    .join("debug/l6max-gui");
    let rendered = Command::new(binary)
        .arg("--render-panel")
        .arg("l6max")
        .arg("--data")
        .arg(&data_path)
        .arg("--output")
        .arg(&output)
        .output()
        .map_err(|error| format!("start offscreen GPUI renderer: {error}"))?;
    if !rendered.status.success() {
        return Err(format!(
            "offscreen GPUI renderer failed: {}",
            String::from_utf8_lossy(&rendered.stderr)
        ));
    }
    println!(
        "{}; guest_ms={}, ring_masks={:?}; panel data: {}",
        String::from_utf8_lossy(&rendered.stdout).trim(),
        guest.guest_ms(),
        l6max_host::indicators::rings(panel.indicators),
        data_path.display()
    );
    Ok(())
}
