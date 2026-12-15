//! Scripted, observational diagnostics using the production headless engine.
mod input;
mod managed;
mod midi;
mod popup_trigger;
#[cfg(test)]
mod probes;
mod usb;
use l6ctl::{
    AudioTransport, InputAckState, InputObserver, InputSource, OwnedControl, button_source,
};
use l6max_host::{
    engine::{Engine, Options},
    indicators::rings,
    panel::PanelFeed,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    version: u32,
    model: l6fw::Model,
    main_sha256: Option<String>,
    state: Option<PathBuf>,
    card: Option<PathBuf>,
    #[serde(default)]
    patches: Vec<String>,
    #[serde(default)]
    sd_patches: Vec<String>,
    #[serde(default = "wall_limit")]
    wall_timeout_s: u64,
    step: Vec<Step>,
}
fn wall_limit() -> u64 {
    600
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case", deny_unknown_fields)]
enum Step {
    Wait {
        guest_ms: u32,
    },
    AudioInputTransport {
        command: AudioInputCommand,
        #[serde(default)]
        position_ms: i32,
    },
    Press {
        #[serde(default)]
        target: Option<u32>,
        #[serde(default)]
        control: Option<String>,
        #[serde(default = "hold")]
        hold_ms: u32,
    },
    Button {
        #[serde(default)]
        target: Option<u32>,
        #[serde(default)]
        control: Option<String>,
        pressed: bool,
    },
    Encoder {
        channel: usize,
        steps: i32,
    },
    Snapshot {
        name: String,
    },
    Memory {
        name: String,
        address: Option<u32>,
        symbol: Option<String>,
        length: usize,
    },
    MemoryWrite {
        name: String,
        address: u32,
        bytes: Vec<u8>,
    },
    Heap {
        name: String,
    },
    FirmwareCall {
        name: String,
        address: u32,
        args: Vec<u32>,
        #[serde(default = "call_timeout_ms")]
        timeout_ms: u32,
    },
    Trace {
        name: String,
        contains: String,
        #[serde(default = "trace_limit")]
        limit: usize,
    },
    UsbDescriptors {
        name: String,
        #[serde(default = "usb_timeout_ms")]
        guest_timeout_ms: u32,
    },
    UsbControl {
        name: String,
        setup: [u8; 8],
    },
    UsbMidi {
        name: String,
        #[serde(default)]
        cable: u8,
        #[serde(default)]
        send: Vec<u8>,
        #[serde(default = "listen_ms")]
        listen_ms: u32,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum AudioInputCommand {
    Play,
    Pause,
    Stop,
    Seek,
}
fn hold() -> u32 {
    50
}
fn trace_limit() -> usize {
    100
}
fn call_timeout_ms() -> u32 {
    2_000
}
fn usb_timeout_ms() -> u32 {
    60_000
}
fn listen_ms() -> u32 {
    1_000
}

impl Recipe {
    fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
        Self::parse(&text)
    }
    fn parse(text: &str) -> Result<Self, String> {
        let mut recipe: Self = toml::from_str(&text).map_err(|e| e.to_string())?;
        if recipe.version != 1
            || recipe.step.is_empty()
            || recipe.step.len() > 2000
            || recipe.wall_timeout_s == 0
            || recipe.wall_timeout_s > 3600
        {
            return Err(
                "recipe requires version 1, a model, 1..2000 steps and a wall timeout of 1..3600 seconds"
                    .into(),
            );
        }
        let model = recipe.model;
        if recipe.main_sha256.as_ref().is_some_and(|hash| {
            hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        }) {
            return Err("main_sha256 must contain exactly 64 hexadecimal digits".into());
        }
        for step in &mut recipe.step {
            if let Step::Press {
                target, control, ..
            }
            | Step::Button {
                target, control, ..
            } = step
            {
                *target = Some(match (*target, control.as_deref()) {
                    (Some(target), None) => target,
                    (None, Some(control)) => l6max_host::controls::control_target(model, control)?,
                    _ => return Err("input steps need exactly one of target or control".into()),
                });
            }
        }
        let mut names = BTreeSet::new();
        let mut held_targets = BTreeSet::new();
        let mut usb_enumerated = false;
        for (index, step) in recipe.step.iter().enumerate() {
            validate_input(step, model, &mut held_targets)?;
            if let Step::Snapshot { name }
            | Step::Memory { name, .. }
            | Step::MemoryWrite { name, .. }
            | Step::Heap { name }
            | Step::FirmwareCall { name, .. }
            | Step::Trace { name, .. }
            | Step::UsbDescriptors { name, .. }
            | Step::UsbControl { name, .. }
            | Step::UsbMidi { name, .. } = step
            {
                if !names.insert(name) {
                    return Err("observation names must be unique".into());
                }
            }
            match step {
                Step::Memory {
                    name,
                    address,
                    symbol,
                    length,
                } => {
                    validate_name(name)?;
                    if recipe
                        .main_sha256
                        .as_ref()
                        .is_none_or(|v| v.len() != 64 || !v.bytes().all(|b| b.is_ascii_hexdigit()))
                        || *length == 0
                        || *length > 4096
                    {
                        return Err(
                            "memory requires a MAIN SHA-256 guard and a valid 1..4096-byte range"
                                .into(),
                        );
                    }
                    match (address, symbol.as_deref()) {
                        (Some(address), None) => {
                            l6max_host::memory::validate_diagnostic_range(*address, *length)?
                        }
                        (None, Some(symbol)) => {
                            if recipe.main_sha256.as_ref().is_none_or(|hash| {
                                !hash.eq_ignore_ascii_case(model.stock_main_sha256())
                            }) {
                                return Err(
                                    "symbol reads require the supported stock MAIN SHA-256".into(),
                                );
                            }
                            l6max_host::memory::symbol_address(model, symbol, *length)?;
                        }
                        _ => return Err("memory needs exactly one of address or symbol".into()),
                    }
                }
                Step::MemoryWrite {
                    name,
                    address,
                    bytes,
                } => {
                    validate_name(name)?;
                    let end = address.checked_add(bytes.len() as u32);
                    if recipe
                        .main_sha256
                        .as_ref()
                        .is_none_or(|v| v.len() != 64 || !v.bytes().all(|b| b.is_ascii_hexdigit()))
                        || bytes.is_empty()
                        || bytes.len() > 256
                        || *address < 0x8000_0000
                        || end.is_none_or(|end| end > 0x8200_0000)
                    {
                        return Err("memory-write requires a MAIN SHA-256 guard and a 1..256-byte range in MAIN RAM (0x80000000..0x82000000)".into());
                    }
                }
                Step::FirmwareCall {
                    name,
                    address,
                    args,
                    timeout_ms,
                } => {
                    validate_name(name)?;
                    if recipe
                        .main_sha256
                        .as_ref()
                        .is_none_or(|v| v.len() != 64 || !v.bytes().all(|b| b.is_ascii_hexdigit()))
                        || *address < 0x8000_0000
                        || *address >= 0x8020_0000
                        || address & 1 != 0
                        || !(1..=5).contains(&args.len())
                        || *timeout_ms == 0
                        || *timeout_ms > 10_000
                    {
                        return Err("firmware-call requires a MAIN SHA-256 guard, an even MAIN address, 1..5 arguments and a timeout of 1..10000 ms".into());
                    }
                }
                Step::Snapshot { name } => validate_name(name)?,
                Step::Heap { name } => validate_name(name)?,
                Step::UsbDescriptors {
                    name,
                    guest_timeout_ms,
                } => {
                    validate_name(name)?;
                    if *guest_timeout_ms == 0 || *guest_timeout_ms > 600_000 {
                        return Err(
                            "usb-descriptors timeout must be 1..600000 guest milliseconds".into(),
                        );
                    }
                    usb_enumerated = true;
                }
                Step::UsbControl { name, setup } => {
                    validate_name(name)?;
                    if !usb_enumerated {
                        return Err(format!(
                            "step {} usb-control needs a preceding usb-descriptors step",
                            index + 1
                        ));
                    }
                    if usize::from(u16::from_le_bytes([setup[6], setup[7]]))
                        > l6max_host::usb::CONTROL_MAX_DATA
                    {
                        return Err(format!(
                            "step {} usb-control data stage exceeds {} bytes",
                            index + 1,
                            l6max_host::usb::CONTROL_MAX_DATA
                        ));
                    }
                    if setup[0] & 0x80 == 0 && (setup[6] != 0 || setup[7] != 0) {
                        return Err(
                            "usb-control supports IN requests and OUT requests without data".into(),
                        );
                    }
                }
                Step::UsbMidi {
                    name,
                    cable,
                    send,
                    listen_ms,
                } => {
                    validate_name(name)?;
                    if !usb_enumerated {
                        return Err(format!(
                            "step {} usb-midi needs a preceding usb-descriptors step",
                            index + 1
                        ));
                    }
                    if *cable > 15 || send.len() > 4096 || *listen_ms > 60_000 {
                        return Err("usb-midi needs cable 0..15, at most 4096 bytes and listen_ms up to 60000".into());
                    }
                }
                Step::Trace {
                    name,
                    contains,
                    limit,
                } => {
                    validate_name(name)?;
                    if contains.is_empty() || contains.len() > 256 || *limit == 0 || *limit > 1000 {
                        return Err("trace needs a nonempty pattern and limit of 1..1000".into());
                    }
                }
                _ => {}
            }
        }
        Ok(recipe)
    }
}
fn validate_input(step: &Step, model: l6fw::Model, held: &mut BTreeSet<u32>) -> Result<(), String> {
    match step {
        Step::Wait { guest_ms } if *guest_ms == 0 || *guest_ms > 600_000 => {
            Err("wait must be 1..600000 guest milliseconds".into())
        }
        Step::AudioInputTransport {
            command,
            position_ms,
        } if *position_ms < 0
            || (!matches!(command, AudioInputCommand::Seek) && *position_ms != 0) =>
        {
            Err("audio input position must be nonnegative and is only valid for seek".into())
        }
        Step::Press {
            target: Some(target),
            hold_ms,
            ..
        } if *target >= 54 || *hold_ms == 0 || *hold_ms > 60_000 => {
            Err("invalid input target or hold".into())
        }
        Step::Button {
            target: Some(target),
            pressed,
            ..
        } => validate_button(held, *target, *pressed),
        Step::Encoder { channel, steps }
            if *channel == 0
                || *channel as usize > model.channels()
                || *steps == 0
                || steps.unsigned_abs() > 1000 =>
        {
            Err("invalid encoder channel or steps".into())
        }
        _ => Ok(()),
    }
}
fn validate_button(held: &mut BTreeSet<u32>, target: u32, pressed: bool) -> Result<(), String> {
    if target >= 54 {
        return Err("invalid input target".into());
    }
    let changed = if pressed {
        held.insert(target)
    } else {
        held.remove(&target)
    };
    if !changed {
        return Err("input target is already in that state".into());
    }
    Ok(())
}
fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(
            "observation name must be 1..64 letters, digits, hyphens or underscores".into(),
        );
    }
    Ok(())
}
struct Guest {
    engine: Engine,
    panel: PanelFeed,
    input: InputObserver,
    display_available: std::cell::Cell<bool>,
}

