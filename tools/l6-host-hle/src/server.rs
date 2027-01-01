//! `l6-host-hle machine`: the HLE behind the interfaces QEMU gives the host
//! engine. It answers QMP on the management and resource-monitor sockets,
//! speaks the input protocol on the MAIN and panel channels, and publishes
//! display frames into the shared slots, so the engine and everything above
//! it run unchanged.
use crate::Error;
use crate::audio_input::{self, AudioInput};
use crate::device::Output;
use crate::hardware::Hardware;
use crate::usb;
use l6max_host::display::FRAME_BYTES;
use l6max_host::protocol::{self, Message};
use memmap2::MmapMut;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

/// How often the guest clock is reported, in guest milliseconds.
const CLOCK_PERIOD_MS: u64 = 100;
/// A knob's position until the host moves it, and when the firmware first
/// reads the knobs: QEMU reads 512 on each at 122 ms.
const KNOB_REST: u16 = 512;
const KNOB_FIRST_READ_MS: u64 = 122;
/// Display pages a frame reports as changed.
const FRAME_PAGES: i32 = 8;

pub struct Channels {
    pub main_input: UnixStream,
    pub panel_input: UnixStream,
    pub management: Vec<UnixStream>,
    pub display: std::fs::File,
    /// The USB link: the host's requests and the device's replies.
    pub usb: Option<UnixStream>,
    /// The MIDI IN and OUT jacks' byte streams.
    pub din: Option<UnixStream>,
    /// Streams the HLE does not model yet; their input is read and dropped.
    pub drained: Vec<UnixStream>,
}

