//! QEMU process lifecycle and inherited IPC endpoints; no GUI dependencies.
use crate::{
    input::{EngineInput, InputHub},
    qmp::QmpClient,
    shared_memory::SharedRam,
};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs::{self, File},
    io,
    os::{
        fd::AsRawFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::Duration,
};

#[derive(Clone)]
pub struct Options {
    pub qemu: Option<PathBuf>,
    /// Optional QEMU `-audiodev` specification, including its `id=` field.
    pub audio_device: Option<String>,
    /// Prepared audio for the input channels. See [`crate::audio_input`].
    pub audio_input_dir: Option<PathBuf>,
    /// The local configuration, whose input patch the engine applies at start.
    pub config: Option<crate::config::Config>,
    /// The caller applies the input patch itself, without delaying the start.
    pub defer_input_patch: bool,
    /// Where the GUI saves its selections.
    pub config_path: Option<PathBuf>,
    /// Patches chosen for this run in place of the configured ones.
    pub patches: Option<Vec<String>>,
    /// Patches the Patch loader reads from the SD card, chosen for this run in
    /// place of the configured ones.
    pub sd_patches: Option<Vec<String>>,
    /// Custom effect assignments compiled into the SD effect bundle.
    pub effect_replacements: Option<BTreeMap<String, String>>,
    /// Which configured firmware to run; L6max when both are configured.
    pub model: Option<l6fw::Model>,
    pub firmware_dir: PathBuf,
    /// An L6 or L6max update package. When `firmware_dir` has no unpacked
    /// images, this (or a package found by [`Options::prepare`]) is unpacked.
    pub firmware_package: Option<PathBuf>,
    /// Optional target package used by the patched-update smoke lifecycle.
    /// The running firmware still comes from `firmware_dir`/`firmware_package`.
    pub update_package: Option<PathBuf>,
    /// Build QEMU and unpack firmware on first use. Packaged apps ship both and
    /// turn this off.
    pub auto_setup: bool,
    pub logs: PathBuf,
    /// Original fixture report retained when a scenario moves logs on restart.
    pub fixture_firmware_report: Option<PathBuf>,
    pub sd_image: Option<PathBuf>,
    pub no_sd: bool,
    pub state_dir: Option<PathBuf>,
    pub trace_sd: bool,
    /// Separate MAIN QMP connection for optional diagnostics.
    pub resource_monitor: bool,
    /// Connect the USB cable (and its 3 MIDI ports) as soon as the engine
    /// starts, rather than waiting for a later [`Engine::connect_usb`] call.
    pub usb_enabled: bool,
    /// Present USB VBUS before firmware boot without starting the native MIDI
    /// bridge. Typed USB scenarios own the host tokens and use this mode.
    pub usb_cable_at_start: bool,
    /// Connect the DIN/TRS MIDI IN/OUT jacks as soon as the engine starts,
    /// rather than waiting for a later [`Engine::connect_midi`] call.
    pub midi_enabled: bool,
    pub smoke_scenario: Option<PathBuf>,
    pub update_bootloader: bool,
    /// Optional local GDB socket for deterministic firmware diagnostics.
    pub gdb_socket: Option<PathBuf>,
    /// Optional local socket for `l6ctl` commands to a running emulator.
    pub control_socket: Option<PathBuf>,
    /// Leave all guest CPUs paused after QMP setup so a diagnostic can attach
    /// GDB breakpoints before firmware execution begins.
    pub start_paused: bool,
    /// Guest milliseconds per wall millisecond on an HLE machine, at most.
    /// QEMU runs in real time and refuses it.
    pub hle_speed: Option<f64>,
}

const ACCELERATOR: &str = "tcg,thread=single";
const MAIN_ICOUNT: &str = "shift=1,align=on,sleep=on";

#[cfg(test)]
mod timing_tests {
    use super::Options;