impl Guest {
    fn control(&self) -> OwnedControl<'_> {
        OwnedControl::new(&self.engine)
    }

    fn guest_ms(&self) -> u32 {
        self.input.snapshot(InputSource::Panel).guest_ms
    }

    fn sample_display(&self) -> Result<(), String> {
        if self
            .panel
            .sample()
            .map_err(|error| error.to_string())?
            .is_some()
        {
            self.display_available.set(true);
        }
        Ok(())
    }
}

fn wait(guest: &Guest, ms: u32, deadline: Instant) -> Result<(), String> {
    let start = guest.guest_ms();
    while guest.guest_ms().wrapping_sub(start) < ms {
        if Instant::now() >= deadline {
            return Err("diagnostic wall timeout".into());
        }
        if guest.input.snapshot(InputSource::Main).powered_off {
            return Err("guest powered off".into());
        }
        guest.sample_display()?;
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}
/// Enumerate the device once the firmware's controller runs, then read every
/// string it references plus the optional descriptors a host may request.
fn usb_descriptors(
    guest: &Guest,
    options: &Options,
    name: &str,
    guest_timeout_ms: u32,
    deadline: Instant,
) -> Result<(Value, l6max_host::usb::Configuration), String> {
    let control = guest.control();
    let start = guest.guest_ms();
    let budget = control
        .usb_panel_budget(deadline, start, guest_timeout_ms)
        .map_err(|error| error.to_string())?;
    control
        .usb_attach_before(&budget)
        .map_err(|error| error.to_string())?;
    while !control
        .usb_controller_before(&budget)
        .map_err(|error| error.to_string())?
    {
        wait(guest, 25, deadline)?;
    }
    let (device, config, configuration) = control
        .usb_enumerate_before(&budget)
        .map_err(|error| error.to_string())?;
    fs::write(options.logs.join(format!("{name}-device.bin")), &device)
        .map_err(|e| e.to_string())?;
    fs::write(options.logs.join(format!("{name}-config.bin")), &config)
        .map_err(|e| e.to_string())?;
    let decoded_device = usb::device(&device)?;
    let decoded = usb::configuration(&config)?;
    let mut indices: BTreeSet<u8> = decoded["strings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_u64().map(|v| v as u8))
        .collect();
    indices.extend(
        [14, 15, 16]
            .iter()
            .map(|&offset| device[offset])
            .filter(|&index| index != 0),
    );
    let request = |setup: [u8; 8]| -> Result<Value, String> {
        match control.usb_control_before(setup, &[], &budget) {
            Ok(data) => Ok(json!({"bytes":data})),
            Err(error) if usb_stall(&error) => Ok(json!({"error":error.to_string()})),
            Err(error) => Err(error.to_string()),
        }
    };
    let languages = request([0x80, 6, 0, 3, 0, 0, 0xff, 0])?;
    let language = languages["bytes"]
        .as_array()
        .filter(|bytes| bytes.len() >= 4)
        .map(|bytes| {
            [
                bytes[2].as_u64().unwrap() as u8,
                bytes[3].as_u64().unwrap() as u8,
            ]
        })
        .unwrap_or([0x09, 0x04]);
    let mut strings = serde_json::Map::new();
    for index in indices {
        let setup = [0x80, 6, index, 3, language[0], language[1], 0xff, 0];
        let value = match control.usb_control_before(setup, &[], &budget) {
            Ok(bytes) => usb::string(&bytes)
                .map(Value::from)
                .unwrap_or_else(|error| json!({"error":error})),
            Err(error) if usb_stall(&error) => json!({"error":error.to_string()}),
            Err(error) => return Err(error.to_string()),
        };
        strings.insert(index.to_string(), value);
    }
    Ok((
        json!({
            "action":"usb-descriptors",
            "name":name,
            "device":decoded_device,
            "configuration":decoded,
            "languages":languages,
            "strings":strings,
            "device_qualifier":request([0x80, 6, 0, 6, 0, 0, 10, 0])?,
            "other_speed_configuration":request([0x80, 6, 0, 7, 0, 0, 0xff, 0])?,
            "bos":request([0x80, 6, 0, 0x0f, 0, 0, 0xff, 0])?,
            "device_file":format!("{name}-device.bin"),
            "configuration_file":format!("{name}-config.bin"),
        }),
        configuration,
    ))
}
fn usb_stall(error: &l6ctl::ControlError) -> bool {
    matches!(error, l6ctl::ControlError::Io(error) if error.raw_os_error() == Some(libc::EPIPE))
}

impl Recipe {
    fn needs_gdb(&self) -> bool {
        self.step
            .iter()
            .any(|step| matches!(step, Step::MemoryWrite { .. } | Step::FirmwareCall { .. }))
    }
}

fn run_recipe(
    recipe_path: &Path,
    recipe: Recipe,
    options: Options,
    managed: bool,
) -> Result<Value, String> {
    if recipe.needs_gdb() && options.gdb_socket.is_none() {
        return Err("debugger actions require --gdb-socket".into());
    }
    let mut report = json!({"schema": 1, "model": recipe.model.name(), "recipe": recipe_path,
        "main_sha256": null, "outcome": "running", "failed_step": null, "error": null, "events": []});
    let report_path = options.logs.join("diagnostic.json");
    if managed {
        managed::write_json(&report_path, &report)?;
    }
    let (engine, main_sha256) =
        Engine::start_diagnostic(&options, recipe.model, recipe.main_sha256.as_deref())?;
    let panel = PanelFeed::new(&engine)?;
    let input = OwnedControl::new(&engine)
        .input_observer()
        .map_err(|error| error.to_string())?;
    let guest = Guest {
        engine,
        input,
        panel,
        display_available: std::cell::Cell::new(false),
    };
    let firmware_model = recipe.model;
    report["main_sha256"] = main_sha256.into();
    if managed {
        fs::write(options.logs.join("recipe-running"), []).map_err(|error| error.to_string())?;
    }
    let deadline = Instant::now() + Duration::from_secs(recipe.wall_timeout_s);
    let control = guest.control();
    let mut midi = None;
    let mut usb_attached = false;
    let outcome = (|| -> Result<(), String> {
        for (index, step) in recipe.step.iter().enumerate() {
            if Instant::now() >= deadline {
                return Err("diagnostic wall timeout".into());
            }
            if managed {
                eprintln!(
                    "l6dbg step {}/{}: {}",
                    index + 1,
                    recipe.step.len(),
                    step.label()
                );
                report["failed_step"] = (index + 1).into();
                managed::write_json(&report_path, &report)?;
            }
            let evidence = match step {
                Step::Wait { guest_ms } => {
                    wait(&guest, *guest_ms, deadline)?;
                    json!({"action":"wait","requested_ms":guest_ms})
                }
                Step::AudioInputTransport {
                    command,
                    position_ms,
                } => {
                    let (name, operation) = match command {
                        AudioInputCommand::Play => ("play", AudioTransport::Play),
                        AudioInputCommand::Pause => ("pause", AudioTransport::Pause),
                        AudioInputCommand::Stop => ("stop", AudioTransport::Stop),
                        AudioInputCommand::Seek => ("seek", AudioTransport::Seek),
                    };
                    let sequence = control
                        .audio_input_transport(operation, *position_ms)
                        .map_err(|error| error.to_string())?
                        .sequence;
                    loop {
                        match control
                            .input_ack(InputSource::Main, sequence)
                            .map_err(|error| error.to_string())?
                            .state
                        {
                            InputAckState::Applied => break,
                            InputAckState::Rejected => {
                                return Err("audio input transport rejected".into());
                            }
                            _ => {}
                        }
                        if Instant::now() >= deadline {
                            return Err("audio input transport was not acknowledged".into());
                        }
                        thread::sleep(Duration::from_millis(5));
                    }
                    json!({"action":"audio-input-transport","command":name,"position_ms":position_ms,"sequence":sequence})
                }
                Step::Press {
                    target: Some(target),
                    hold_ms,
                    ..
                } => {
                    let receipt = control.tap(*target, *hold_ms).map_err(|e| e.to_string())?;
                    wait(&guest, hold_ms.saturating_add(100), deadline)?;
                    let ack = control
                        .input_ack(
                            button_source(*target).expect("validated button target"),
                            receipt.sequence,
                        )
                        .map_err(|error| error.to_string())?;
                    json!({"action":"press","target":target,"hold_ms":hold_ms,"input_ack":ack})
                }
                Step::Button {
                    target: Some(target),
                    pressed,
                    ..
                } => {
                    let receipt = if *pressed {
                        control.down(*target, 50)
                    } else {
                        control.up(*target)
                    }
                    .map_err(|e| e.to_string())?;
                    wait(&guest, 200, deadline)?;
                    let ack = control
                        .input_ack(
                            button_source(*target).expect("validated button target"),
                            receipt.sequence,
                        )
                        .map_err(|error| error.to_string())?;
                    json!({"action":"button","target":target,"pressed":pressed,"input_ack":ack})
                }
                Step::Encoder { channel, steps } => {
                    let receipt = control
                        .panel_knob(*channel as u32, *steps)
                        .map_err(|e| e.to_string())?;
                    wait(&guest, 200, deadline)?;
                    let ack = control
                        .input_ack(InputSource::Panel, receipt.sequence)
                        .map_err(|error| error.to_string())?;
                    json!({"action":"encoder","channel":channel,"steps":steps,"input_ack":ack})
                }
                Step::Snapshot { name } => {
                    guest.sample_display()?;
                    let display_available = guest.display_available.get();
                    let status = guest.input.snapshot(InputSource::Panel);
                    let panel = guest.panel.data([false; 54], true);
                    fs::write(
                        options.logs.join(format!("{name}.txt")),
                        panel.display_ascii(),
                    )
                    .map_err(|e| e.to_string())?;
                    let display_raw = if display_available {
                        let filename = format!("{name}.oled");
                        fs::write(options.logs.join(&filename), panel.display)
                            .map_err(|e| e.to_string())?;
                        Some(filename)
                    } else {
                        None
                    };
                    let visible = firmware_model.channels();
                    json!({"action":"snapshot","name":name,"indicators":status.indicators,"main_gpio":panel.main_gpio,"indicator_levels":status.indicator_levels,"ring_levels":&l6max_host::indicators::ring_levels(status.indicator_levels)[..visible],"rings":&rings(status.indicators)[..visible],"display_available":display_available,"display_ascii":format!("{name}.txt"),"display_raw":display_raw})
                }
                Step::Memory {
                    name,
                    address,
                    symbol,
                    length,
                } => {
                    let data = match symbol {
                        Some(symbol) => control.read_symbol_before(symbol, *length, deadline),
                        None => control.read_diagnostic_memory_before(
                            address.expect("validated address"),
                            *length,
                            deadline,
                        ),
                    }
                    .map_err(|error| error.to_string())?;
                    json!({"action":"memory","name":name,"address":format!("{:#010x}",data.address),"bytes":data.bytes})
                }
                Step::Heap { name } => {
                    let heap = control
                        .checked_heap_before(deadline)
                        .map_err(|error| error.to_string())?;
                    json!({"action":"heap","name":name,"heap":heap,"peak_used":heap.peak_used()})
                }
                Step::MemoryWrite {
                    name,
                    address,
                    bytes,
                } => {
                    let readback = debug(&control, deadline, |session| {
                        session.write_memory_before(*address, bytes, deadline)?;
                        let readback =
                            session.guest_read_before(*address, bytes.len(), deadline)?;
                        if readback != *bytes {
                            return Err(format!(
                                "MAIN RAM write at {address:#010x} read back as {readback:02x?}, expected {bytes:02x?}"
                            ));
                        }
                        Ok(readback)
                    })?;
                    json!({"action":"memory-write","name":name,"address":format!("{address:#010x}"),"bytes":bytes,"readback":readback})
                }
                Step::FirmwareCall {
                    name,
                    address,
                    args,
                    timeout_ms,
                } => {
                    let deadline = deadline
                        .min(Instant::now() + Duration::from_millis(u64::from(*timeout_ms)));
                    let stop = debug(&control, deadline, |session| {
                        session.call_thumb_before(*address, args, deadline)
                    })?;
                    json!({"action":"firmware-call","name":name,"address":format!("{address:#010x}"),"args":args,"stop":stop})
                }
                Step::Press { target: None, .. } | Step::Button { target: None, .. } => {
                    unreachable!("recipe parsing resolves input targets")
                }
                Step::UsbDescriptors {
                    name,
                    guest_timeout_ms,
                } => {
                    if usb_attached {
                        let budget = l6max_host::usb::Budget::new(deadline, || false);
                        control
                            .usb_release_before(&budget)
                            .map_err(|error| error.to_string())?;
                    }
                    let (evidence, configuration) =
                        usb_descriptors(&guest, &options, name, *guest_timeout_ms, deadline)?;
                    usb_attached = true;
                    midi = configuration.midi;
                    evidence
                }
                Step::UsbMidi {
                    name,
                    cable,
                    send,
                    listen_ms,
                } => {
                    let endpoints =
                        midi.ok_or("usb-midi needs a preceding usb-descriptors step")?;
                    let budget = l6max_host::usb::Budget::new(deadline, || false);
                    let mut receiver = control
                        .raw_usb_midi_enumerated(endpoints)
                        .map_err(|error| error.to_string())?;
                    receiver
                        .send_bytes_before(*cable, send, &budget)
                        .map_err(|error| error.to_string())?;
                    let start = guest.guest_ms();
                    let mut received = Vec::new();
                    let mut detached = false;
                    while guest.guest_ms().wrapping_sub(start) < *listen_ms {
                        match receiver.poll_bytes_before(&budget) {
                            Ok(Some(bytes)) => received.extend(bytes),
                            Ok(None) => wait(&guest, 5, deadline)?,
                            Err(error) if error.raw_os_error() == Some(libc::ENODEV) => {
                                detached = true;
                                midi = None;
                                break;
                            }
                            Err(error) => return Err(error.to_string()),
                        }
                    }
                    let messages: Vec<_> = l6max_host::usb_midi::decode(&received)
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .map(|(cable, bytes)| json!({"cable":cable,"bytes":bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()}))
                        .collect();
                    json!({"action":"usb-midi","name":name,"cable":cable,"sent":send.len(),"received":messages,"detached":detached})
                }
                Step::UsbControl { name, setup } => {
                    let budget = l6max_host::usb::Budget::new(deadline, || false);
                    let (data, error) = match control.usb_control_before(*setup, &[], &budget) {
                        Ok(data) => (Some(data), None),
                        Err(error) if usb_stall(&error) => (None, Some(error.to_string())),
                        Err(error) => return Err(error.to_string()),
                    };
                    json!({"action":"usb-control","name":name,"setup":setup,"data":data,"error":error})
                }
                Step::Trace {
                    name,
                    contains,
                    limit,
                } => {
                    let path = options.logs.join(if options.trace_sd {
                        "sdhci.trace"
                    } else {
                        "engine.trace"
                    });
                    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
                    let size = file.metadata().map_err(|e| e.to_string())?.len();
                    let offset = size.saturating_sub(2 * 1024 * 1024);
                    file.seek(SeekFrom::Start(offset))
                        .map_err(|e| e.to_string())?;
                    let mut bytes = Vec::new();
                    file.take(2 * 1024 * 1024)
                        .read_to_end(&mut bytes)
                        .map_err(|e| e.to_string())?;
                    let text = String::from_utf8_lossy(&bytes);
                    let lines: Vec<_> = text
                        .lines()
                        .filter(|line| line.contains(contains))
                        .rev()
                        .take(*limit)
                        .map(|line| line.chars().take(4096).collect::<String>())
                        .collect();
                    json!({"action":"trace","name":name,"contains":contains,"tail_truncated":offset > 0,"lines":lines.into_iter().rev().collect::<Vec<_>>()})
                }
            };
            report["events"]
                .as_array_mut()
                .expect("events array")
                .push(json!({"step":index+1,"guest_ms":guest.guest_ms(),"observation":evidence}));
            report["failed_step"] = Value::Null;
            if managed {
                managed::write_json(&report_path, &report)?;
            }
        }
        Ok(())
    })();
    if managed {
        report["phase"] = "cleanup".into();
        managed::write_json(&report_path, &report)?;
    }
    let cleanup = guest
        .engine
        .shutdown_diagnostic(Instant::now() + Duration::from_secs(4));
    let outcome = match (outcome, cleanup) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) => {
            report["phase"] = "step".into();
            Err(error)
        }
        (Ok(()), Err(cleanup)) => Err(cleanup),
        (Err(error), Err(cleanup)) => {
            report["phase"] = "step".into();
            report["cleanup_error"] = cleanup.as_str().into();
            Err(format!("{error}; shutdown: {cleanup}"))
        }
    };
    report["outcome"] = if outcome.is_ok() { "complete" } else { "error" }.into();
    if let Err(error) = &outcome {
        report["error"] = error.as_str().into();
        if report["failed_step"].is_null() && report["phase"] == "step" {
            report["failed_step"] =
                (report["events"].as_array().expect("events array").len() + 1).into();
        }
    } else {
        report["phase"] = "complete".into();
    }
    managed::write_json(&report_path, &report)?;
    outcome?;
    Ok(report)
}
fn debug<T>(
    control: &OwnedControl<'_>,
    deadline: Instant,
    operation: impl FnOnce(&mut l6max_host::debug::Session) -> Result<T, String>,
) -> Result<T, String> {
    let mut session = control
        .diagnostic_debug_session_before(deadline)
        .map_err(|error| error.to_string())?;
    let result = operation(&mut session);
    let cleanup_deadline = Instant::now() + Duration::from_secs(2);
    let cleanup = if result.is_ok() {
        session.close_before(cleanup_deadline)
    } else {
        session.close_stopped_before(cleanup_deadline)
    };
    match (result, cleanup) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
        (Err(error), Err(cleanup)) => Err(format!("{error}; debugger cleanup: {cleanup}")),
    }
}

