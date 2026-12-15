mod audio_cli;
mod debug_cli;
mod midi_cli;

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use l6ctl::{AudioTransport, ControlClient, InputSource, Request, RtosKind};
use l6fw::Model;
use l6max_host::controls::control_target;
use serde::Serialize;
use serde_json::{Value, json};
use std::{env, fmt::Display, path::PathBuf};

#[derive(Parser)]
#[command(
    about = "Inspect and control a running LiveTrak emulator",
    arg_required_else_help = true
)]
struct Cli {
    /// Socket exposed by the emulator's --control-socket option.
    #[arg(long, global = true)]
    socket: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Report the running model.
    Info,
    /// Interact with the scoped MAIN debugger.
    DebugSession,
    SdLoader {
        #[command(subcommand)]
        action: SdLoader,
    },
    QmpStatus,
    WarmReset {
        #[arg(default_value_t = 30)]
        timeout_s: u64,
    },
    SdCard {
        #[command(subcommand)]
        action: SdCard,
    },
    AudioInput {
        #[command(subcommand)]
        action: AudioInput,
    },
    Input {
        #[command(subcommand)]
        action: Input,
    },
    HeapCounters,
    Menu {
        name: String,
        path: Vec<String>,
    },
    MemoryRead {
        #[arg(value_parser = address)]
        address: u32,
        length: usize,
    },
    SymbolRead {
        symbol: String,
        length: usize,
    },
    MidiConfig,
    L6DinState,
    MixerLevel,
    PanelKey {
        code: u32,
    },
    SoundPadAssignment {
        pad: u8,
        path: Option<String>,
    },
    EffectEditor(Fixture),
    EffectSlot {
        #[command(flatten)]
        fixture: Fixture,
        #[arg(long)]
        active: bool,
        #[arg(long)]
        output: bool,
        #[arg(long)]
        applied: bool,
        #[arg(long)]
        refresh: bool,
        #[arg(long)]
        dialog: bool,
        #[arg(long)]
        parameter: Option<u8>,
        #[arg(long)]
        ring: Option<u8>,
    },
    UpdateState,
    InstallerOutcome,
    Usb {
        #[command(subcommand)]
        action: Usb,
    },
    UpdateGuiState,
    KnobPopup {
        #[arg(long)]
        text: bool,
    },
    KnobSdInspect(Fixture),
    KnobFirmwareInspect {
        report: PathBuf,
        main: PathBuf,
    },
    RecorderState,
    KnobParameterState,
    Rtos {
        #[arg(value_enum)]
        kind: Rtos,
        #[arg(long)]
        pretty: bool,
    },
    /// Tap a semantic control name or numeric target.
    #[command(visible_alias = "tap")]
    Button {
        target: String,
        #[arg(long, default_value_t = 50)]
        hold_ms: u32,
    },
    Down {
        target: String,
        duration_ms: u32,
    },
    Up {
        target: String,
    },
    Encoder(Motion),
    PanelKnob(Motion),
    Analog(Motion),
    SetAnalog {
        channel: u32,
        value: u16,
    },
    /// Prepare or analyze audio files without a guest.
    Audio {
        #[command(subcommand)]
        action: audio_cli::Command,
    },
    /// Send or receive native MIDI messages.
    Midi {
        #[command(subcommand)]
        action: midi_cli::Args,
    },
}

#[derive(clap::Args)]
struct Motion {
    channel: u32,
    #[arg(allow_negative_numbers = true)]
    steps: i32,
}

#[derive(clap::Args)]
struct Fixture {
    report: PathBuf,
    module: PathBuf,
}

impl Fixture {
    fn read(&self) -> Result<(Vec<u8>, Vec<u8>), String> {
        Ok((read(&self.report)?, read(&self.module)?))
    }
}

#[derive(Subcommand)]
enum SdLoader {
    Status,
    Site { index: u32 },
}

#[derive(Subcommand)]
enum SdCard {
    Insert { path: PathBuf },
    Eject,
}

#[derive(Subcommand)]
enum AudioInput {
    Status,
    Load {
        channel: u32,
        #[arg(action = clap::ArgAction::Set)]
        loaded: bool,
    },
    Play,
    Pause,
    Stop,
    Seek {
        ms: i32,
    },
}

#[derive(Subcommand)]
enum Input {
    Status {
        #[arg(value_parser = input_source)]
        source: InputSource,
    },
    Snapshot {
        #[arg(value_parser = input_source)]
        source: InputSource,
    },
    Ack {
        #[arg(value_parser = input_source)]
        source: InputSource,
        sequence: u32,
    },
}

#[derive(Subcommand)]
enum Usb {
    Attach,
    Release,
    Controller,
    Enumerate,
}