    #[test]
    fn hle_speed_is_a_positive_finite_number() {
        let options = Options::parse_args(["--hle-speed".into(), "4".into()]).unwrap();
        assert_eq!(options.hle_speed, Some(4.0));
        for bad in ["0", "-1", "inf", "NaN", "fast"] {
            assert!(super::parse_hle_speed(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn usb_cable_can_be_present_without_starting_the_midi_bridge() {
        let options = Options::parse_args(["--usb-cable-at-start".into()]).unwrap();
        assert!(options.usb_cable_at_start);
        assert!(!options.usb_enabled);
    }

    #[test]
    fn explicit_firmware_ignores_configured_patches() {
        let directory = std::env::temp_dir().join(format!("l6-explicit-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let config = directory.join("config.toml");
        std::fs::write(
            &config,
            "version = 1\n[emulator.l6max]\npatches = [\"midi-sync\"]\n",
        )
        .unwrap();
        let parse = |extra: &[&str]| {
            let mut args = vec!["--config".into(), config.clone().into_os_string()];
            args.extend(extra.iter().map(Into::into));
            Options::parse_args(args).unwrap()
        };
        let selected = |options: Options| options.selected_patches(l6fw::Model::L6max);
        assert!(selected(parse(&["--firmware-dir", "/explicit"])).is_empty());
        assert!(selected(parse(&["--firmware-package", "/explicit.bin"])).is_empty());
        assert_eq!(
            selected(parse(&[
                "--firmware-dir",
                "/explicit",
                "--patch",
                "knob-dialog"
            ])),
            ["knob-dialog"]
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn legacy_ui_smoke_flag_directs_to_the_supervised_driver() {
        let error = match Options::parse_args(["--ui-input-smoke".into()]) {
            Ok(_) => panic!("legacy UI smoke flag unexpectedly parsed"),
            Err(error) => error,
        };
        assert!(error.contains("migrated"));
        assert!(error.contains("-p l6test"));
        assert!(error.contains("--backend gui"));
    }
}

#[derive(clap::Args)]
pub struct EngineArgs {
    /// QEMU executable. Can also be supplied with --qemu.
    #[arg(value_name = "QEMU", conflicts_with = "qemu")]
    positional_qemu: Option<PathBuf>,
    /// QEMU executable.
    #[arg(long)]
    qemu: Option<PathBuf>,
    /// QEMU audio backend, including id=.
    #[arg(long)]
    audio_device: Option<String>,
    /// Local configuration file.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Firmware model to select from local configuration.
    #[arg(long, value_parser = crate::config::parse_model)]
    model: Option<l6fw::Model>,
    /// Install a firmware patch. Repeat to select several.
    #[arg(long, value_name = "NAME")]
    patch: Vec<String>,
    /// Install a hosted patch on the card.
    #[arg(long, value_name = "NAME")]
    sd_patch: Vec<String>,
    /// Assign an effect replacement to a slot.
    #[arg(long, value_name = "SLOT=EFFECT", value_parser = effect_assignment)]
    effect_replacement: Vec<(String, String)>,
    /// Disable configured patches and effect replacements.
    #[arg(long, conflicts_with_all = ["patch", "sd_patch", "effect_replacement"])]
    no_patches: bool,
    /// Unpacked firmware directory.
    #[arg(long)]
    firmware_dir: Option<PathBuf>,
    /// Stock update package.
    #[arg(long)]
    firmware_package: Option<PathBuf>,
    /// Target package for an update scenario.
    #[arg(long)]
    update_package: Option<PathBuf>,
    /// Use explicit or packaged inputs and skip automatic preparation.
    #[arg(long)]
    no_auto_setup: bool,
    /// Directory for guest logs.
    #[arg(long)]
    logs: Option<PathBuf>,
    /// Directory for device state.
    #[arg(long, overrides_with = "volatile")]
    state_dir: Option<PathBuf>,
    /// Run without persistent device state.
    #[arg(long, overrides_with = "state_dir")]
    volatile: bool,
    /// SD card image to attach.
    #[arg(long, conflicts_with = "no_sd")]
    sd_image: Option<PathBuf>,
    /// Run without an SD card.
    #[arg(long)]
    no_sd: bool,
    /// Run the replacement update installer.
    #[arg(long)]
    update_bootloader: bool,
    /// Start the native USB MIDI bridge.
    #[arg(long)]
    usb: bool,
    /// Present USB VBUS before boot without starting the USB MIDI bridge.
    #[arg(long)]
    usb_cable_at_start: bool,
    /// Connect native DIN MIDI ports.
    #[arg(long)]
    midi: bool,
    /// Capture SD controller trace output.
    #[arg(long)]
    trace_sd: bool,
    #[arg(long, hide = true)]
    resource_monitor: bool,
    /// Run a GUI scenario from a file.
    #[arg(long)]
    smoke_scenario: Option<PathBuf>,
    /// Listen on a local GDB socket.
    #[arg(long)]
    gdb_socket: Option<PathBuf>,
    /// Listen on a local l6ctl socket.
    #[arg(long)]
    control_socket: Option<PathBuf>,
    /// Leave both guests paused after launch.
    #[arg(long)]
    start_paused: bool,
    /// Run an HLE machine's guest clock this many times faster than real
    /// time, at most.
    #[arg(long, value_name = "SPEED", value_parser = parse_hle_speed)]
    hle_speed: Option<f64>,
    #[arg(long, hide = true)]
    ui_input_smoke: bool,
}

impl EngineArgs {
    pub fn has_smoke_scenario(&self) -> bool {
        self.smoke_scenario.is_some()
    }

    pub fn has_state_choice(&self) -> bool {
        self.volatile || self.state_dir.is_some()
    }

    pub fn use_volatile_by_default(&mut self) {
        if !self.has_state_choice() {
            self.volatile = true;
        }
    }

    pub fn has_log_directory(&self) -> bool {
        self.logs.is_some()
    }

    pub fn set_default_logs(&mut self, directory: PathBuf) {
        self.logs.get_or_insert(directory);
    }
}

fn effect_assignment(value: &str) -> Result<(String, String), String> {
    value
        .split_once('=')
        .filter(|(slot, effect)| !slot.is_empty() && !effect.is_empty())
        .map(|(slot, effect)| (slot.to_owned(), effect.to_owned()))
        .ok_or_else(|| "--effect-replacement requires SLOT=EFFECT".into())
}

#[derive(clap::Parser)]
#[command(name = "l6max", args_override_self = true)]
struct EngineCommand {
    #[command(flatten)]
    engine: EngineArgs,
}

impl Options {
    /// Where the engine keeps prepared input audio. It stays with the device's
    /// state, so assignments survive restarts.
    pub fn audio_input_directory(&self) -> PathBuf {
        self.audio_input_dir.clone().unwrap_or_else(|| {
            self.state_dir
                .as_ref()
                .unwrap_or(&self.logs)
                .join("audio-input")
        })
    }

    /// Runs that manage their own inputs, such as tests and packaged apps, turn
    /// off auto setup and never read the working directory's configuration. A run
    /// given its firmware runs that firmware, without the configured patches.
    fn apply_config(
        &mut self,
        file: Option<PathBuf>,
        workspace: &std::path::Path,
    ) -> Result<(), String> {
        let file = match file {
            Some(file) => file,
            None if self.auto_setup => env::current_dir()
                .map_err(|e| e.to_string())?
                .join(crate::config::FILE_NAME),
            None => return Ok(()),
        };
        self.config_path = Some(file.clone());
        if !file.is_file() {
            return Ok(());
        }
        let config = crate::config::Config::load(&file)?;
        let default_directory = workspace.join("unpacked");
        if self.firmware_package.is_some() || self.firmware_dir != default_directory {
            self.patches.get_or_insert_default();
        } else {
            let package = match self.model.or(config.selected_model()) {
                Some(model) => config.firmware(model),
                None => config
                    .firmware(l6fw::Model::L6max)
                    .or(config.firmware(l6fw::Model::L6)),
            };
            if let Some(package) = package {
                self.firmware_dir = crate::setup::unpack_cached(
                    package,
                    &workspace.join("emulator/state/firmware"),
                )?;
                self.firmware_package = Some(package.clone());
            }
        }
        self.config = Some(config);
        Ok(())
    }

    /// The patches a model runs with.
    /// The patches to install in the firmware. A patch also selected for the SD
    /// card loads from the card instead.
    pub fn selected_patches(&self, model: l6fw::Model) -> Vec<String> {
        let sd = self.selected_sd_patches(model);
        self.patches
            .clone()
            .unwrap_or_else(|| {
                self.config
                    .as_ref()
                    .map_or_else(Vec::new, |config| config.patches(model).to_vec())
            })
            .into_iter()
            .filter(|patch| !sd.contains(patch))
            .collect()
    }

    /// The patches the Patch loader reads from the SD card.
    pub fn selected_sd_patches(&self, model: l6fw::Model) -> Vec<String> {
        self.sd_patches.clone().unwrap_or_else(|| {
            self.config
                .as_ref()
                .map_or_else(Vec::new, |config| config.sd_patches(model).to_vec())
        })
    }

    /// The custom effects assigned to the model's Room and Spring slots.
    pub fn selected_effect_replacements(&self, model: l6fw::Model) -> BTreeMap<String, String> {
        self.effect_replacements.clone().unwrap_or_else(|| {
            self.config.as_ref().map_or_else(BTreeMap::new, |config| {
                config.effect_replacements(model).clone()
            })
        })
    }

    /// Reread the configuration after saving a change to it.
    pub fn reload_config(&mut self) -> Result<(), String> {
        if let Some(file) = &self.config_path {
            self.config = Some(crate::config::Config::load(file)?);
        }
        Ok(())
    }

    pub fn parse() -> Result<Self, String> {
        Self::parse_args(env::args_os().skip(1))
    }
    pub fn parse_args(arguments: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        use clap::Parser;
        let args = std::iter::once(OsString::from("l6max")).chain(arguments);
        let command = match EngineCommand::try_parse_from(args) {
            Ok(command) => command,
            Err(error) if !error.use_stderr() => error.exit(),
            Err(error) => return Err(error.to_string()),
        };
        Self::from_cli(command.engine)
    }

    pub fn from_cli(args: EngineArgs) -> Result<Self, String> {
        if args.ui_input_smoke {
            return Err("the standalone UI smoke was migrated; run `cargo run -p l6test -- run --case panel.panel --model MODEL --backend gui` instead".into());
        }
        for name in args.patch.iter().chain(&args.sd_patch) {
            crate::config::check_patch(name)?;
        }
        let workspace = crate::paths::repository_root();
        let mut options = Self {
            qemu: args
                .qemu
                .or(args.positional_qemu)
                .or_else(|| env::var_os("L6_QEMU").map(PathBuf::from))
                .or_else(crate::setup::existing_qemu),
            audio_device: args.audio_device.or_else(|| env::var("L6_AUDIODEV").ok()),
            audio_input_dir: env::var_os("L6_AUDIO_INPUT_DIR").map(PathBuf::from),
            config: None,
            defer_input_patch: false,
            config_path: None,
            patches: (args.no_patches || !args.patch.is_empty()).then_some(args.patch),
            sd_patches: (args.no_patches || !args.sd_patch.is_empty()).then_some(args.sd_patch),
            effect_replacements: (args.no_patches || !args.effect_replacement.is_empty())
                .then(|| args.effect_replacement.into_iter().collect()),
            model: args.model,
            firmware_dir: args
                .firmware_dir
                .unwrap_or_else(|| workspace.join("unpacked")),
            firmware_package: args
                .firmware_package
                .or_else(|| env::var_os("L6_FIRMWARE").map(PathBuf::from)),
            update_package: args.update_package,
            auto_setup: !args.no_auto_setup,
            logs: args.logs.unwrap_or_else(|| workspace.join("emulator/logs")),
            fixture_firmware_report: None,
            sd_image: args.sd_image,
            no_sd: args.no_sd,
            state_dir: (!args.volatile).then(|| {
                args.state_dir
                    .unwrap_or_else(|| workspace.join("emulator/state"))
            }),
            trace_sd: args.trace_sd,
            resource_monitor: args.resource_monitor,
            usb_enabled: args.usb,
            usb_cable_at_start: args.usb_cable_at_start,
            midi_enabled: args.midi,
            smoke_scenario: args.smoke_scenario,
            update_bootloader: args.update_bootloader,
            gdb_socket: args.gdb_socket,
            control_socket: args.control_socket,
            start_paused: args.start_paused,
            hle_speed: args.hle_speed,
        };
        options.apply_config(args.config, workspace)?;
        Ok(options)
    }
}

pub struct Engine {
    model: l6fw::Model,
    installer_outcome: Option<crate::update_bootloader::Outcome>,
    children: Vec<Child>,
    pub inputs: Option<Arc<InputHub>>,
    pub management: Vec<QmpClient>,
    pub display_memory: Option<SharedRam>,
    pub usb: Option<Arc<crate::usb::UsbHost>>,
    pub midi: Option<crate::usb_midi::MidiBridge>,
    pub din_midi: Option<crate::din_midi::DinMidiBridge>,
    control_server: Option<crate::control::ControlServer>,
    debugger: Option<crate::debug::Controller>,
    resource_monitor: Option<QmpClient>,
    main_fixture_bytes: Option<u64>,
    guarded_diagnostic_image: bool,
}

impl Engine {
    pub fn model(&self) -> l6fw::Model {
        self.model
    }

    pub fn resource_monitor(&self) -> Option<&QmpClient> {
        self.resource_monitor.as_ref()
    }

    pub fn main_fixture_bytes(&self) -> Option<u64> {
        self.main_fixture_bytes
    }

    /// Outcome of this engine start’s replacement installer, if enabled.
    pub fn installer_outcome(&self) -> Option<&crate::update_bootloader::Outcome> {
        self.installer_outcome.as_ref()
    }

    pub fn start(options: &Options) -> Result<Self, String> {
        Self::start_with_preflight(options, |_, _, _| Ok(()))
    }

    /// Flush diagnostic evidence and verify that both owned guests exited.
    /// Drop still reaps children if a graceful shutdown fails.
    pub fn shutdown_diagnostic(mut self, deadline: std::time::Instant) -> Result<(), String> {
        drop(self.control_server.take());
        drop(self.midi.take());
        let mut errors = Vec::new();
        for management in &self.management {
            if let Err(error) = management.quit_before(deadline) {
                errors.push(format!("QMP quit: {error}"));
            }
        }
        for child in &mut self.children {
            loop {
                match child.try_wait().map_err(|error| error.to_string())? {
                    Some(status) => {
                        if !status.success() {
                            errors.push(format!("QEMU {} exited with {status}", child.id()));
                        }
                        break;
                    }
                    None if std::time::Instant::now() >= deadline => {
                        return Err(format!(
                            "diagnostic QEMU shutdown timed out: {}",
                            errors.join(", ")
                        ));
                    }
                    None => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        }
        self.management.clear();
        self.children.clear();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join(", "))
        }
    }

    /// Bind a diagnostic's image guard to the firmware selected after installation.
    pub fn start_diagnostic(
        options: &Options,
        model: l6fw::Model,
        expected_sha256: Option<&str>,
    ) -> Result<(Self, String), String> {
        use sha2::{Digest, Sha256};
        let mut identity = None;
        let mut engine =
            Self::start_with_preflight(options, |firmware, state, effective_model| {
                if model != effective_model {
                    return Err("recipe model differs from effective firmware".into());
                }
                let main =
                    fs::read(firmware.join("main_firmware.bin")).map_err(|e| e.to_string())?;
                if let Some(path) = state.map(|state| state.join("main-nor.bin")) {
                    match fs::read(path) {
                        Ok(nor) => verify_diagnostic_nor(model, &nor, &main)?,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error.to_string()),
                    }
                }
                let hash = format!("{:x}", Sha256::digest(&main));
                if expected_sha256.is_some_and(|expected| !hash.eq_ignore_ascii_case(expected)) {
                    return Err("effective MAIN firmware does not match recipe guard".into());
                }
                identity = Some(hash);
                Ok(())
            })?;
        engine.guarded_diagnostic_image = expected_sha256.is_some();
        Ok((engine, identity.ok_or("diagnostic requires QEMU")?))
    }

    fn start_with_preflight(
        options: &Options,
        preflight: impl FnOnce(
            &std::path::Path,
            Option<&std::path::Path>,
            l6fw::Model,
        ) -> Result<(), String>,
    ) -> Result<Self, String> {
        let mut prepared;
        let options = if options.auto_setup {
            prepared = options.clone();
            prepared.prepare()?;
            &prepared
        } else {
            options
        };
        let mut engine = Self {
            model: l6fw::Model::L6max,
            installer_outcome: None,
            children: Vec::new(),
            inputs: None,
            management: Vec::new(),
            display_memory: None,
            usb: None,
            midi: None,
            din_midi: None,
            control_server: None,
            debugger: None,
            resource_monitor: None,
            main_fixture_bytes: None,
            guarded_diagnostic_image: false,
        };
        let Some(qemu) = &options.qemu else {
            return Ok(engine);
        };
        let qemu = qemu
            .canonicalize()
            .map_err(|e| format!("cannot find QEMU at {}: {e}", qemu.display()))?;
        fs::create_dir_all(&options.logs).map_err(|e| e.to_string())?;
        let logs = options.logs.canonicalize().map_err(|e| e.to_string())?;
        let firmware = options.firmware_dir.canonicalize().map_err(|e| {
            format!(
                "firmware directory {} is not usable: {e}",
                options.firmware_dir.display()
            )
        })?;
        let sd = options
            .sd_image
            .as_ref()
            .map(|p| p.canonicalize())
            .transpose()
            .map_err(|e| format!("cannot open SD image: {e}"))?;
        for image in ["main_firmware.bin", "secondary_firmware.bin"] {
            if !firmware.join(image).is_file() {
                return Err(format!("missing firmware: {image}"));
            }
        }
        let main = fs::read(firmware.join("main_firmware.bin"))
            .map_err(|e| format!("cannot read MAIN firmware image: {e}"))?;
        let model = match options.state_dir.as_ref() {
            Some(state) => match fs::read(state.join("main-nor.bin")) {
                Ok(nor) => l6fw::model_from_main_nor(&nor)
                    .map_err(|e| format!("cannot identify installed MAIN firmware: {e}"))?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    l6fw::model_from_main(&main)?
                }
                Err(error) => return Err(format!("cannot read installed MAIN NOR: {error}")),
            },
            None => l6fw::model_from_main(&main)?,
        };
        engine.model = model;
        if let Some(config) = options
            .config
            .as_ref()
            .filter(|_| !options.defer_input_patch)
        {
            crate::audio_input::apply_patch(
                &options.audio_input_directory(),
                crate::controls::audio_input_channels(model),
                &config.input_patch(model)?.unwrap_or_default(),
            )?;
        }
        if options.update_bootloader {
            let state = options
                .state_dir
                .as_ref()
                .ok_or("--update-bootloader requires persistent --state-dir storage")?;
            let outcome = crate::update_bootloader::install(state, sd.as_deref(), model)
                .map_err(|e| format!("replacement update bootloader: {e}"))?;
            fs::write(logs.join("update-bootloader.log"), format!("{outcome:?}\n"))
                .map_err(|e| e.to_string())?;
            if outcome == crate::update_bootloader::Outcome::Installed {
                crate::firmware_patches::forget_installed(state)?;
            }
            engine.installer_outcome = Some(outcome);
        }
        let firmware = crate::firmware_patches::prepare(options, &firmware, model, sd.as_deref())?
            .canonicalize()
            .map_err(|e| e.to_string())?;
        preflight(&firmware, options.state_dir.as_deref(), model)?;
        let resource_socket = if options.resource_monitor {
            engine.main_fixture_bytes = fs::metadata(firmware.join("main_firmware.bin"))
                .ok()
                .map(|m| m.len());
            match UnixStream::pair() {
                Ok(pair) => Some(pair),
                Err(error) => {
                    tracing::warn!(%error, "resource monitor socket unavailable");
                    None
                }
            }
        } else {
            None
        };
        engine.display_memory = Some(
            SharedRam::new(crate::display::DISPLAY_BYTES)
                .map_err(|e| format!("create anonymous display memory: {e}"))?,
        );
        let display_fd = engine.display_memory.as_ref().unwrap().fd();
        let (main_input, main_input_guest) = EngineInput::pair().map_err(|e| e.to_string())?;
        let (panel_input, panel_input_guest) = EngineInput::pair().map_err(|e| e.to_string())?;
        let (qmp_parent, qmp_guest) = UnixStream::pair().map_err(|e| e.to_string())?;
        let (usb_host, usb_guest) = UnixStream::pair().map_err(|e| e.to_string())?;
        let (din_midi_host, din_midi_guest) = UnixStream::pair().map_err(|e| e.to_string())?;
        let (link_main, link_panel) = UnixStream::pair().map_err(|e| e.to_string())?;
        let (control_main, control_panel) = UnixStream::pair().map_err(|e| e.to_string())?;
        // Both the USB and DIN MIDI sockets are always inherited, like the
        // real chip's always-present USB and UART silicon: whether a cable
        // is actually "plugged in" is a host-side runtime toggle
        // (`Engine::connect_usb`/`connect_midi`), not a boot-time choice.
        let mut fds = vec![
            main_input_guest.as_raw_fd(),
            panel_input_guest.as_raw_fd(),
            qmp_guest.as_raw_fd(),
            display_fd,
            usb_guest.as_raw_fd(),
            din_midi_guest.as_raw_fd(),
        ];
        fds.retain(|&fd| fd != panel_input_guest.as_raw_fd());
        fds.extend([link_main.as_raw_fd(), control_main.as_raw_fd()]);
        let audio_id = options
            .audio_device
            .as_deref()
            .map(|spec| {
                spec.split(',')
                    .find_map(|part| part.strip_prefix("id="))
                    .filter(|id| !id.is_empty())
                    .ok_or("--audio-device must contain a nonempty id= field")
            })
            .transpose()?;
        if options.hle_speed.is_some() && !is_hle(&qemu) {
            return Err("--hle-speed needs an HLE machine: QEMU runs in real time".into());
        }
        if is_hle(&qemu) {
            let layouts = hle_layouts(&firmware, &logs, options.state_dir.as_deref());
            let (panel_qmp_parent, panel_qmp_guest) =
                UnixStream::pair().map_err(|e| e.to_string())?;
            let mut command = Command::new(&qemu);
            command
                .arg("machine")
                .arg("--main-input-fd")
                .arg(main_input_guest.as_raw_fd().to_string())
                .arg("--panel-input-fd")
                .arg(panel_input_guest.as_raw_fd().to_string())
                .arg("--qmp-fd")
                .arg(qmp_guest.as_raw_fd().to_string())
                .arg("--qmp-fd")
                .arg(panel_qmp_guest.as_raw_fd().to_string())
                .arg("--display-fd")
                .arg(display_fd.to_string())
                .arg("--usb-fd")
                .arg(usb_guest.as_raw_fd().to_string())
                .arg("--din-fd")
                .arg(din_midi_guest.as_raw_fd().to_string())
                .arg("--firmware")
                .arg(firmware.join("main_firmware.bin"))
                .current_dir(&logs)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::from(
                    File::create(logs.join("engine.stderr")).map_err(|e| e.to_string())?,
                ));
            if let Some(sd) = &sd {
                command.arg("--sd").arg(sd);
            }
            if let Some(speed) = options.hle_speed {
                command.arg("--speed").arg(speed.to_string());
            }
            command.env("L6_AUDIO_INPUT_DIR", options.audio_input_directory());
            // The HLE runs payload code in the ARM worker built beside it.
            if std::env::var_os("L6_ARM_EXEC").is_none()
                && let Some(worker) = std::path::Path::new(&qemu)
                    .parent()
                    .map(|directory| directory.join("l6-arm-exec"))
                    .filter(|worker| worker.is_file())
            {
                command.env("L6_ARM_EXEC", worker);
            }
            // QEMU writes its log to the SD trace file while that is on.
            let trace = if options.trace_sd {
                "sdhci.trace"
            } else {
                "engine.trace"
            };
            command.arg("--trace").arg(logs.join(trace));
            if let Some(directory) = &options.state_dir {
                command.arg("--state-dir").arg(directory);
            }
            for layout in &layouts {
                command.arg("--layout").arg(layout);
            }
            let mut fds = vec![
                main_input_guest.as_raw_fd(),
                panel_input_guest.as_raw_fd(),
                qmp_guest.as_raw_fd(),
                panel_qmp_guest.as_raw_fd(),
                display_fd,
                usb_guest.as_raw_fd(),
                din_midi_guest.as_raw_fd(),
            ];
            if let Some((_, guest)) = &resource_socket {
                fds.push(guest.as_raw_fd());
                command.arg("--qmp-fd").arg(guest.as_raw_fd().to_string());
            }
            engine.usb = Some(Arc::new(
                crate::usb::UsbHost::new(usb_host).map_err(|e| e.to_string())?,
            ));
            // Only the selected IPC and display descriptors survive exec.
            unsafe {
                command.pre_exec(move || {
                    for &fd in &fds {
                        let flags = libc::fcntl(fd, libc::F_GETFD);
                        if flags < 0
                            || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0
                        {
                            return Err(io::Error::last_os_error());
                        }
                    }
                    Ok(())
                });
            }
            engine.children.push(
                command
                    .spawn()
                    .map_err(|e| format!("start HLE machine: {e}"))?,
            );
            drop((link_main, link_panel, control_main, control_panel));
            let handshake = |parent| {
                QmpClient::connect(parent).map_err(|e| {
                    let detail = fs::read_to_string(logs.join("engine.stderr")).unwrap_or_default();
                    format!("HLE QMP handshake: {e}; HLE: {detail}")
                })
            };
            engine.management.push(handshake(qmp_parent)?);
            if let Some((parent, guest)) = resource_socket {
                drop(guest);
                engine.resource_monitor = Some(handshake(parent)?);
            }
            engine.management.push(handshake(panel_qmp_parent)?);
            return Self::finish_start(
                engine,
                options,
                model,
                &logs,
                main_input,
                panel_input,
                din_midi_host,
            );
        }
        let machine_type = "l6max-main";
        let machine = audio_id.map_or_else(
            || machine_type.to_owned(),
            |id| format!("{machine_type},audiodev={id}"),
        );
        let mut command = Command::new(&qemu);
        command
            .arg("-M")
            .arg(&machine)
            .args(["-accel", ACCELERATOR]);
        if let Some(plugin) = env::var_os("L6_QEMU_PLUGIN") {
            command.arg("-plugin").arg(plugin);
        }
        if model == l6fw::Model::L6 {
            // L6's full-rate audio fits 4 ns per instruction, and it cannot
            // hold real time during playback at 2 ns on one host thread.
            command.args(["-icount", "shift=2,align=on,sleep=on"]);
        } else {
            command.args(["-icount", MAIN_ICOUNT]);
        }
        command
            .arg("-kernel")
            .arg(firmware.join("main_firmware.bin"))
            .args([
                "-S",
                "-no-shutdown",
                "-display",
                "none",
                "-monitor",
                "none",
                "-serial",
                "chardev:panel-link",
                "-chardev",
            ])
            .arg(format!("socket,id=management,fd={}", qmp_guest.as_raw_fd()))
            .args([
                "-object",
                "monitor-qmp,id=management-monitor,chardev=management",
                "-d",
                "guest_errors,unimp",
                "-D",
            ])
            .arg(logs.join("engine.trace"))
            .current_dir(&logs)
            .env("L6_PANEL_FIRMWARE", firmware.join("secondary_firmware.bin"))
            .env_remove("L6_MODEL")
            .env("L6_DISPLAY_FD", display_fd.to_string())
            .env_remove("L6_EXTERNAL_RAM_FD")
            .env_remove("L6_BUTTON_CONTROL_FILE")
            .env_remove("L6_EXTERNAL_RAM_FILE")
            .env_remove("L6_PANEL_KEYS")
            .env_remove("L6_MAIN_KEYS")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(
                File::create(logs.join("engine.stderr")).map_err(|e| e.to_string())?,
            ));
        command
            .args(["-chardev"])
            .arg(format!(
                "socket,id=panel-link,fd={},server=off",
                link_main.as_raw_fd()
            ))
            .env("L6_INPUT_FD", main_input_guest.as_raw_fd().to_string())
            .env("L6_PANEL_CONTROL_FD", control_main.as_raw_fd().to_string());
        command.env("L6_AUDIO_INPUT_DIR", options.audio_input_directory());
        if let Some(spec) = &options.audio_device {
            command.args(["-audiodev", spec]);
        }
        if let Some(socket) = &options.gdb_socket {
            command
                .arg("-gdb")
                .arg(format!("unix:{},server=on,wait=off", socket.display()));
        }
        // The SD slot is always inherited, like the real card-edge connector
        // is always present; whether a card is in it is a runtime QMP
        // eject/insert (`Engine::eject_sd`/`insert_sd`), not a boot-time
        // choice, unless `sd` already names one to start with.
        command.arg("-drive").arg(match &sd {
            Some(sd) => format!("if=sd,format=raw,id=l6-sd,file={}", sd.display()),
            None => "if=sd,id=l6-sd".to_owned(),
        });
        command.env_remove("L6_USB_FD");
        command.env_remove("L6_MAIN_MIDI_UART_FD");
        command.env_remove("L6_STATE_DIR");
        if let Some(directory) = &options.state_dir {
            fs::create_dir_all(directory).map_err(|e| e.to_string())?;
            command.env(
                "L6_STATE_DIR",
                directory.canonicalize().map_err(|e| e.to_string())?,
            );
        }
        command.env("L6_USB_FD", usb_guest.as_raw_fd().to_string());
        command.env(
            "L6_MAIN_MIDI_UART_FD",
            din_midi_guest.as_raw_fd().to_string(),
        );
        if options.trace_sd {
            let trace_file = logs.join("sdhci.trace");
            let trace_options = format!("enable=sdhci_*,file={}", trace_file.display());
            command.args(["-trace", trace_options.as_str()]);
        }
        if let Some((_, guest)) = &resource_socket {
            fds.push(guest.as_raw_fd());
            command
                .args(["-chardev"])
                .arg(format!(
                    "socket,id=resource-monitor,fd={}",
                    guest.as_raw_fd()
                ))
                .args([
                    "-object",
                    "monitor-qmp,id=resource-qmp,chardev=resource-monitor",
                ]);
        }
        engine.usb = Some(Arc::new(
            crate::usb::UsbHost::new(usb_host).map_err(|e| e.to_string())?,
        ));
        // Only the selected IPC and display descriptors survive exec.
        unsafe {
            command.pre_exec(move || {
                for &fd in &fds {
                    let flags = libc::fcntl(fd, libc::F_GETFD);
                    if flags < 0 || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        engine.children.push(
            command
                .spawn()
                .map_err(|e| format!("start QEMU engine:{e}"))?,
        );
        engine
            .management
            .push(QmpClient::connect(qmp_parent).map_err(|e| {
                let detail = fs::read_to_string(logs.join("engine.stderr")).unwrap_or_default();
                format!("QMP handshake:{e}; QEMU: {detail}")
            })?);
        if let Some((parent, guest)) = resource_socket {
            drop(guest);
            match QmpClient::connect(parent) {
                Ok(monitor) => engine.resource_monitor = Some(monitor),
                Err(error) => tracing::warn!(%error, "resource monitor handshake failed"),
            }
        }
        let (qmp_parent, qmp_guest) = UnixStream::pair().map_err(|e| e.to_string())?;
        let fds = [
            panel_input_guest.as_raw_fd(),
            qmp_guest.as_raw_fd(),
            link_panel.as_raw_fd(),
            control_panel.as_raw_fd(),
        ];
        let mut panel = Command::new(&qemu);
        panel
            .args(["-M", "l6max-panel", "-accel", ACCELERATOR])
            // The firmware times its LED PWM pulses in software, so ring
            // brightness scales with this cost; 64 ns per instruction
            // reaches the rings' measured full scale on both models.
            .args(["-icount", "shift=6,sleep=off", "-kernel"])
            .arg(firmware.join("secondary_firmware.bin"))
            .args(["-S", "-no-shutdown", "-display", "none", "-monitor", "none"])
            .args(["-serial", "chardev:panel-link", "-chardev"])
            .arg(format!(
                "socket,id=panel-link,fd={},server=off",
                link_panel.as_raw_fd()
            ))
            .arg("-chardev")
            .arg(format!("socket,id=management,fd={}", qmp_guest.as_raw_fd()))
            .args([
                "-object",
                "monitor-qmp,id=management-monitor,chardev=management",
                "-d",
                "guest_errors,unimp",
                "-D",
            ])
            .arg(logs.join("engine-panel.trace"))
            .current_dir(&logs)
            .env_clear()
            .env(
                "L6_MODEL",
                if model == l6fw::Model::L6 {
                    "l6"
                } else {
                    "l6max"
                },
            )
            .env("L6_PANEL_REALTIME", "1")
            .env("L6_INPUT_FD", panel_input_guest.as_raw_fd().to_string())
            .env("L6_PANEL_CONTROL_FD", control_panel.as_raw_fd().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(
                File::create(logs.join("engine-panel.stderr")).map_err(|e| e.to_string())?,
            ));
        if let Some(directory) = &options.state_dir {
            panel.env(
                "L6_STATE_DIR",
                directory.canonicalize().map_err(|e| e.to_string())?,
            );
        }
        // Only the selected IPC descriptors survive exec.
        unsafe {
            panel.pre_exec(move || {
                for &fd in &fds {
                    let flags = libc::fcntl(fd, libc::F_GETFD);
                    if flags < 0 || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        engine.children.push(
            panel
                .spawn()
                .map_err(|e| format!("start panel QEMU engine:{e}"))?,
        );
        engine
            .management
            .push(QmpClient::connect(qmp_parent).map_err(|e| {
                let detail =
                    fs::read_to_string(logs.join("engine-panel.stderr")).unwrap_or_default();
                format!("panel QMP handshake:{e}; QEMU: {detail}")
            })?);
        Self::finish_start(
            engine,
            options,
            model,
            &logs,
            main_input,
            panel_input,
            din_midi_host,
        )
    }

    /// What starting an engine does once its machine processes run: check
    /// they started, connect the cable, resume the guest and start the host
    /// bridges.
    fn finish_start(
        mut engine: Engine,
        options: &Options,
        model: l6fw::Model,
        logs: &std::path::Path,
        main_input: EngineInput,
        panel_input: EngineInput,
        din_midi_host: UnixStream,
    ) -> Result<Engine, String> {
        if !engine.connected() {
            return Err("a firmware process exited during startup".into());
        }
        if options.usb_cable_at_start {
            engine
                .usb
                .as_ref()
                .ok_or("USB cable connection needs a USB host socket")?
                .connect(true)
                .map_err(|error| format!("connect USB cable before boot: {error}"))?;
        }
        if !options.start_paused {
            for management in &engine.management {
                management
                    .resume()
                    .map_err(|e| format!("resume guest: {e}"))?;
            }
        }
        engine.inputs = Some(Arc::new(InputHub::new(main_input, panel_input, model)));
        if let Some(path) = &options.gdb_socket {
            let path = if path.is_absolute() {
                path.clone()
            } else {
                logs.join(path)
            };
            engine.debugger = Some(crate::debug::Controller::new(
                path,
                engine.management[0].clone(),
                model,
            ));
        }
        if let Some(path) = options.control_socket.clone() {
            engine.control_server = Some(crate::control::ControlServer::start(
                path,
                engine.inputs.as_ref().unwrap().clone(),
                model,
                engine.management[0].clone(),
                engine.installer_outcome.clone(),
                engine.usb_controller(),
                engine.debugger.clone(),
            )?);
        }
        // The DIN MIDI bridge is always running, draining the UART socket so
        // the guest's transmit side never blocks; whether it is also wired to
        // a native host MIDI port is the `midi_enabled` connect state.
        engine.din_midi = Some(
            crate::din_midi::DinMidiBridge::start(
                din_midi_host,
                options.midi_enabled,
                crate::host_midi::din_port_name_for_model_with_namespace(
                    model,
                    env::var("L6_MIDI_NAMESPACE").ok().as_deref(),
                ),
            )
            .map_err(|e| e.to_string())?,
        );
        if options.usb_enabled {
            engine.connect_usb()?;
        }
        Ok(engine)
    }
    /// Scoped debugger for the optional MAIN GDB stub.
    pub fn debugger(&self) -> Option<&crate::debug::Controller> {
        self.debugger.as_ref()
    }

    /// Acquire the decoder's guarded debugger capability for this disposable boot.
    pub fn diagnostic_debugger_before(
        &self,
        deadline: std::time::Instant,
    ) -> Result<crate::debug::Session, String> {
        if !self.guarded_diagnostic_image {
            return Err("diagnostic debugger requires a verified MAIN image guard".into());
        }
        let mut session = self
            .debugger()
            .ok_or("diagnostic debugger socket unavailable")?
            .begin_before(deadline)?;
        session.allow_diagnostic_application_writes();
        Ok(session)
    }

    /// Controller operations use the same host socket and respect bridge ownership.
    pub fn usb_controller(&self) -> Option<crate::usb::Controller> {
        self.usb
            .as_ref()
            .map(|host| crate::usb::Controller::new(host.clone()))
    }

    /// Connect the USB cable: enables the 3 USB MIDI ports and lets firmware
    /// enumerate. A no-op if already connected.
    pub fn connect_usb(&mut self) -> Result<(), String> {
        if self.midi.is_none() {
            let usb = self
                .usb
                .clone()
                .ok_or("USB is not available for this engine")?;
            let ownership = usb.ownership();
            let mut owned = ownership
                .lock()
                .map_err(|_| "USB ownership lock poisoned")?;
            if *owned != crate::usb::UsbOwner::None {
                return Err("USB is owned by a raw or direct attachment".into());
            }
            self.midi = Some(
                crate::usb_midi::MidiBridge::start(
                    usb,
                    crate::host_midi::port_names_for_model_with_namespace(
                        self.model,
                        env::var("L6_MIDI_NAMESPACE").ok().as_deref(),
                    ),
                )
                .map_err(|e| e.to_string())?,
            );
            *owned = crate::usb::UsbOwner::Bridge;
        }
        Ok(())
    }
    /// Disconnect the USB cable, like unplugging it: stops the 3 USB MIDI
    /// ports and tells firmware the device is gone, without tearing down the
    /// inherited socket, so a later `connect_usb` can reconnect in place.
    pub fn disconnect_usb(&mut self) {
        let Some(usb_host) = self.usb.clone() else {
            return;
        };
        let ownership = usb_host.ownership();
        let mut owned = ownership
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if matches!(
            *owned,
            crate::usb::UsbOwner::Raw
                | crate::usb::UsbOwner::Direct
                | crate::usb::UsbOwner::RawDirect
                | crate::usb::UsbOwner::Unusable
        ) {
            return;
        }
        if let Some(midi) = self.midi.take() {
            midi.disconnect();
        }
        if let Some(usb) = &self.usb {
            let _ = usb.connect(false);
        }
        *owned = crate::usb::UsbOwner::None;
    }
    pub fn usb_connected(&self) -> bool {
        self.midi.is_some()
    }
    /// Connect the DIN/TRS MIDI IN/OUT jacks to the host MIDI port. Unlike
    /// USB, firmware has no way to observe this: a real TRS jack has no
    /// plug-detection either, so this only toggles the host-side bridge.
    pub fn connect_midi(&self) {
        if let Some(din_midi) = &self.din_midi {
            din_midi.set_connected(true);
        }
    }
    pub fn disconnect_midi(&self) {
        if let Some(din_midi) = &self.din_midi {
            din_midi.set_connected(false);
        }
    }
    pub fn midi_connected(&self) -> bool {
        self.din_midi
            .as_ref()
            .is_some_and(crate::din_midi::DinMidiBridge::is_connected)
    }
    /// Insert an SD card image, like inserting a card into the slot: no
    /// restart needed, the slot is always present (see `Engine::start`).
    pub fn insert_sd(&self, image: &std::path::Path) -> Result<(), String> {
        self.management
            .first()
            .ok_or("no management connection")?
            .insert_sd(image)
            .map_err(|e| e.to_string())
    }
    /// Eject the SD card, like pulling it out of the slot.
    pub fn eject_sd(&self) -> Result<(), String> {
        self.management
            .first()
            .ok_or("no management connection")?
            .eject_sd()
            .map_err(|e| e.to_string())
    }
    pub fn connected(&mut self) -> bool {
        !self.children.is_empty()
            && self
                .children
                .iter_mut()
                .all(|child| matches!(child.try_wait(), Ok(None)))
    }

    pub fn process_id(&self) -> Option<u32> {
        self.children.first().map(Child::id)
    }
}

impl Engine {
    /// Request QMP shutdown and wait for every child to exit successfully.
    /// On error, Drop still terminates and reaps any remaining children.
    pub fn shutdown_checked(&mut self) -> Result<(), String> {
        drop(self.control_server.take());
        drop(self.midi.take());
        for management in &self.management {
            management
                .quit()
                .map_err(|error| format!("QMP quit failed: {error}"))?;
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let mut pending = false;
            for child in &mut self.children {
                match child.try_wait().map_err(|error| error.to_string())? {
                    Some(status) if !status.success() => {
                        return Err(format!("QEMU exited unsuccessfully: {status}"));
                    }
                    Some(_) => {}
                    None => pending = true,
                }
            }
            if !pending {
                self.children.clear();
                self.management.clear();
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err("QEMU did not exit after QMP quit".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn verify_diagnostic_nor(model: l6fw::Model, nor: &[u8], main: &[u8]) -> Result<(), String> {
    let installed = nor
        .get(0x50000..0x1f2ff8)
        .ok_or("cannot identify MAIN in installed NOR")?;
    let Some((prefix, tail)) = installed.split_at_checked(main.len()) else {
        return Err("selected MAIN exceeds installed application slot".into());
    };
    let matches = prefix == main
        && match model {
            l6fw::Model::L6 => tail.iter().all(|byte| *byte == 0xff),
            l6fw::Model::L6max => {
                nor.get(0x1f7ff8..0x1f7ffc) == Some(&(main.len() as u32).to_le_bytes())
            }
        };
    if matches {
        Ok(())
    } else {
        Err("installed MAIN differs from the selected firmware; use matching state".into())
    }
}

#[cfg(test)]
mod diagnostic_image_tests {
    use super::*;

    #[test]
    fn ignores_no_mapped_application_tail_on_l6() {
        let main = [1, 2, 3, 4];
        let mut nor = vec![0xff; 0x200000];
        nor[0x50000..0x50004].copy_from_slice(&main);
        assert!(verify_diagnostic_nor(l6fw::Model::L6, &nor, &main).is_ok());
        nor[0x50004] = 0;
        assert!(verify_diagnostic_nor(l6fw::Model::L6, &nor, &main).is_err());
    }

    #[test]
    fn installed_l6max_length_must_match_the_guarded_extent() {
        let main = [0x12; 8];
        let mut nor = vec![0xff; 0x200000];
        nor[0x50000..0x50008].copy_from_slice(&main);
        assert!(verify_diagnostic_nor(l6fw::Model::L6max, &nor, &main).is_err());
        nor[0x1f7ff8..0x1f7ffc].copy_from_slice(&8u32.to_le_bytes());
        assert!(verify_diagnostic_nor(l6fw::Model::L6max, &nor, &main).is_ok());
        nor[0x50000] ^= 1;
        assert!(verify_diagnostic_nor(l6fw::Model::L6max, &nor, &main).is_err());
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        drop(self.control_server.take());
        drop(self.midi.take());
        for management in &self.management {
            let _ = management.quit();
        }
        // Give QEMU's QMP quit path time to close audio backends and flush
        // diagnostics before escalating to a signal. Sending SIGTERM
        // immediately after quit can interrupt that cleanup.
        let graceful_deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < graceful_deadline
            && self
                .children
                .iter_mut()
                .any(|c| matches!(c.try_wait(), Ok(None)))
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        for child in &mut self.children {
            if matches!(child.try_wait(), Ok(None)) {
                unsafe {
                    libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
                }
            }
        }
        let terminate_deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < terminate_deadline
            && self
                .children
                .iter_mut()
                .any(|c| matches!(c.try_wait(), Ok(None)))
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        for child in &mut self.children {
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

/// The reports whose `layout` an HLE machine may take its payloads from:
/// the one beside the image it boots and every composer's report in the
/// case's directory (the state's parent, which a restart's logs sit below),
/// so a MAIN an update installed finds its own. A staged patched update's
/// report is `patched-update.json`. The HLE picks the report whose patched
/// image is the MAIN it runs.
fn hle_layouts(
    firmware: &std::path::Path,
    logs: &std::path::Path,
    state: Option<&std::path::Path>,
) -> Vec<PathBuf> {
    fn collect(directory: &std::path::Path, depth: usize, reports: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth > 0 {
                    collect(&path, depth - 1, reports);
                }
            } else if path
                .file_name()
                .is_some_and(|name| name == "patch.json" || name == "patched-update.json")
            {
                reports.push(path);
            }
        }
    }
    let mut reports = Vec::new();
    collect(firmware, 0, &mut reports);
    collect(logs, 3, &mut reports);
    if let Some(case) = state
        .and_then(std::path::Path::parent)
        .filter(|case| logs.starts_with(case) && *case != logs)
    {
        collect(case, 3, &mut reports);
    }
    reports.sort();
    reports.dedup();
    reports
}

/// A guest clock speed: a finite number above zero.
pub fn parse_hle_speed(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(speed) if speed.is_finite() && speed > 0.0 => Ok(speed),
        _ => Err(format!("{text:?} is not a speed above zero")),
    }
}

/// Whether `machine` is the high-level emulator rather than QEMU. It serves
/// the same interfaces, so the engine only changes how it starts it.
pub fn is_hle(machine: &std::path::Path) -> bool {
    machine
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("l6-host-hle"))
}