fn main() {
    if let Err(error) = execute() {
        eprintln!("l6dbg: {error}");
        std::process::exit(1);
    }
}
#[derive(clap::Parser)]
#[command(
    about = "Observe a disposable LiveTrak emulator guest",
    args_override_self = true
)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(clap::Subcommand)]
enum CliCommand {
    /// List the checked-in diagnostic recipes.
    List,
    /// Validate a recipe without booting.
    Check { recipe: OsString },
    /// Prepare and run a named or local diagnostic recipe.
    Run {
        recipe: OsString,
        #[command(flatten)]
        launch: managed::Launch,
    },
    /// Observe recorder, sound-pad, GPIO and panel behavior.
    #[command(
        after_help = "Probe selectors include L6_RECORDER_RECORD_STOP, L6MAX_RECORDER_PLAYBACK_PROBE, L6_SOUND_PAD_PLAYBACK_PROBE and L6_MAIN_BUTTON_LED_TRACE. Defaults: volatile state, no SD card and fresh logs. See docs/development/tools/l6dbg.md#focused-probes."
    )]
    Input {
        #[command(flatten)]
        engine: l6max_host::engine::EngineArgs,
    },
    /// Observe DIN routing and Editor MIDI with CoreMIDI on macOS.
    #[command(
        after_help = "Probe selectors include L6_DIN_TRACE_DISPATCH, L6_DIN_USB_FORWARDING and L6_EDITOR_DUMP_PROBE. Defaults: volatile state, no SD card and fresh logs. See docs/development/tools/l6dbg.md#focused-probes."
    )]
    Midi {
        #[command(flatten)]
        engine: l6max_host::engine::EngineArgs,
    },
    /// Observe the recorder refresh callback and knob popup.
    PopupTrigger {
        #[command(flatten)]
        engine: l6max_host::engine::EngineArgs,
    },
    #[command(name = "_managed", hide = true)]
    Managed {
        source: PathBuf,
        run_directory: PathBuf,
        socket: OsString,
        // The supervisor forwards the original run arguments.
        #[arg(hide = true)]
        selector: OsString,
        #[command(flatten)]
        launch: managed::Launch,
    },
    /// Run a recipe with explicit engine options.
    #[command(external_subcommand)]
    Recipe(Vec<OsString>),
}