#[derive(Clone, Copy, ValueEnum)]
enum Rtos {
    Heap,
    Tasks,
    Scheduler,
    Objects,
    All,
}

impl From<Rtos> for RtosKind {
    fn from(kind: Rtos) -> Self {
        match kind {
            Rtos::Heap => Self::Heap,
            Rtos::Tasks => Self::Tasks,
            Rtos::Scheduler => Self::Scheduler,
            Rtos::Objects => Self::Objects,
            Rtos::All => Self::All,
        }
    }
}

fn input_source(value: &str) -> Result<InputSource, String> {
    match value {
        "main" => Ok(InputSource::Main),
        "panel" => Ok(InputSource::Panel),
        _ => Err("input source must be main or panel (input status|snapshot main|panel)".into()),
    }
}

fn address(value: &str) -> Result<u32, String> {
    if let Some(hex) = value.strip_prefix("0x") {
        u32::from_str_radix(hex, 16)
    } else {
        value.parse()
    }
    .map_err(|_| "invalid address".into())
}

fn target(model: Model, name: &str) -> Result<u32, String> {
    if let Ok(target) = name.parse::<u32>() {
        return (target < 54)
            .then_some(target)
            .ok_or_else(|| "numeric button target must be 0..53".into());
    }
    control_target(model, name)
}

fn read(path: &std::path::Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| error.to_string())
}

fn print<T: Serialize, E: Display>(result: Result<T, E>) -> Result<(), String> {
    let value = result.map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string(&value).map_err(|error| error.to_string())?
    );
    Ok(())
}

fn client(socket: Option<PathBuf>) -> Result<ControlClient, String> {
    socket
        .or_else(|| env::var_os("L6_CONTROL_SOCKET").map(PathBuf::from))
        .map(ControlClient::new)
        .ok_or_else(|| "provide --socket PATH or set L6_CONTROL_SOCKET".into())
}

fn audio_input(client: &ControlClient, action: AudioInput) -> Result<(), String> {
    let (operation, position) = match action {
        AudioInput::Status => return print(client.audio_input_status()),
        AudioInput::Load { channel, loaded } => {
            return print(client.audio_input_load(channel, loaded));
        }
        AudioInput::Play => (AudioTransport::Play, 0),
        AudioInput::Pause => (AudioTransport::Pause, 0),
        AudioInput::Stop => (AudioTransport::Stop, 0),
        AudioInput::Seek { ms } => (AudioTransport::Seek, ms),
    };
    print(client.audio_input_transport(operation, position))
}

fn run_socket(command: Command, client: &ControlClient) -> Result<(), String> {
    match command {
        Command::DebugSession => debug_cli::run(client),
        Command::Info => {
            let info = client
                .request(&Request::Info)
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&info).map_err(|error| error.to_string())?
            );
            Ok(())
        }
        Command::SdLoader {
            action: SdLoader::Status,
        } => print(client.sd_loader_status()),
        Command::SdLoader {
            action: SdLoader::Site { index },
        } => print(client.sd_loader_site(index)),
        Command::QmpStatus => print(client.qmp_status()),
        Command::WarmReset { timeout_s } => print(client.warm_reset(timeout_s)),
        Command::SdCard { action } => {
            let path = match action {
                SdCard::Eject => None,
                SdCard::Insert { path } => Some(
                    path.canonicalize()
                        .map_err(|e| e.to_string())?
                        .into_os_string()
                        .into_string()
                        .map_err(|_| "SD image path is not UTF-8")?,
                ),
            };
            print(client.sd_card(path))
        }
        Command::AudioInput { action } => audio_input(client, action),
        Command::Input {
            action: Input::Status { source },
        } => print(client.input_status(source)),
        Command::Input {
            action: Input::Snapshot { source },
        } => print(client.input_snapshot(source)),
        Command::Input {
            action: Input::Ack { source, sequence },
        } => print(client.input_ack(source, sequence)),
        Command::HeapCounters => print(client.heap_counters()),
        Command::Menu { name, path } => print(client.menu(&name, &path)),
        Command::MemoryRead { address, length } => print(client.read_main_memory(address, length)),
        Command::SymbolRead { symbol, length } => print(client.read_symbol(&symbol, length)),
        Command::MidiConfig => print(client.midi_config()),
        Command::L6DinState => print(client.l6_din_state()),
        Command::MixerLevel => print(client.mixer_level()),
        Command::PanelKey { code } => print(client.panel_key(code)),
        Command::SoundPadAssignment { pad, path } => print(client.sound_pad_assignment(pad, path)),
        Command::EffectEditor(fixture) => {
            let (report, module) = fixture.read()?;
            print(client.effect_editor(l6ctl::EffectEditorBinding::from_fixture(&report, &module)?))
        }
        Command::EffectSlot {
            fixture,
            active,
            output,
            applied,
            refresh,
            dialog,
            parameter,
            ring,
        } => {
            let (report, module) = fixture.read()?;
            print(client.effect_slot(
                l6ctl::EffectSlotBinding::from_fixture(&report, &module)?,
                l6ctl::EffectSlotFields {
                    active_effect: active,
                    output,
                    applied,
                    exit_refreshes: refresh,
                    dialog_active: dialog,
                    parameter_id: parameter,
                    ring_index: ring,
                    output_processor: None,
                },
            ))
        }
        Command::UpdateState => print(client.update_state()),
        Command::InstallerOutcome => print(client.installer_outcome()),
        Command::Usb {
            action: Usb::Attach,
        } => print(client.usb_attach()),
        Command::Usb {
            action: Usb::Release,
        } => print(client.usb_release()),
        Command::Usb {
            action: Usb::Controller,
        } => print(client.usb_controller()),
        Command::Usb {
            action: Usb::Enumerate,
        } => print(client.usb_enumerate()),
        Command::UpdateGuiState => print(client.update_gui_state()),
        Command::KnobPopup { text } => print(client.knob_popup(text)),
        Command::RecorderState => print(client.recorder_state()),
        Command::KnobParameterState => print(client.knob_parameter_state()),
        Command::Rtos { kind, pretty } => {
            let result = client.rtos(kind.into()).map_err(|e| e.to_string())?;
            if pretty {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
                );
                Ok(())
            } else {
                print(Ok::<_, String>(result))
            }
        }
        command => run_input(command, client),
    }
}