impl Channels {
    /// Adopt inherited descriptors.
    ///
    /// # Safety
    /// Each descriptor must be open, owned by this process and used nowhere
    /// else.
    pub unsafe fn from_fds(
        main_input: i32,
        panel_input: i32,
        management: &[i32],
        display: i32,
        usb: Option<i32>,
        din: Option<i32>,
        drained: &[i32],
    ) -> Self {
        unsafe {
            Self {
                main_input: UnixStream::from_raw_fd(main_input),
                panel_input: UnixStream::from_raw_fd(panel_input),
                management: management
                    .iter()
                    .map(|&fd| UnixStream::from_raw_fd(fd))
                    .collect(),
                display: std::fs::File::from_raw_fd(display),
                usb: usb.map(|fd| UnixStream::from_raw_fd(fd)),
                din: din.map(|fd| UnixStream::from_raw_fd(fd)),
                drained: drained
                    .iter()
                    .map(|&fd| UnixStream::from_raw_fd(fd))
                    .collect(),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Main,
    Panel,
}

enum Request {
    Input(Source, Message),
    /// A channel closed: the host engine has gone.
    Closed,
    Qmp(Value, Sender<Value>),
    Usb(usb::Request),
    Din(Vec<u8>),
}

/// A button release the protocol reports once its minimum hold has passed.
struct Pending {
    due_ms: u64,
    source: Source,
    message: Message,
}

/// The guest clock. It runs at `speed` guest milliseconds per wall
/// millisecond, but each turn of the server loop advances it by at most
/// [`MAX_ADVANCE_MS`]: time the HLE spends working, in the ARM worker or on
/// files, is not charged to the guest at `speed`. Guest time so never runs
/// ahead of what the machine has done, and a busy or loaded host slows the
/// guest instead of letting timers and timeouts expire unserved.
struct Clock {
    speed: f64,
    /// Guest milliseconds, with the fraction carried between turns.
    guest_ms: f64,
    /// When the clock last advanced, while it runs.
    running_since: Option<Instant>,
}

/// The most guest time one turn of the server loop may cover. A turn
/// normally takes about 2 wall ms.
const MAX_ADVANCE_MS: f64 = 20.0;
/// How long the server keeps answering requests that arrive one after
/// another before it steps the machine again, and the longest gap between
/// two requests of one burst.
const MAX_BURST: Duration = Duration::from_millis(4);
const BURST_GAP: Duration = Duration::from_millis(1);

impl Clock {
    fn new(speed: f64) -> Self {
        Self {
            speed,
            guest_ms: 0.0,
            // The engine starts QEMU stopped and resumes it.
            running_since: None,
        }
    }

    fn running(&self) -> bool {
        self.running_since.is_some()
    }

    fn now_ms(&self) -> u64 {
        self.guest_ms as u64
    }

    /// Advance by the wall time since the last turn, at most
    /// [`MAX_ADVANCE_MS`], and return the guest time.
    fn tick(&mut self) -> u64 {
        if let Some(since) = self.running_since {
            let now = Instant::now();
            let wall_ms = now.duration_since(since).as_secs_f64() * 1000.0;
            self.guest_ms += (wall_ms * self.speed).min(MAX_ADVANCE_MS);
            self.running_since = Some(now);
        }
        self.now_ms()
    }

    fn stop(&mut self) {
        self.tick();
        self.running_since = None;
    }

    fn resume(&mut self) {
        if self.running_since.is_none() {
            self.running_since = Some(Instant::now());
        }
    }
}

pub struct Server {
    device: Box<dyn Hardware>,
    main: UnixStream,
    panel: UnixStream,
    display: MmapMut,
    /// Which frame each slot holds until the host consumes it.
    owned: [Option<u32>; 2],
    waiting_frame: Option<[u8; FRAME_BYTES]>,
    generation: u32,
    clock: Clock,
    next_clock_ms: u64,
    sequence: u32,
    levels: [[u8; 24]; 8],
    pending: VecDeque<Pending>,
    encoders: [i32; 8],
    /// The MAIN knobs' positions (SOUND PAD, EFX RTN, MASTER, MONITOR and
    /// SUB-OUT, ADC channels 3-7), and the last of each the firmware read.
    knobs: [u16; 5],
    knobs_read: [Option<u16>; 5],
    knob_reads: u32,
    usb: Option<UnixStream>,
    usb_device: usb::Device,
    /// The host's USB MIDI messages, assembled per cable.
    usb_midi_out: usb::MidiAssembler,
    audio_input: AudioInput,
    din: Option<UnixStream>,
    requests: Receiver<Request>,
    _drained: Vec<std::thread::JoinHandle<()>>,
    /// The trace log: the panel MCU's UART reports to MAIN, as QEMU logs them.
    trace: Option<std::fs::File>,
    /// Boots a new device as the main processor resets.
    reboot: Option<Reboot>,
    /// While the machine is paused each input channel takes one message,
    /// as QEMU's does; the rest wait here until it resumes.
    paused_inputs: VecDeque<(Source, Message)>,
    taken_while_paused: [bool; 2],
}

/// Boots the device again after a reset at the given host ms.
pub type Reboot = Box<dyn FnMut(crate::device::Carried, u64) -> Result<Box<dyn Hardware>, Error>>;

impl Server {
    pub fn new(device: Box<dyn Hardware>, channels: Channels, speed: f64) -> Result<Self, String> {
        let model = device.model();
        let (sender, requests) = mpsc::channel();
        for (source, stream) in [
            (Source::Main, &channels.main_input),
            (Source::Panel, &channels.panel_input),
        ] {
            let mut reader = stream.try_clone().map_err(|e| e.to_string())?;
            let sender = sender.clone();
            std::thread::spawn(move || {
                loop {
                    match Message::read(&mut reader) {
                        Ok(message) => {
                            if sender.send(Request::Input(source, message)).is_err() {
                                return;
                            }
                        }
                        // The engine closes its inputs before it quits the
                        // machine, which runs on, as QEMU does.
                        Err(_) => return,
                    }
                }
            });
        }
        // The machine quits once the main and panel connections, the first
        // two, have each asked it to, as QEMU's two processes do. A
        // resource monitor's connection follows them.
        let machines = channels.management.len().min(2);
        let open = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(machines));
        for (index, stream) in channels.management.into_iter().enumerate() {
            let sender = sender.clone();
            let open = (index < machines).then(|| open.clone());
            std::thread::spawn(move || serve_qmp(stream, sender, open.as_deref()));
        }
        if let Some(stream) = &channels.usb {
            let mut reader = stream.try_clone().map_err(|e| e.to_string())?;
            let sender = sender.clone();
            std::thread::spawn(move || {
                while let Ok(request) = usb::Request::read(&mut reader) {
                    if sender.send(Request::Usb(request)).is_err() {
                        return;
                    }
                }
            });
        }
        if let Some(stream) = &channels.din {
            let mut reader = stream.try_clone().map_err(|e| e.to_string())?;
            let sender = sender.clone();
            std::thread::spawn(move || {
                let mut buffer = [0u8; 256];
                loop {
                    match std::io::Read::read(&mut reader, &mut buffer) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            if sender.send(Request::Din(buffer[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                    }
                }
            });
        }
        let drained = channels
            .drained
            .into_iter()
            .map(|mut stream| {
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut stream, &mut std::io::sink());
                })
            })
            .collect();
        // SAFETY: the engine maps the same file read-only and copies a slot
        // only after FRAME_READY hands it over, until FRAME_CONSUMED.
        let display = unsafe { MmapMut::map_mut(&channels.display) }.map_err(|e| e.to_string())?;
        if display.len() < 2 * FRAME_BYTES {
            return Err("display memory is smaller than two frames".into());
        }
        Ok(Self {
            device,
            main: channels.main_input,
            panel: channels.panel_input,
            display,
            owned: [None; 2],
            waiting_frame: None,
            generation: 0,
            clock: Clock::new(speed),
            next_clock_ms: 0,
            sequence: 0,
            levels: [[0; 24]; 8],
            pending: VecDeque::new(),
            encoders: [0; 8],
            knobs: [KNOB_REST; 5],
            knobs_read: [None; 5],
            knob_reads: 0,
            usb: channels.usb,
            usb_device: usb::Device::new(model),
            usb_midi_out: usb::MidiAssembler::default(),
            audio_input: AudioInput::new(
                std::env::var_os("L6_AUDIO_INPUT_DIR").map(Into::into),
                l6max_host::controls::audio_input_channels(model) as usize,
            ),
            din: channels.din,
            requests,
            _drained: drained,
            trace: None,
            reboot: None,
            paused_inputs: VecDeque::new(),
            taken_while_paused: [false; 2],
        })
    }

    fn next_sequence(&mut self) -> u32 {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        self.sequence
    }

    fn send(&mut self, source: Source, kind: u32, sequence: u32, target: u32, value: i32) {
        let message = Message {
            kind,
            sequence,
            target,
            value,
            duration_ms: self.device.now_ms() as u32,
        };
        let stream = match source {
            Source::Main => &mut self.main,
            Source::Panel => &mut self.panel,
        };
        if message.write(stream).is_err() {
            // The engine has gone.
            std::process::exit(0);
        }
    }

    /// Serve until the engine quits or disconnects.
    pub fn run(mut self) -> Result<(), Error> {
        loop {
            let now = self.clock.tick();
            self.step(now)?;
            match self.requests.recv_timeout(Duration::from_millis(2)) {
                Ok(request) => self.handle(request)?,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
            // Answer the requests that follow at once, such as the memory
            // reads of one observation, before the next step: a step takes
            // milliseconds, and the guest time it covers would otherwise
            // count against each read.
            let burst = Instant::now() + MAX_BURST;
            while Instant::now() < burst {
                match self.requests.recv_timeout(BURST_GAP) {
                    Ok(request) => self.handle(request)?,
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        }
    }

    fn step(&mut self, now: u64) -> Result<(), Error> {
        self.audio_input
            .set_rate(u64::from(self.device.audio_rate()), now);
        self.audio_input.advance(now);
        self.read_knobs(now);
        for output in self.device.advance(now, &self.audio_input)? {
            match output {
                Output::Lamps(levels) => self.report_lamps(levels),
                Output::Frame(frame) => self.waiting_frame = Some(frame),
                Output::Detent { channel, lower } => self.report_detent(channel, lower),
                Output::Trace(line) => self.write_trace(&line),
                Output::PowerOff => {
                    let sequence = self.next_sequence();
                    self.send(Source::Main, protocol::POWER_OFF, sequence, 0, 0);
                }
                Output::UsbReply((sequence, result)) => {
                    self.write_usb(&usb::reply(sequence, result))
                }
            }
        }
        self.publish_frame();
        self.flush_din();
        if self.audio_input.take_report() {
            self.report_audio_input();
        }
        while self
            .pending
            .front()
            .is_some_and(|pending| pending.due_ms <= now)
        {
            let pending = self.pending.pop_front().unwrap();
            let Message {
                kind,
                sequence,
                target,
                value,
                ..
            } = pending.message;
            self.report_key(target, false);
            if let Some(name) = self.device.control_name(target) {
                self.device.release(name)?;
            }
            self.send(pending.source, kind, sequence, target, value);
        }
        // QEMU stops the machine, the panel too, as the device powers off.
        while self.next_clock_ms <= now && !self.device.powered_off() {
            self.next_clock_ms += CLOCK_PERIOD_MS;
            for source in [Source::Main, Source::Panel] {
                let sequence = self.next_sequence();
                self.send(source, protocol::CLOCK, sequence, 0, 0);
            }
        }
        Ok(())
    }

    /// Report changed lamps as the panel does: each changed group of three
    /// matrix outputs with its PWM levels.
    fn report_lamps(&mut self, levels: [[u8; 24]; 8]) {
        for row in 0..8 {
            for group in 0..8 {
                let first = group * 3;
                let new = &levels[row][first..first + 3];
                if new == &self.levels[row][first..first + 3] {
                    continue;
                }
                let packed = u32::from_le_bytes([new[0], new[1], new[2], 0]);
                let sequence = self.next_sequence();
                self.send(
                    Source::Panel,
                    protocol::INDICATOR_LEVELS,
                    sequence,
                    (row * 8 + group) as u32,
                    packed as i32,
                );
            }
        }
        self.levels = levels;
    }

    fn report_audio_input(&mut self) {
        let playing = u32::from(self.audio_input.playing);
        let position = self.audio_input.position_ms() as i32;
        self.send(
            Source::Main,
            protocol::AUDIO_INPUT_POSITION,
            1,
            playing,
            position,
        );
    }

    fn flush_din(&mut self) {
        let bytes = self.device.take_din_midi();
        if bytes.is_empty() {
            return;
        }
        if let Some(stream) = &mut self.din {
            if stream.write_all(&bytes).is_err() {
                self.din = None;
            }
        }
    }

    fn usb(&mut self, request: usb::Request) -> Result<(), Error> {
        let running = self.device.usb_running();
        self.usb_device.set_storage(self.device.usb_card_reader());
        self.usb_device.set_stereo_mix(self.device.usb_stereo_mix());
        if request.kind == usb::CONNECT {
            self.device.usb_reset();
        }
        if request.kind == usb::CONNECT && request.endpoint != 0 && running {
            self.device.usb_host_connected()?;
        }
        let result = match self.usb_device.transfer(&request, running) {
            usb::Transfer::Reply(result) => result,
            usb::Transfer::MidiOut(packets) => {
                for (cable, bytes) in self.usb_midi_out.push(&packets) {
                    self.device.midi_from_usb(u32::from(cable), &bytes)?;
                }
                self.flush_din();
                Ok(Vec::new())
            }
            usb::Transfer::MidiIn(most) => {
                let packets = self.device.take_usb_midi(most / 4);
                if packets.is_empty() {
                    Err(libc::EAGAIN)
                } else {
                    Ok(packets.concat())
                }
            }
            usb::Transfer::SetInterface {
                interface,
                alternate,
            } => {
                self.device.usb_set_interface(interface, alternate);
                Ok(Vec::new())
            }
            usb::Transfer::Configured => {
                self.device.usb_reset();
                Ok(Vec::new())
            }
            usb::Transfer::ClockRange(length) => {
                let range = self.device.usb_clock_range()?;
                self.usb_device.stage(range, length);
                Ok(Vec::new())
            }
            usb::Transfer::ClockCurrent(length) => {
                let hz = self.device.usb_clock_current()?;
                self.usb_device.stage(hz.to_le_bytes().to_vec(), length);
                Ok(Vec::new())
            }
            usb::Transfer::ClockSelect(hz) => {
                if self.device.usb_clock_select(hz)? {
                    Ok(Vec::new())
                } else {
                    Err(libc::EPIPE)
                }
            }
            // The reply follows once the burst's last microframe has gone.
            usb::Transfer::Burst => {
                match self
                    .device
                    .usb_burst(request.sequence, request.endpoint, &request.data)
                {
                    Ok(()) => return Ok(()),
                    Err(errno) => Err(errno),
                }
            }
        };
        self.write_usb(&usb::reply(request.sequence, result));
        Ok(())
    }

    fn write_usb(&mut self, reply: &[u8]) {
        if let Some(stream) = &mut self.usb {
            if stream.write_all(reply).is_err() {
                self.usb = None;
            }
        }
    }

    fn publish_frame(&mut self) {
        let Some(slot) = self.owned.iter().position(Option::is_none) else {
            return;
        };
        let Some(frame) = self.waiting_frame.take() else {
            return;
        };
        let start = slot * FRAME_BYTES;
        self.display[start..start + FRAME_BYTES].copy_from_slice(&frame);
        std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
        self.generation = self.generation.wrapping_add(1).max(1);
        self.owned[slot] = Some(self.generation);
        let generation = self.generation;
        self.send(
            Source::Main,
            protocol::FRAME_READY,
            generation,
            slot as u32,
            FRAME_PAGES,
        );
    }

    fn handle(&mut self, request: Request) -> Result<(), Error> {
        match request {
            Request::Closed => std::process::exit(0),
            Request::Qmp(command, reply) => {
                let answer = self.qmp(&command)?;
                let _ = reply.send(answer);
            }
            Request::Input(source, message) => {
                if !self.clock.running() {
                    let taken = &mut self.taken_while_paused[source as usize];
                    if *taken {
                        self.paused_inputs.push_back((source, message));
                        return Ok(());
                    }
                    *taken = true;
                }
                self.input(source, message)?
            }
            Request::Usb(request) => self.usb(request)?,
            Request::Din(bytes) => {
                self.device.midi_from_din(&bytes)?;
                self.flush_din();
            }
        }
        Ok(())
    }

    /// Write the trace log to `file`.
    /// Boot the device with `reboot` as the main processor resets.
    pub fn reboot_with(&mut self, reboot: Reboot) {
        self.reboot = Some(reboot);
    }

    pub fn trace_to(&mut self, file: std::fs::File) {
        self.trace = Some(file);
    }

    /// The panel MCU reports control `target`'s press or release to MAIN.
    /// The firmware samples each knob from early in startup; QEMU reports
    /// each new reading.
    fn read_knobs(&mut self, now: u64) {
        if now < KNOB_FIRST_READ_MS {
            return;
        }
        for knob in 0..self.knobs.len() {
            let value = self.knobs[knob];
            if self.knobs_read[knob] == Some(value) {
                continue;
            }
            self.knobs_read[knob] = Some(value);
            self.knob_reads = self.knob_reads.wrapping_add(1).max(1);
            let channel = l6max_host::controls::analog_channels(self.device.model())[knob];
            let reads = self.knob_reads;
            self.send(
                Source::Main,
                protocol::ADC_SAMPLE,
                reads,
                channel,
                i32::from(value),
            );
        }
    }

    fn write_trace(&mut self, text: &str) {
        if let Some(file) = &mut self.trace
            && file.write_all(text.as_bytes()).is_err()
        {
            self.trace = None;
        }
    }

    /// Log the panel's report of one encoder detent, as the panel UART
    /// carries it.
    fn report_detent(&mut self, channel: usize, lower: bool) {
        let lines = self.device.detent_report(channel, lower);
        self.write_trace(&lines.concat());
    }

    fn report_key(&mut self, target: u32, pressed: bool) {
        let lines = self.device.key_report(target, pressed);
        self.write_trace(&lines.concat());
    }

    fn input(&mut self, source: Source, message: Message) -> Result<(), Error> {
        let Message {
            kind,
            sequence,
            target,
            value,
            duration_ms,
        } = message;
        let now = self.device.now_ms();
        let control = self.device.control_name(target);
        match kind {
            protocol::DOWN | protocol::TAP
                if !self
                    .device
                    .button_valid(matches!(source, Source::Panel), target) =>
            {
                self.send(source, protocol::ERROR, sequence, target, -libc::EINVAL);
            }
            protocol::DOWN | protocol::TAP => {
                self.send(source, protocol::APPLIED, sequence, target, 1);
                self.report_key(target, true);
                // A valid input no control is named for does nothing more.
                if let Some(name) = control {
                    self.device.press(name)?;
                }
                if kind == protocol::TAP {
                    self.pending.push_back(Pending {
                        due_ms: now + u64::from(duration_ms),
                        source,
                        message: Message {
                            kind: protocol::RELEASED,
                            sequence,
                            target,
                            value: 0,
                            duration_ms: 0,
                        },
                    });
                }
            }
            protocol::UP => {
                self.send(source, protocol::APPLIED, sequence, target, 0);
                self.report_key(target, false);
                if let Some(name) = control {
                    self.device.release(name)?;
                }
            }
            protocol::ENCODER_STEP => {
                let channel = target as usize;
                // One encoder per channel.
                let encoders =
                    l6max_host::controls::audio_input_channels(self.device.model()) as usize;
                if channel >= encoders.min(self.encoders.len()) {
                    self.send(source, protocol::ERROR, sequence, target, -libc::EINVAL);
                    return Ok(());
                }
                self.encoders[channel] = self.encoders[channel].saturating_add(value);
                self.send(
                    source,
                    protocol::APPLIED,
                    sequence,
                    target,
                    self.encoders[channel],
                );
                self.device.turn(channel, value)?;
            }
            protocol::ADC_SET => {
                if source != Source::Main
                    || !(3..=7).contains(&target)
                    || !(0..=1023).contains(&value)
                {
                    self.send(source, protocol::ERROR, sequence, target, -libc::EINVAL);
                    return Ok(());
                }
                // The knobs are kept in UI order, which the model maps to
                // ADC channels.
                let Some(knob) = l6max_host::controls::analog_channels(self.device.model())
                    .iter()
                    .position(|channel| *channel == target)
                else {
                    self.send(source, protocol::ERROR, sequence, target, -libc::EINVAL);
                    return Ok(());
                };
                self.knobs[knob] = value as u16;
                self.device.set_knob(knob, value as u16);
                self.send(source, protocol::APPLIED, sequence, target, value);
            }
            protocol::AUDIO_INPUT_LOAD => {
                if source == Source::Main
                    && (value == 0 || value == 1)
                    && self.audio_input.load(target as usize, value == 1)
                {
                    self.send(source, protocol::APPLIED, sequence, 0, value);
                } else {
                    self.send(source, protocol::ERROR, sequence, 0, -libc::EINVAL);
                }
            }
            protocol::AUDIO_INPUT_TRANSPORT => {
                if source != Source::Main
                    || target > audio_input::SEEK
                    || value < 0
                    || (target != audio_input::SEEK && value != 0)
                {
                    self.send(source, protocol::ERROR, sequence, 0, -libc::EINVAL);
                    return Ok(());
                }
                self.audio_input.transport(target, value as u64, now);
                self.send(source, protocol::APPLIED, sequence, 0, value);
                self.report_audio_input();
            }
            protocol::FRAME_CONSUMED => {
                if self.owned[target as usize] == Some(sequence) {
                    self.owned[target as usize] = None;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn qmp(&mut self, command: &Value) -> Result<Value, Error> {
        let name = command["execute"].as_str().unwrap_or_default();
        let arguments = &command["arguments"];
        let ok = |value: Value| json!({ "return": value });
        Ok(match name {
            "qmp_capabilities" => ok(json!({})),
            "query-status" => {
                let running = self.clock.running();
                // The machine stops as the device powers itself off.
                let status = match running {
                    _ if self.device.powered_off() => "shutdown",
                    true => "running",
                    false => "paused",
                };
                ok(json!({
                    "running": running && !self.device.powered_off(),
                    "singlestep": false,
                    "status": status,
                }))
            }
            "stop" => {
                self.clock.stop();
                ok(json!({}))
            }
            "cont" => {
                self.clock.resume();
                self.taken_while_paused = [false; 2];
                while let Some((source, message)) = self.paused_inputs.pop_front() {
                    self.input(source, message)?;
                }
                ok(json!({}))
            }
            // The QMP thread exits once it has answered, as QEMU does.
            "quit" => ok(json!({})),
            "eject" if arguments["device"] == "l6-sd" => {
                self.device.eject_card()?;
                ok(json!({}))
            }
            "blockdev-change-medium" if arguments["device"] == "l6-sd" => {
                let path = arguments["filename"].as_str().unwrap_or_default();
                self.device.insert_card(std::path::Path::new(path))?;
                ok(json!({}))
            }
            "system_reset" => {
                let reboot = self.reboot.as_mut().ok_or_else(|| Error::Unsupported {
                    service: "QMP system_reset".into(),
                    payload: "the host".into(),
                })?;
                let origin = self.device.now_ms();
                let carried = self.device.reset()?;
                self.device = reboot(carried, origin)?;
                self.knobs_read = [None; 5];
                let mut answer = ok(json!({}));
                answer[EVENTS] = json!([{
                    "event": "RESET",
                    "data": { "guest": false, "reason": "host-qmp-system-reset" },
                    "timestamp": qmp_timestamp(),
                }]);
                answer
            }
            "human-monitor-command" => {
                let line = arguments["command-line"].as_str().unwrap_or_default();
                match self.monitor(line) {
                    Ok(text) => ok(Value::String(text)),
                    Err(error) => qmp_error(&error),
                }
            }
            other => qmp_error(&format!("the HLE does not support QMP {other}")),
        })
    }

    /// The monitor commands the host uses: `xp /Nbx ADDRESS` memory reads.
    fn monitor(&mut self, line: &str) -> Result<String, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["xp", format, address] => {
                let count = format
                    .strip_prefix('/')
                    .and_then(|rest| rest.strip_suffix("bx"))
                    .and_then(|count| count.parse::<usize>().ok())
                    .ok_or_else(|| format!("unsupported xp format {format}"))?;
                let address = u32::from_str_radix(address.trim_start_matches("0x"), 16)
                    .map_err(|error| error.to_string())?;
                let bytes = self
                    .device
                    .machine()
                    .read_memory(address, count)
                    .map_err(|error| error.to_string())?;
                let mut text = String::new();
                for (index, chunk) in bytes.chunks(8).enumerate() {
                    text.push_str(&format!("{:016x}:", u64::from(address) + index as u64 * 8));
                    for byte in chunk {
                        text.push_str(&format!(" 0x{byte:02x}"));
                    }
                    text.push_str("\r\n");
                }
                Ok(text)
            }
            ["info", ..] => Ok(String::new()),
            _ => Err(format!("the HLE does not support monitor command {line:?}")),
        }
    }
}

/// The events a QMP answer carries, which the QMP thread sends after it.
const EVENTS: &str = "l6-hle-events";

fn qmp_timestamp() -> Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    json!({ "seconds": now.as_secs(), "microseconds": now.subsec_micros() })
}

fn qmp_error(description: &str) -> Value {
    json!({ "error": { "class": "GenericError", "desc": description } })
}

/// One QMP connection: the greeting, then one reply per command.
fn serve_qmp(
    stream: UnixStream,
    requests: Sender<Request>,
    open: Option<&std::sync::atomic::AtomicUsize>,
) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let greeting = json!({
        "QMP": {
            "version": {
                "qemu": { "micro": 0, "minor": 0, "major": 10 },
                "package": "l6-host-hle"
            },
            "capabilities": []
        }
    });
    if writeln!(writer, "{greeting}\r").is_err() {
        return;
    }
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            // A machine's connection that closes without asking it to quit
            // means the engine has gone.
            Ok(0) | Err(_) => {
                if open.is_some() {
                    let _ = requests.send(Request::Closed);
                }
                return;
            }
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let Ok(command) = serde_json::from_str::<Value>(&line) else {
            return;
        };
        let (reply, answer) = mpsc::channel();
        if requests.send(Request::Qmp(command.clone(), reply)).is_err() {
            return;
        }
        let Ok(mut answer) = answer.recv() else {
            return;
        };
        if let Some(id) = command.get("id") {
            answer["id"] = id.clone();
        }
        let events = answer
            .as_object_mut()
            .and_then(|answer| answer.remove(EVENTS));
        if writeln!(writer, "{answer}\r").is_err() {
            return;
        }
        for event in events.iter().filter_map(Value::as_array).flatten() {
            if writeln!(writer, "{event}\r").is_err() {
                return;
            }
        }
        if command["execute"] == "quit" {
            let _ = writer.flush();
            match open {
                Some(open) if open.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) == 1 => {
                    std::process::exit(0)
                }
                Some(_) => return,
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_does_not_charge_a_busy_turn_at_speed() {
        let mut clock = Clock::new(8.0);
        assert_eq!(clock.tick(), 0, "the clock starts stopped");
        clock.resume();
        // A turn that keeps the server busy for 50 wall ms covers at most
        // MAX_ADVANCE_MS of guest time, not 400.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(clock.tick(), MAX_ADVANCE_MS as u64);
        clock.stop();
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(clock.tick(), MAX_ADVANCE_MS as u64, "a stopped clock holds");
    }
}