#[derive(clap::Parser)]
#[command(name = "l6dbg", args_override_self = true)]
struct ExplicitRecipe {
    recipe: PathBuf,
    #[command(flatten)]
    engine: l6max_host::engine::EngineArgs,
}

fn execute() -> Result<(), String> {
    use clap::Parser;
    match Cli::parse().command {
        CliCommand::List => {
            managed::list();
            Ok(())
        }
        CliCommand::Check { recipe } => managed::check_recipe(&recipe),
        CliCommand::Run { recipe, launch } => {
            managed::run(&recipe, launch, env::args_os().skip(2).collect())
        }
        CliCommand::Managed {
            source,
            run_directory,
            socket,
            launch,
            ..
        } => managed::child(&source, &run_directory, socket, launch),
        CliCommand::Input { engine } => input::run(probe_options(engine)?),
        CliCommand::Midi { engine } => midi::run(probe_options(engine)?),
        CliCommand::PopupTrigger { engine } => {
            popup_trigger::run(probe_options(engine)?).map_err(|error| error.to_string())
        }
        CliCommand::Recipe(arguments) => {
            let parsed =
                ExplicitRecipe::parse_from(std::iter::once("l6dbg".into()).chain(arguments));
            if !parsed.engine.has_state_choice() {
                return Err("specify --volatile or an explicit disposable --state-dir".into());
            }
            if !parsed.engine.has_log_directory() {
                return Err("specify --logs with a new artifact directory".into());
            }
            let recipe = Recipe::load(&parsed.recipe)?;
            let mut options = Options::from_cli(parsed.engine)?;
            if options.auto_setup {
                options.prepare()?;
                options.auto_setup = false;
            }
            create_logs(&options.logs)?;
            let report = run_recipe(&parsed.recipe, recipe, options, false)?;
            let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
            println!("{text}");
            Ok(())
        }
    }
}