fn run_input(command: Command, client: &ControlClient) -> Result<(), String> {
    // Keep the existing info handshake for input commands.
    let info = client.request(&Request::Info).map_err(|e| e.to_string())?;
    let model = match info.get("model").and_then(Value::as_str) {
        Some("l6") => Model::L6,
        Some("l6max") => Model::L6max,
        Some(other) => return Err(format!("emulator returned unknown model {other:?}")),
        None => return Err("emulator info omitted model".into()),
    };
    match command {
        Command::Button {
            target: name,
            hold_ms,
        } => print(client.tap(target(model, &name)?, hold_ms)),
        Command::Down {
            target: name,
            duration_ms,
        } => print(client.down(target(model, &name)?, duration_ms)),
        Command::Up { target: name } => print(client.up(target(model, &name)?)),
        Command::Encoder(Motion { channel, steps }) => print(client.encoder(channel, steps)),
        Command::PanelKnob(Motion { channel, steps }) => print(client.panel_knob(channel, steps)),
        Command::Analog(Motion { channel, steps }) => print(client.analog(channel, steps)),
        Command::SetAnalog { channel, value } => print(client.set_analog(channel, value)),
        _ => unreachable!("only input commands require the info handshake"),
    }
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Command::Audio { action } => print(audio_cli::execute(action)),
        Command::Midi { action } => midi_cli::run(action).map_err(|error| error.json()),
        Command::KnobSdInspect(fixture) => {
            let (report, module) = fixture.read()?;
            print(l6ctl::KnobSdBinding::from_fixture(&report, &module))
        }
        Command::KnobFirmwareInspect { report, main } => print(
            l6ctl::KnobFirmwareBinding::from_fixture(&read(&report)?, &read(&main)?),
        ),
        command => run_socket(command, &client(cli.socket)?),
    }
}

fn main() {
    let cli = Cli::try_parse().unwrap_or_else(|error| {
        if error.use_stderr() {
            // Recover the selected subcommand so its syntax errors use the
            // same machine-readable envelope as its runtime errors.
            let partial = Cli::command()
                .ignore_errors(true)
                .try_get_matches_from(env::args_os());
            match partial
                .as_ref()
                .ok()
                .and_then(clap::ArgMatches::subcommand_name)
            {
                Some("midi") => {
                    eprintln!("{}", midi_cli::invalid_argument(error.to_string()).json());
                    std::process::exit(2);
                }
                Some("rtos") => {
                    eprintln!("{}", json!({"schema":1,"error":error.to_string()}));
                    std::process::exit(2);
                }
                _ => {}
            }
        }
        error.exit();
    });
    let rtos = matches!(cli.command, Command::Rtos { .. });
    let midi = matches!(cli.command, Command::Midi { .. });
    if let Err(error) = run(cli) {
        if midi {
            eprintln!("{error}");
        } else if rtos {
            eprintln!("{}", json!({"schema":1,"error":error}));
        } else {
            eprintln!("l6ctl: {error}");
        }
        std::process::exit(2);
    }
}