fn default_logs() -> PathBuf {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    l6max_host::paths::repository_root()
        .join("emulator/logs")
        .join(format!("l6dbg-{now}-{}", std::process::id()))
}

fn probe_options(mut args: l6max_host::engine::EngineArgs) -> Result<Options, String> {
    let default = default_logs();
    args.use_volatile_by_default();
    args.set_default_logs(default.clone());
    let mut options = Options::from_cli(args)?;
    // Implicit GUI media can be writable. A probe uses a card only when the caller selects it.
    if options.sd_image.is_none() {
        options.no_sd = true;
        options.sd_patches.get_or_insert_default();
        options.effect_replacements.get_or_insert_default();
    }
    if options.logs == default {
        create_logs(&options.logs)?;
    } else {
        fs::create_dir_all(&options.logs).map_err(|error| error.to_string())?;
    }
    options.logs = options
        .logs
        .canonicalize()
        .map_err(|error| error.to_string())?;
    eprintln!("l6dbg artifacts: {}", options.logs.display());
    Ok(options)
}

fn create_logs(logs: &Path) -> Result<(), String> {
    let parent = logs
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    fs::create_dir(logs).map_err(|e| {
        format!(
            "cannot create new artifact directory {}: {e}",
            logs.display()
        )
    })?;
    Ok(())
}

impl Step {
    fn label(&self) -> &str {
        match self {
            Self::Snapshot { name }
            | Self::Memory { name, .. }
            | Self::MemoryWrite { name, .. }
            | Self::Heap { name }
            | Self::FirmwareCall { name, .. }
            | Self::Trace { name, .. }
            | Self::UsbDescriptors { name, .. }
            | Self::UsbControl { name, .. }
            | Self::UsbMidi { name, .. } => name,
            Self::Wait { .. } => "wait",
            Self::AudioInputTransport { .. } => "audio-input-transport",
            Self::Press { .. } => "press",
            Self::Button { .. } => "button",
            Self::Encoder { .. } => "encoder",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Recipe;

    #[test]
    fn managed_child_accepts_forwarded_run_arguments() {
        use clap::Parser;

        let cli = super::Cli::try_parse_from([
            "l6dbg",
            "_managed",
            "recipe.toml",
            "artifacts",
            "",
            "--no-build",
            "startup-l6",
            "--logs",
            "requested-artifacts",
        ])
        .unwrap();
        let super::CliCommand::Managed {
            run_directory,
            socket,
            selector,
            ..
        } = cli.command
        else {
            panic!("expected the managed child command");
        };
        assert_eq!(run_directory, std::path::Path::new("artifacts"));
        assert!(socket.is_empty());
        assert_eq!(selector, "startup-l6");
    }

    #[test]
    fn legacy_probes_only_use_state_and_media_when_supplied() {
        let scratch = tempfile::tempdir().unwrap();
        let logs = scratch.path().join("logs");
        use clap::Parser;
        let args = [
            "l6dbg".into(),
            "input".into(),
            "--no-auto-setup".into(),
            "--logs".into(),
            logs.into_os_string(),
        ];
        let parse = |args: Vec<std::ffi::OsString>| {
            let super::CliCommand::Input { engine } =
                super::Cli::try_parse_from(args).unwrap().command
            else {
                panic!("expected input probe");
            };
            super::probe_options(engine).unwrap()
        };
        let options = parse(args.to_vec());
        assert!(options.state_dir.is_none() && options.no_sd);
        let state = scratch.path().join("state");
        let card = scratch.path().join("card.img");
        let options = parse(
            args.into_iter()
                .chain([
                    "--state-dir".into(),
                    state.clone().into_os_string(),
                    "--sd-image".into(),
                    card.clone().into_os_string(),
                ])
                .collect(),
        );
        assert_eq!(options.state_dir, Some(state));
        assert_eq!(options.sd_image, Some(card));
        assert!(!options.no_sd);
    }

    #[test]
    fn audio_input_transport_validates_commands_and_positions() {
        let header = "version=1\nmodel='l6max'\n[[step]]\naction='audio-input-transport'\n";
        for command in ["play", "pause", "stop", "seek"] {
            assert!(Recipe::parse(&format!("{header}command='{command}'\n")).is_ok());
        }
        assert!(Recipe::parse(&format!("{header}command='seek'\nposition_ms=120\n")).is_ok());
        assert!(Recipe::parse(&format!("{header}command='seek'\nposition_ms=-1\n")).is_err());
        assert!(Recipe::parse(&format!("{header}command='play'\nposition_ms=1\n")).is_err());
        assert!(Recipe::parse(&format!("{header}command='rewind'\n")).is_err());
    }

    #[test]
    fn checked_in_recipes_parse() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut paths = vec![dir.join("example.toml")];
        for entry in std::fs::read_dir(dir.join("recipes")).unwrap() {
            paths.push(entry.unwrap().path());
        }
        for path in paths {
            Recipe::load(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        }
    }

    #[test]
    fn address_sensitive_observations_require_a_revision_guard() {
        let base = "version=1\nmodel='l6'\n[[step]]\naction='memory'\nname='test'\naddress=536870912\nlength=4\n";
        assert!(Recipe::parse(base).err().unwrap().contains("SHA-256"));
        let guarded = format!(
            "version=1\nmodel='l6'\nmain_sha256='{}'\n[[step]]\naction='memory'\nname='test'\naddress=536870912\nlength=4\n",
            "a".repeat(64)
        );
        assert!(Recipe::parse(&guarded).is_ok());
        assert!(Recipe::parse(&guarded.replace("length=4", "length=4097")).is_err());
    }

    #[test]
    fn rejects_invalid_controls_and_unsafe_observation_names() {
        assert!(Recipe::parse("version=1\nmodel='l6'\n[[step]]\naction='snapshot'\nname='same'\n[[step]]\naction='snapshot'\nname='same'\n").is_err());
        assert!(
            Recipe::parse(
                "version=1\nmodel='l6'\n[[step]]\naction='encoder'\nchannel=7\nsteps=1\n"
            )
            .is_err()
        );
        assert!(
            Recipe::parse("version=1\nmodel='l6'\n[[step]]\naction='snapshot'\nname='../bad'\n")
                .is_err()
        );
        assert!(
            Recipe::parse(
                "version=1\nmodel='l6'\n[[step]]\naction='trace'\nname='log'\ncontains=''\n"
            )
            .is_err()
        );
    }

    #[test]
    fn held_inputs_require_valid_order_and_targets() {
        let header = "version=1\nmodel='l6max'\n";
        let down = "[[step]]\naction='button'\ntarget=47\npressed=true\n";
        let up = "[[step]]\naction='button'\ntarget=47\npressed=false\n";
        assert!(Recipe::parse(&format!("{header}{down}{up}")).is_ok());
        assert!(Recipe::parse(&format!("{header}{down}")).is_ok());
        assert!(Recipe::parse(&format!("{header}{up}")).is_err());
        assert!(Recipe::parse(&format!("{header}{down}{down}")).is_err());
        assert!(Recipe::parse(&format!("{header}{}", down.replace("47", "54"))).is_err());
    }

    #[test]
    fn inputs_accept_semantic_control_names() {
        let header = "version=1\nmodel='l6max'\n[[step]]\naction='press'\n";
        assert!(Recipe::parse(&format!("{header}control='recorder.confirm'\n")).is_ok());
        assert!(Recipe::parse(&format!("{header}control='no-such-control'\n")).is_err());
        assert!(Recipe::parse(&format!("{header}target=3\ncontrol='recorder.confirm'\n")).is_err());
        assert!(Recipe::parse(header).is_err());
        let held = "version=1\nmodel='l6max'\n[[step]]\naction='button'\ncontrol='recorder.menu'\npressed=true\n[[step]]\naction='button'\ntarget=0\npressed=false\n";
        assert!(Recipe::parse(held).is_ok());
    }

    #[test]
    fn heap_needs_no_hash_on_either_model() {
        for model in ["l6", "l6max"] {
            let recipe =
                format!("version=1\nmodel='{model}'\n[[step]]\naction='heap'\nname='idle'\n");
            assert!(Recipe::parse(&recipe).is_ok());
        }
    }

    #[test]
    fn usb_steps_validate_requests() {
        let base = "version=1\nmodel='l6max'\n";
        let header =
            format!("{base}[[step]]\naction='usb-descriptors'\nname='enumerate'\n[[step]]\n");
        assert!(
            Recipe::parse(&format!(
                "{base}[[step]]\naction='usb-midi'\nname='early'\n"
            ))
            .is_err()
        );
        assert!(
            Recipe::parse(&format!(
                "{base}[[step]]\naction='usb-control'\nname='early'\nsetup=[128,6,0,6,0,0,10,0]\n"
            ))
            .is_err()
        );
        assert!(
            Recipe::parse(&format!(
                "{header}action='usb-control'\nname='large'\nsetup=[128,6,0,6,0,0,1,64]\n"
            ))
            .is_err()
        );
        assert!(
            Recipe::parse(&format!(
                "{header}action='usb-descriptors'\nname='normal'\n"
            ))
            .is_ok()
        );
        assert!(
            Recipe::parse(&format!(
                "{header}action='usb-descriptors'\nname='normal'\nguest_timeout_ms=0\n"
            ))
            .is_err()
        );
        assert!(
            Recipe::parse(&format!(
                "{header}action='usb-control'\nname='q'\nsetup=[128,6,0,6,0,0,10,0]\n"
            ))
            .is_ok()
        );
        assert!(
            Recipe::parse(&format!(
                "{header}action='usb-control'\nname='q'\nsetup=[0,9,1,0,0,0,1,0]\n"
            ))
            .is_err()
        );
        assert!(
            Recipe::parse(&format!(
                "{header}action='usb-midi'\nname='id'\ncable=2\nsend=[240,126,0,6,1,247]\n"
            ))
            .is_ok()
        );
        assert!(
            Recipe::parse(&format!("{header}action='usb-midi'\nname='id'\ncable=16\n")).is_err()
        );
    }
}
