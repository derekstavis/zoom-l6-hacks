//! The device over time: the machine, the panel's lamps and buttons, the
//! recorder and the card, advanced by a guest clock. Every behavior here is
//! modeled from what the device shows, not from firmware code.
use crate::audio_input::AudioInput;
use crate::panel::{self, Lamps, RING_DARK, RING_FULL};
use crate::screens::Transport;
use crate::{Error, Event, Machine};
use firmware_api::l6max::{self, RecorderKey};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// What a caller of [`Device::advance`] must pass on to the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// The panel's lamps changed: each matrix output's PWM level.
    Lamps([[u8; 24]; 8]),
    /// The display published a frame.
    Frame([u8; 1024]),
    /// The device powered itself off.
    PowerOff,
    /// A line for the machine's trace log.
    Trace(String),
    /// The panel reported one detent of encoder `channel`, turning toward
    /// lower values if `lower`.
    Detent { channel: usize, lower: bool },
    /// A timed USB burst ended: its reply.
    UsbReply(crate::usb_audio::Reply),
}

/// Steps of startup the panel shows, after the machine has booted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Timed {
    /// Startup without a card says so.
    NoCard,
    /// Startup reads the sound pads for the factory chord.
    FactoryCheck,
    /// First-boot setup ended with a card that has no system file.
    NewCard,
    /// The factory session may have timed out.
    FactorySession,
    /// Factory mode starts the USB controller.
    FactoryUsb,
    /// The TAP lamp's flash is due, on Delay and Echo.
    TapFlash,
    /// The SIGNAL lamps' tick.
    SignalTick,
    /// MAIN first reads the power switch's input.
    PowerInput,
    /// The Power key has been held long enough to power off.
    PowerHeld,
    /// The startup chaser lights the next segments.
    Chase(usize),
    /// Every ring is lit.
    AllLit,
    /// The rings go dark before the mixer is restored.
    Dark,
    /// The mixer, the started lamp and the home screen.
    Ready,
    /// The selected mode's lamp lights.
    ModeLamp,
    /// DisplayCycle2 runs its callbacks.
    DisplayCycle,
    /// The recorder's counter reaches the next second.
    Tick,
    /// A running bounce redraws its progress, or finishes.
    BounceStep,
    /// The UI task's periodic settings autosave.
    Autosave,
    /// Shutdown says goodbye.
    Goodbye,
    /// Shutdown powers off once its goodbye has gone.
    PowerOff,
    /// An encoder completes its next detent.
    Detent(usize),
    /// MAIN asks the panel for its RTC.
    RtcRequest,
    /// An installed update's start shows the busy overlay.
    InstalledBusy,
    /// MAIN asks the panel for the time again, as it does while running.
    RtcPoll,
    /// The panel starts its RTC response.
    RtcResponse,
}

/// How long an encoder takes per detent: QEMU's panel model steps the
/// quadrature cycle every 10 ms, and the firmware reports each detent
/// separately, so payload hooks see one parameter change at a time.
const DETENT_MS: u64 = 40;

/// The most effect blocks one step catches up: one second of audio.
pub(crate) const MAX_CATCH_UP_BLOCKS: u64 = 750;
/// SOUND PAD and MASTER among the MAIN knobs.
const SOUND_PAD_KNOB: usize = 0;
const MASTER_KNOB: usize = 2;
/// The ADC reading every MAIN knob reports until it moves: mid travel.
const KNOB_START: u16 = 512;

/// The MASTER meters' first LEDs, left and right, and their segments.
const METER_LEDS: [usize; 2] = [60, 66];
const METER_SEGMENTS: usize = 6;

/// The sound pads' controls, pads 1 to 4.
const PAD_CONTROLS: [&str; 4] = ["sound-pad-1", "sound-pad-2", "sound-pad-3", "sound-pad-4"];

/// The recorder's tracks: name and channel count.
const TRACKS: [(&str, u16); 9] = [
    ("TRACK01", 1),
    ("TRACK02", 1),
    ("TRACK03", 1),
    ("TRACK04", 1),
    ("TRACK05_ST", 2),
    ("TRACK06_ST", 2),
    ("TRACK07_ST", 2),
    ("TRACK08_ST", 2),
    ("MASTER", 2),
];
/// Where the track scanner holds a track's sample rate in r0, which hooks
/// placed there may clear to reject the track.
const SCAN_SITE: &str = "rec_scan_audio_track_files";
const SCAN_RATE_OFFSET: u32 = 0xf8;
/// Where the pad WAV opener loads the rate a PCM or float pad file must
/// have, which hooks placed there may change.
const PAD_OPEN_SITE: &str = "pad_open_wave";
const PAD_OPEN_PCM_RATE: u32 = 0xe0;
const PAD_OPEN_FLOAT_RATE: u32 = 0x128;
/// The project file in each project folder.
const PROJECT_FILE: &str = "L6MAXPRJDATA.prj";
/// Where the project file keeps the mixer's channel levels, in the mixer's
/// own slot order.
const PROJECT_LEVELS: usize = 0x150;
/// The rate the stock firmware records and runs its audio clock at.
const STOCK_RATE: u32 = 48_000;

/// The clock the recorder names projects by: 2026-02-02 01:01:00 at power-on.
const POWER_ON: (u32, u32, u32, u32, u32, u32) = (26, 2, 2, 1, 1, 0);

struct Take {
    project: String,
    started_ms: u64,
    /// The take's number in its project, which its track files carry.
    number: u32,
    /// Each track's interleaved samples so far, in `TRACKS` order.
    tracks: Vec<Vec<f32>>,
}

/// The selected project's tracks playing into the channels.
struct Playback {
    /// Each channel's track as source-level stereo frames.
    tracks: Vec<Vec<(f32, f32)>>,
    /// The audio frame the project's start plays at.
    start_frame: u64,
}

/// A bounce of the selected project in progress.
struct Bounce {
    real_time: bool,
    started_ms: u64,
    /// The project's length in frames.
    frames: usize,
}

/// Whether the device runs, or has powered itself off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Power {
    On,
    /// Off; whether the host has been told.
    Off {
        reported: bool,
    },
}

/// What outlives a reset of the main processor: its NOR, the card in the
/// slot, the knobs' positions and the host's logs.
pub struct Carried {
    pub persistent: Option<crate::settings::Persistent>,
    pub card: Option<PathBuf>,
    pub(crate) state_dir: Option<PathBuf>,
    pub(crate) capture: Option<std::io::BufWriter<std::fs::File>>,
    pub(crate) sample_trace: Option<SampleTrace>,
    pub(crate) knobs: [u16; 5],
}

pub struct Device {
    machine: Machine,
    now_ms: u64,
    lamps: Lamps,
    reported: Option<[[u8; 24]; 8]>,
    /// Whether the mixer shows on the panel yet.
    mixer: bool,
    /// Guest frames the audio path has processed.
    dsp_frames: u64,
    mode_lamp: bool,
    timeline: BTreeMap<u64, Vec<Timed>>,
    card: Option<PathBuf>,
    /// The state directory the NOR and RTC persist in.
    state_dir: Option<PathBuf>,
    /// Where the main mix goes, as the raw SAI capture QEMU writes.
    capture: Option<std::io::BufWriter<std::fs::File>>,
    playback: Option<Playback>,
    bounce: Option<Bounce>,
    /// A bounce finished: takes record over the bounced project.
    bounce_mode: bool,
    power: Power,
    /// Each encoder's detents still to arrive.
    detents: [i32; panel::CHANNELS],
    /// The MAIN knobs' ADC readings.
    knobs: [u16; 5],
    /// Panel reports since the last `advance`.
    reports: Vec<Output>,
    /// This start finishes an installed update.
    installed: bool,
    /// The Power key is down.
    power_held: bool,
    /// The controls held down.
    held: std::collections::BTreeSet<String>,
    /// Startup found the factory chord.
    factory: bool,
    /// Factory mode has started the USB controller.
    factory_usb: bool,
    /// The TAP lamp's current flash ends at this ms.
    tap_flash_until: u64,
    signal: crate::signal::Signal,
    /// When channels 1–4's SIGNAL lamps start to show their input.
    signal_mono_from: u64,
    /// The rate the recorder writes its files at.
    file_rate: u32,
    /// The recorder has looked for a project on the card.
    project_opened: bool,
    take: Option<Take>,
    /// The last project recorded, which playback plays.
    project: Option<String>,
    frames: u64,
    pads: crate::sound_pad::Pads,
    /// REC is held; whether a pad has been pressed with it.
    rec_held: Option<bool>,
    sampling: Option<Sampling>,
    meter: crate::meter::Meter,
    /// QEMU's SAI1 sample counts, when the case asks for them.
    sample_trace: Option<SampleTrace>,
}

/// A sound pad being sampled from the main mix.
struct Sampling {
    pad: u8,
    started_ms: u64,
    /// Interleaved stereo samples so far.
    samples: Vec<f32>,
}

/// The SAI1 sample counts QEMU logs each window when
/// `L6_AUDIO_SAMPLE_TRACE` is set.
#[derive(Default)]
pub struct SampleTrace {
    frames: u64,
    nonzero: u64,
    first: Option<u32>,
    last: u32,
}

/// Frames in each logged window, and the TDM words each frame carries.
const SAMPLE_TRACE_WINDOW_FRAMES: u64 = 64_000;
const SAI1_WORDS_PER_FRAME: u64 = 8;

/// What startup makes of updates: it finishes an installed one, or checks
/// the card's package; and it programs the panel when its flash lacks the
/// version MAIN NOR carries. Whether this start finishes an installed
/// update, whether it programs the panel, and the trace lines of doing so.
fn startup_update(
    machine: &mut Machine,
    card: Option<&Path>,
) -> Result<(bool, bool, Vec<Output>), Error> {
    let persistent = &mut machine.state_mut().persistent;
    let installed = persistent.update_pending();
    if installed {
        persistent.set_update_marker(false);
    }
    let panel_image =
        persistent.nor[l6nor::nor::PANEL_IMAGE..l6nor::nor::PANEL_REGION_END].to_vec();
    let mut reports = Vec::new();
    let programmed = if let Some((flash, trace)) =
        crate::update::program_panel(persistent.panel_flash.as_deref(), &panel_image)
    {
        persistent.panel_flash = Some(flash);
        persistent.panel_changed = true;
        reports.extend(trace.into_iter().map(Output::Trace));
        true
    } else {
        false
    };
    let running = persistent
        .main_version()
        .unwrap_or(l6fw::Model::L6max.stock_version());
    let mode = if installed {
        crate::update::MODE_INSTALLED
    } else {
        let package = match card {
            Some(card) => sd_image::open(card)
                .map_err(image_error)?
                .read(crate::update::PACKAGE_FILE)
                .ok(),
            None => None,
        };
        match package.as_deref().map(crate::update::package) {
            Some(crate::update::Package::Rejected) => crate::update::MODE_REJECTED,
            Some(crate::update::Package::Valid(version)) if version != running => {
                machine.offer_update(running, version);
                crate::update::MODE_OFFERED
            }
            _ => 0,
        }
    };
    machine.guest().set_u32(l6max::system_mode, mode)?;
    Ok((installed, programmed, reports))
}

impl Device {
    /// The rate the audio clock runs at: the firmware's choice at startup.
    pub fn audio_rate(&self) -> u32 {
        match self.machine.state().audio_clock_hz {
            0 => STOCK_RATE,
            hz => hz,
        }
    }

    /// Boot `machine`, which has its patches and card loaded, and start the
    /// panel's startup sequence. `card` is the card image the recorder
    /// writes to.
    pub fn start(machine: Machine, card: Option<PathBuf>) -> Result<Self, Error> {
        Self::start_at(machine, card, 0)
    }

    /// Boot `machine` as `start` does, with the host's clock at `origin`
    /// ms: the startup sequence runs from there.
    fn start_at(mut machine: Machine, card: Option<PathBuf>, origin: u64) -> Result<Self, Error> {
        machine.set_now(origin);
        machine.boot()?;
        let (installed, programmed, reports) = startup_update(&mut machine, card.as_deref())?;
        let (rtc_request, rtc_response) = match (programmed, installed) {
            (false, _) => (
                l6max::STARTUP_RTC_REQUEST_MS,
                l6max::STARTUP_RTC_RESPONSE_MS,
            ),
            (true, false) => (
                l6max::PANEL_PROGRAMMING_RTC_REQUEST_MS,
                l6max::PANEL_PROGRAMMING_RTC_REQUEST_MS + l6max::PANEL_PROGRAMMING_RTC_DELAY_MS,
            ),
            (true, true) => (
                l6max::INSTALLED_PROGRAMMING_RTC_REQUEST_MS,
                l6max::INSTALLED_PROGRAMMING_RTC_REQUEST_MS + l6max::PANEL_PROGRAMMING_RTC_DELAY_MS,
            ),
        };
        // The panel's startup sequence waits for it as its answer does.
        let late = rtc_response - l6max::STARTUP_RTC_RESPONSE_MS;
        let file_rate = machine.call_site("rec_file_rate", &[])?;
        machine.state_mut().file_rate = file_rate;
        machine.state_mut().card_image = card.clone();
        let frames = machine.frame_generation();
        let mut startup: BTreeMap<u64, Vec<Timed>> = BTreeMap::new();
        let timeline = &mut startup;
        let segments = panel::CHANNELS * 9;
        for step in 0..segments.div_ceil(l6max::STARTUP_CHASE_SEGMENTS_PER_STEP) {
            let at = l6max::STARTUP_CHASE_START_MS + step as u64 * l6max::STARTUP_CHASE_STEP_MS;
            if at < l6max::STARTUP_ALL_LIT_MS {
                timeline
                    .entry(late + at)
                    .or_default()
                    .push(Timed::Chase(step));
            }
        }
        timeline.entry(0).or_default().push(Timed::PowerInput);
        timeline
            .entry(l6max::FACTORY_CHORD_CHECK_MS)
            .or_default()
            .push(Timed::FactoryCheck);
        if card.is_none() {
            timeline
                .entry(l6max::STARTUP_NO_CARD_NOTIFICATION_MS)
                .or_default()
                .push(Timed::NoCard);
        }
        timeline
            .entry(rtc_request)
            .or_default()
            .push(Timed::RtcRequest);
        timeline
            .entry(rtc_response)
            .or_default()
            .push(Timed::RtcResponse);
        timeline
            .entry(late + l6max::STARTUP_ALL_LIT_MS)
            .or_default()
            .push(Timed::AllLit);
        timeline
            .entry(late + l6max::STARTUP_DARK_MS)
            .or_default()
            .push(Timed::Dark);
        if installed {
            timeline
                .entry(l6max::INSTALLED_BUSY_MS)
                .or_default()
                .push(Timed::InstalledBusy);
        } else {
            timeline
                .entry(rtc_response + l6max::RTC_POLL_START_MS)
                .or_default()
                .push(Timed::RtcPoll);
        }
        timeline
            .entry(late + l6max::STARTUP_READY_MS)
            .or_default()
            .push(Timed::Ready);
        timeline
            .entry(late + l6max::STARTUP_READY_MS + l6max::TAP_FIRST_FLASH_AFTER_READY_MS)
            .or_default()
            .push(Timed::TapFlash);
        timeline
            .entry(late + l6max::STARTUP_READY_MS + l6max::SIGNAL_FIRST_TICK_AFTER_READY_MS)
            .or_default()
            .push(Timed::SignalTick);
        timeline
            .entry(late + l6max::STARTUP_READY_MS + l6max::GUI_DISPLAY_CYCLE_MS)
            .or_default()
            .push(Timed::DisplayCycle);
        timeline
            .entry(late + l6max::STARTUP_MODE_LAMP_MS)
            .or_default()
            .push(Timed::ModeLamp);
        let timeline = startup
            .into_iter()
            .map(|(at, steps)| (origin + at, steps))
            .collect();
        let audio_rate = machine.state().audio_clock_hz;
        let audio_rate = if audio_rate == 0 {
            STOCK_RATE
        } else {
            audio_rate
        };
        Self {
            machine,
            now_ms: origin,
            lamps: Lamps::default(),
            reported: None,
            mixer: false,
            mode_lamp: false,
            dsp_frames: origin * u64::from(audio_rate) / 1000,
            timeline,
            card,
            state_dir: None,
            capture: None,
            playback: None,
            bounce: None,
            bounce_mode: false,
            power: Power::On,
            detents: [0; panel::CHANNELS],
            knobs: [KNOB_START; 5],
            reports,
            installed,
            power_held: false,
            held: Default::default(),
            factory: false,
            factory_usb: false,
            tap_flash_until: 0,
            signal: crate::signal::Signal::default(),
            signal_mono_from: u64::MAX,
            file_rate,
            project_opened: false,
            take: None,
            project: None,
            // The home screen drawn at boot shows once startup is ready.
            frames: frames.saturating_sub(1),
            pads: crate::sound_pad::Pads::with_knobs(KNOB_START, KNOB_START),
            rec_held: None,
            sampling: None,
            meter: crate::meter::Meter::default(),
            sample_trace: None,
        }
        .with_pad_settings()
    }

    /// The main processor resets: what outlives it, for `resume`.
    pub fn reset(&mut self) -> Result<Carried, Error> {
        if let Some(capture) = &mut self.capture {
            let _ = capture.flush();
        }
        Ok(Carried {
            persistent: Some(self.machine.take_persistent()?),
            card: self.card.clone(),
            state_dir: self.state_dir.take(),
            capture: self.capture.take(),
            sample_trace: self.sample_trace.take(),
            knobs: self.knobs,
        })
    }

    /// Boot `machine`, built with `carried`'s NOR and card, after a reset at
    /// `origin` ms.
    pub fn resume(machine: Machine, carried: Carried, origin: u64) -> Result<Self, Error> {
        let mut device = Self::start_at(machine, carried.card, origin)?;
        device.state_dir = carried.state_dir;
        device.capture = carried.capture;
        device.sample_trace = carried.sample_trace;
        for (knob, value) in carried.knobs.into_iter().enumerate() {
            device.set_knob(knob, value);
        }
        Ok(device)
    }

    /// Startup loads the card's sound pad settings.
    fn with_pad_settings(mut self) -> Result<Self, Error> {
        let path = sd_image::pad_settings::settings_path(l6fw::Model::L6max);
        let data = match &self.card {
            Some(card) => sd_image::open(card).map_err(image_error)?.read(path).ok(),
            None => None,
        };
        let mut guest = self.machine.guest();
        match data {
            Some(data) => {
                self.pads = crate::sound_pad::Pads::load(&data)?;
                self.pads
                    .set_knobs(self.knobs[SOUND_PAD_KNOB], self.knobs[MASTER_KNOB]);
                guest.write(
                    l6max::sound_pad_paths,
                    sd_image::pad_settings::fields(&data),
                )?;
            }
            // Without a settings file the pads loop at level 49.
            None => {
                guest.write(l6max::sound_pad_modes, &[1; 4])?;
                guest.write(l6max::sound_pad_levels, &[49; 4])?;
            }
        }
        // The firmware keeps "NO ASSIGN" for a pad without a file.
        for pad in 0..4 {
            if crate::sound_assign::assigned(&guest, pad)?.is_none() {
                crate::sound_assign::assign(&mut guest, pad, None)?;
            }
        }
        Ok(self)
    }

    /// Log SAI1's sample counts as QEMU does with `L6_AUDIO_SAMPLE_TRACE`.
    pub fn trace_samples(&mut self) {
        self.sample_trace = Some(SampleTrace::default());
    }

    pub fn machine(&mut self) -> &mut Machine {
        &mut self.machine
    }

    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// Run everything due up to `ms` and return what changed. `input` is
    /// the audio playing into the input channels, already at `ms`.
    pub fn advance(&mut self, ms: u64, input: &AudioInput) -> Result<Vec<Output>, Error> {
        if let Power::Off { reported } = &mut self.power {
            self.now_ms = self.now_ms.max(ms);
            let first = !*reported;
            *reported = true;
            return Ok(if first {
                vec![Output::PowerOff]
            } else {
                Vec::new()
            });
        }
        loop {
            let timeline = self
                .timeline
                .first_key_value()
                .map(|(&at, _)| at)
                .filter(|&at| at <= ms);
            // A task blocked with a timeout wakes at its own time, with the
            // audio up to then, as often as the timeout says.
            let task = self
                .machine
                .next_task_deadline()
                .filter(|&at| at > self.now_ms && at <= ms);
            let Some(at) = timeline.into_iter().chain(task).min() else {
                break;
            };
            self.now_ms = at;
            self.machine.set_now(at);
            self.machine.finish_usb_restart()?;
            self.stream_position()?;
            if timeline == Some(at) {
                let (_, steps) = self.timeline.pop_first().unwrap();
                for step in steps {
                    self.run(step)?;
                }
            } else {
                if self.mixer {
                    self.effect_blocks(input)?;
                }
                self.machine.run_tasks()?;
                self.ui_events()?;
            }
        }
        self.now_ms = self.now_ms.max(ms);
        self.machine.set_now(self.now_ms);
        self.machine.finish_usb_restart()?;
        self.stream_position()?;
        if self.mixer {
            self.effect_blocks(input)?;
        }
        self.run_usb_bursts(self.now_ms * 1000)?;
        self.machine.run_periodic()?;
        self.ui_events()?;
        self.machine.run_tasks()?;
        self.ui_events()?;
        self.store_written_files()?;
        if let Some(directory) = &self.state_dir {
            self.machine.save_persistent(directory)?;
        }
        self.outputs()
    }

    /// Run the audio path's effect stage for each block due by now.
    fn effect_blocks(&mut self, input: &AudioInput) -> Result<(), Error> {
        let rate = self.audio_rate();
        const FRAMES: u64 = l6max::DSP_EFFECT_BLOCK_FRAMES as u64;
        // Blocks follow the input, which the server advances to the same
        // time before the device.
        let now = (self.now_ms * u64::from(self.audio_rate()) / 1000).min(input.clock_frames());
        let due = (now.saturating_sub(self.dsp_frames) / FRAMES).min(MAX_CATCH_UP_BLOCKS);
        if due == 0 {
            return Ok(());
        }
        let sends = (0..l6max::MIXER_CHANNELS)
            .map(|channel| self.machine.effect_send(channel))
            .collect::<Result<Vec<_>, _>>()?;
        let faders = (0..l6max::MIXER_CHANNELS)
            .map(|channel| self.machine.fader_gain(channel))
            .collect::<Result<Vec<_>, _>>()?;
        let master = crate::mix::master_gain(self.knobs[MASTER_KNOB]);
        self.machine.publish_eq()?;
        // USB 1/2 and USB 3/4 take CH 7's and CH 8's place.
        let usb_routes = [
            self.machine.mixer_global(l6max::MixerGlobal::Usb12)? != 0,
            self.machine.mixer_global(l6max::MixerGlobal::Usb34)? != 0,
        ];
        let (playback_open, capture_open) = {
            let usb = self.machine.usb_audio();
            (usb.playback_open(), usb.capture_open())
        };
        // Blocks follow on from the last, unless too many fell due; the
        // input stands at `now`.
        let start = self.dsp_frames.max(block_start(
            now.saturating_sub(MAX_CATCH_UP_BLOCKS * FRAMES),
        ));
        for block in 0..due {
            // Microframes before the block's end reach the USB path first.
            let end = start + (block + 1) * FRAMES;
            self.run_usb_bursts(end * 1_000_000 / u64::from(rate))?;
            let usb_playback = if playback_open {
                self.machine.usb_playback_block()?
            } else {
                vec![[0.0; crate::usb_audio::PLAYBACK_LANES]; l6max::DSP_EFFECT_BLOCK_FRAMES]
            };
            let usb_source = |channel: usize, frame: usize, source: (f32, f32)| match channel {
                6 if usb_routes[0] => (usb_playback[frame][0], usb_playback[frame][1]),
                7 if usb_routes[1] => (usb_playback[frame][2], usb_playback[frame][3]),
                _ => source,
            };
            let mut usb_capture = Vec::with_capacity(if capture_open {
                l6max::DSP_EFFECT_BLOCK_FRAMES
            } else {
                0
            });
            let mut peaks = [0.0f32; 2];
            let mut send = [(0.0f32, 0.0f32); l6max::DSP_EFFECT_BLOCK_FRAMES];
            let mut strips =
                [[0.0f32; l6max::DSP_EFFECT_BLOCK_FRAMES]; l6max::DSP_LIVE_INPUT_PLANES];
            let mut channel_peaks = [0.0f32; crate::panel::CHANNELS];
            for frame in 0..l6max::DSP_EFFECT_BLOCK_FRAMES {
                let back = input
                    .clock_frames()
                    .saturating_sub(start + block * FRAMES + frame as u64);
                let sources: Vec<_> = (0..l6max::MIXER_CHANNELS)
                    .map(|channel| usb_source(channel, frame, input.frame(channel, back)))
                    .collect();
                for (peak, (left, right)) in channel_peaks.iter_mut().zip(&sources) {
                    *peak = peak.max(left.abs()).max(right.abs());
                }
                for (strip, sample) in crate::mix::pre_fader(&sources).enumerate() {
                    strips[strip][frame] = sample;
                }
            }
            self.signal
                .block(end * 1000 / u64::from(rate), channel_peaks);
            let live = self.machine.live_mixer_block(&strips)?;
            for (frame, out) in send.iter_mut().enumerate() {
                let back = input
                    .clock_frames()
                    .saturating_sub(start + block * FRAMES + frame as u64);
                let at = start + block * FRAMES + frame as u64;
                let sources: Vec<_> = (0..l6max::MIXER_CHANNELS)
                    .map(|channel| {
                        let (left, right) = usb_source(channel, frame, input.frame(channel, back));
                        let (track_left, track_right) = self.playback_frame(channel, at);
                        (left + track_left, right + track_right)
                    })
                    .collect();
                for ((left, right), gain) in sources.iter().zip(&sends) {
                    out.0 += left * gain;
                    out.1 += right * gain;
                }
                if let Some(take) = &mut self.take {
                    crate::mix::record(&sources, &faders, master, &mut take.tracks);
                }
                // What payloads leave in the live mixer's output planes
                // joins the main mix before MASTER.
                let (pad_left, pad_right) = self.pads.frame();
                let (live_left, live_right) =
                    live.map_or((0.0, 0.0), |live| (live[0][frame], live[1][frame]));
                let live_gain = crate::mix::live_output_gain() * master;
                let after = (
                    pad_left + live_left * live_gain,
                    pad_right + live_right * live_gain,
                );
                let mixed = crate::mix::frame(&sources, &faders, master, after);
                peaks = [peaks[0].max(mixed.0.abs()), peaks[1].max(mixed.1.abs())];
                if capture_open {
                    usb_capture.push(crate::usb_audio::capture_lanes(&sources, mixed));
                }
                if let Some(sampling) = &mut self.sampling {
                    sampling.samples.extend([mixed.0, mixed.1]);
                }
                if let Some(capture) = &mut self.capture {
                    capture
                        .write_all(&crate::mix::capture_bytes(mixed))
                        .map_err(|error| Error::Image(format!("the audio capture: {error}")))?;
                }
                if let Some(line) = self
                    .sample_trace
                    .as_mut()
                    .and_then(|trace| trace.frame(mixed, at, rate))
                {
                    self.reports.push(Output::Trace(line));
                }
            }
            self.meter.block(peaks, FRAMES);
            self.machine.effect_block(&send)?;
            if capture_open {
                self.machine.usb_capture_block(&usb_capture)?;
            }
        }
        if let Some(capture) = &mut self.capture {
            capture
                .flush()
                .map_err(|error| Error::Image(format!("the audio capture: {error}")))?;
        }
        self.dsp_frames = start + due * FRAMES;
        Ok(())
    }

    fn outputs(&mut self) -> Result<Vec<Output>, Error> {
        let mut outputs = std::mem::take(&mut self.reports);
        outputs.extend(self.machine.take_trace().into_iter().map(Output::Trace));
        outputs.extend(
            std::mem::take(&mut self.machine.state_mut().usb_replies)
                .into_iter()
                .map(Output::UsbReply),
        );
        if self.mixer {
            let mixer = self.machine.mixer_lamps()?;
            self.lamps.rings = mixer.rings;
            for (channel, muted) in mixer.mutes.iter().enumerate() {
                self.lamps.leds[l6max::MIXER_MUTE_LED + channel] = *muted;
            }
            for setting in l6max::MIXER_ENCODER_MODES {
                if let Some(led) = setting.mode_led() {
                    self.lamps.leds[led] = self.mode_lamp && setting == mixer.mode;
                }
            }
        }
        for pad in 0..4 {
            let blink_lit = self.now_ms / l6max::PANEL_LED_BLINK_HALF_MS % 2 == 0;
            self.lamps.leds[l6max::SOUND_PAD_LED_FIRST + pad] = match self.pads.lamp(pad) {
                None => false,
                Some(playing) => !playing || blink_lit,
            };
        }
        if self.mixer {
            let effect_type =
                l6max::EfxType(u32::from(self.machine.guest().u8(l6max::mixer_efx_type)?));
            self.lamps.leds[l6max::TAP_LED] = match effect_type {
                l6max::EfxType::FIRST_POSITION => self.machine.state().dsp.pattern.lit(self.now_ms),
                _ if crate::services::dsp::tap_time_param(effect_type).is_some() => {
                    self.now_ms < self.tap_flash_until
                }
                _ => false,
            };
        }
        if self.mixer {
            for (channel, shown) in self.signal.shown().into_iter().enumerate() {
                self.lamps.leds[l6max::SIGNAL_RED_LED_FIRST + channel] = shown.red;
                self.lamps.leds[l6max::SIGNAL_GREEN_LED_FIRST + channel] = shown.green > 0;
                self.lamps.signal[channel] = shown.green;
            }
        }
        for (led, lit) in self.machine.payload_leds().iter().enumerate() {
            if let Some(lit) = lit {
                self.lamps.leds[led] = *lit;
            }
        }
        for (side, lit) in self.meter.segments().into_iter().enumerate() {
            for segment in 0..METER_SEGMENTS {
                self.lamps.leds[METER_LEDS[side] + segment] = segment < lit;
            }
        }
        let levels = self.lamps.levels();
        if self.reported != Some(levels) {
            self.reported = Some(levels);
            outputs.push(Output::Lamps(levels));
        }
        // Frames show only after startup has drawn the first screen, or
        // the busy overlay of an installed update.
        let ready = self.installed && self.machine.state().busy.is_some()
            || !self
                .timeline
                .values()
                .flatten()
                .any(|step| *step == Timed::Ready);
        let generation = self.machine.frame_generation();
        if ready && generation != self.frames {
            self.frames = generation;
            outputs.push(Output::Frame(self.machine.display()?));
        }
        Ok(outputs)
    }

    fn at(&mut self, ms: u64, step: Timed) {
        self.timeline.entry(ms).or_default().push(step);
    }

    fn run(&mut self, step: Timed) -> Result<(), Error> {
        match step {
            Timed::Chase(step) => {
                self.lamps.rings = [RING_DARK; 8];
                let first = step * l6max::STARTUP_CHASE_SEGMENTS_PER_STEP;
                for segment in first..first + l6max::STARTUP_CHASE_SEGMENTS_PER_STEP {
                    if segment < panel::CHANNELS * 9 {
                        self.lamps.rings[segment / 9][segment % 9] = panel::FULL;
                    }
                }
            }
            Timed::AllLit => self.lamps.rings = [RING_FULL; 8],
            Timed::Dark => self.lamps.rings = [RING_DARK; 8],
            // Finishing an installed update shows the busy overlay.
            Timed::InstalledBusy => {
                self.machine.state_mut().busy = Some(crate::setup::BusyOverlay {
                    shown_ms: self.now_ms,
                    step: None,
                });
            }
            Timed::Ready if self.installed => {
                self.dsp_frames = block_start(self.now_ms * u64::from(self.audio_rate()) / 1000);
                self.mixer = true;
                self.lamps.leds[panel::LED_STARTED] = true;
            }
            Timed::Ready => {
                self.signal_mono_from = self.now_ms + l6max::SIGNAL_MONO_START_AFTER_READY_MS;
                // Without a card the device stays on its startup screen
                // until the card check gives up; the recorder window then
                // opens under the notice. (The HLE draws no startup screen.)
                if self.machine.card_present() {
                    self.machine.show_home()?;
                }
                self.machine.apply_stored_effect()?;
                self.dsp_frames = block_start(self.now_ms * u64::from(self.audio_rate()) / 1000);
                self.machine.show_mixer()?;
                self.mixer = true;
                self.lamps.leds[panel::LED_STARTED] = true;
                self.at(self.now_ms + l6max::CFG_AUTOSAVE_PERIOD_MS, Timed::Autosave);
                self.open_card_project()?;
            }
            Timed::Goodbye => {
                self.machine.notify(l6max::NotificationId::GOODBYE)?;
                self.at(self.now_ms + l6max::GUI_DISPLAY_CYCLE_MS, Timed::PowerOff);
            }
            Timed::PowerOff if self.machine.notification_shows() => {
                self.at(self.now_ms + l6max::GUI_DISPLAY_CYCLE_MS, Timed::PowerOff);
            }
            Timed::PowerOff => {
                self.timeline.clear();
                self.power = Power::Off { reported: false };
                // Execute's update waits in MAIN NOR for the installer.
                if self.machine.update_requested() {
                    self.machine.state_mut().persistent.set_update_marker(true);
                }
                if let Some(directory) = &self.state_dir {
                    self.machine.save_persistent(directory)?;
                }
            }
            Timed::Autosave => {
                self.machine.autosave()?;
                self.at(self.now_ms + l6max::CFG_AUTOSAVE_PERIOD_MS, Timed::Autosave);
            }
            Timed::ModeLamp => self.mode_lamp = true,
            Timed::PowerHeld if self.power_held => {
                self.machine
                    .queue_ui_event([0, EDGE_HOLD, l6max::UiEventId::POWER.0, 0, 0]);
                self.machine.queue_ui_event([
                    l6max::UiRoute::SYSTEM.0,
                    EDGE_PRESS,
                    l6max::UiEventId::POWER_OFF.0,
                    0,
                    0,
                ]);
                self.ui_events()?;
            }
            Timed::PowerHeld => {}
            Timed::DisplayCycle => {
                self.machine.display_cycle()?;
                self.at(
                    self.now_ms + l6max::GUI_DISPLAY_CYCLE_MS,
                    Timed::DisplayCycle,
                );
            }
            // The trace lines QEMU logs for the exchange.
            Timed::RtcRequest => self.reports.push(Output::Trace(format!(
                "l6 main RTC request at {} ms\n",
                self.now_ms
            ))),
            Timed::RtcPoll => {
                self.run(Timed::RtcRequest)?;
                self.at(
                    self.now_ms + l6max::RTC_POLL_RESPONSE_MS,
                    Timed::RtcResponse,
                );
                self.at(self.now_ms + l6max::RTC_POLL_MS, Timed::RtcPoll);
            }
            Timed::PowerInput => self.power_input(false),
            Timed::NoCard => {
                self.machine.show_home()?;
                self.machine.notify(l6max::NotificationId::CARD_REMOVED)?;
            }
            Timed::FactoryCheck => {
                if FACTORY_CHORD.iter().all(|pad| self.held.contains(*pad)) {
                    // Factory mode keeps the startup screen (which the HLE
                    // does not draw) and starts USB without the recorder.
                    self.factory = true;
                    self.machine
                        .guest()
                        .set_u32(l6max::system_mode, l6max::SystemMode::FACTORY.0)?;
                    for steps in self.timeline.values_mut() {
                        steps.retain(|step| {
                            !matches!(
                                step,
                                Timed::Ready
                                    | Timed::ModeLamp
                                    | Timed::NoCard
                                    | Timed::TapFlash
                                    | Timed::SignalTick
                            )
                        });
                    }
                    let reset = self.now_ms - l6max::FACTORY_CHORD_CHECK_MS;
                    self.at(reset + l6max::FACTORY_USB_START_MS, Timed::FactoryUsb);
                }
            }
            Timed::FactoryUsb => self.factory_usb = true,
            Timed::TapFlash => {
                let effect_type =
                    l6max::EfxType(u32::from(self.machine.guest().u8(l6max::mixer_efx_type)?));
                let shown = crate::services::dsp::tap_time_param(effect_type);
                if shown.is_some() {
                    self.tap_flash_until = self.now_ms + l6max::TAP_FLASH_MS;
                }
                let index = shown.unwrap_or(l6max::MIXER_EFX_DELAY_TIME);
                let time = self
                    .machine
                    .guest()
                    .u16(l6max::mixer_efx_params + 2 * index)?;
                let period = if time == 0 {
                    l6max::MIXER_EFX_TIME_DEFAULT_MS
                } else {
                    time
                };
                self.at(self.now_ms + u64::from(period), Timed::TapFlash);
            }
            Timed::SignalTick => {
                self.signal
                    .tick(self.now_ms, self.now_ms >= self.signal_mono_from);
                self.at(self.now_ms + l6max::SIGNAL_TICK_MS, Timed::SignalTick);
            }
            Timed::NewCard => self.machine.new_card_prompt()?,
            Timed::FactorySession => self.machine.expire_factory_session()?,
            Timed::RtcResponse => self.reports.push(Output::Trace(format!(
                "l6 panel RTC response start at {} ms\n",
                self.now_ms
            ))),
            Timed::Detent(channel) => {
                let pending = self.detents[channel];
                if pending != 0 {
                    self.detents[channel] -= pending.signum();
                    self.reports.push(Output::Detent {
                        channel,
                        lower: pending < 0,
                    });
                    self.machine.turn(channel, pending.signum())?;
                }
                if self.detents[channel] != 0 {
                    self.at(self.now_ms + DETENT_MS, Timed::Detent(channel));
                }
            }
            Timed::BounceStep => self.bounce_step()?,
            Timed::Tick => {
                let started = self
                    .take
                    .as_ref()
                    .map(|take| take.started_ms)
                    .or(self.sampling.as_ref().map(|sampling| sampling.started_ms));
                if let Some(started_ms) = started {
                    let seconds = ((self.now_ms - started_ms) / 1000) as u32;
                    self.machine
                        .update_recorder(|recorder| recorder.elapsed_seconds = seconds)?;
                    let next = started_ms + (u64::from(seconds) + 1) * 1000;
                    self.at(next, Timed::Tick);
                }
            }
        }
        Ok(())
    }

    /// The user presses a control, by its host name.
    pub fn press(&mut self, control: &str) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        self.held.insert(control.to_owned());
        if self.startup_holds(control) {
            return Ok(());
        }
        if control == "power" {
            self.power_input(true);
            self.power_held = true;
            self.at(self.now_ms + l6max::UI_POWER_HOLD_MS, Timed::PowerHeld);
            return self.button_event(l6max::UiEventId::POWER.0, EDGE_PRESS);
        }
        match route_event(control) {
            Some(event) => self.button_event(event, edge(control, true))?,
            None => self.stock_press(control)?,
        }
        if let Some((pad, path)) = self.machine.take_pad_assignment() {
            self.assign_pad(pad, path.as_deref())?;
        }
        if self.machine.take_setup_finished() && self.card_lacks_system_file()? {
            self.at(self.now_ms + l6max::SETUP_NEW_CARD_MS, Timed::NewCard);
        }
        self.open_card_project()?;
        match self.machine.take_bounce_request() {
            Some(real_time) => self.start_bounce(real_time),
            None => Ok(()),
        }
    }

    /// Sound Assign gave pad `pad` the file at `path` (below `A:\\`,
    /// `\\`-separated), or none: the settings file on the card follows.
    fn assign_pad(&mut self, pad: usize, path: Option<&str>) -> Result<(), Error> {
        let file = path.map(|path| path.replace('\\', "/"));
        self.pads.set_file(pad, file.as_deref());
        let Some(card) = self.card.clone() else {
            return Ok(());
        };
        let mut volume = sd_image::open(&card).map_err(image_error)?;
        let settings = sd_image::pad_settings::settings_path(l6fw::Model::L6max);
        if let Ok(mut data) = volume.read(settings) {
            match &file {
                Some(file) => sd_image::pad_settings::set_file(&mut data, pad, file),
                None => sd_image::pad_settings::clear_file(&mut data, pad),
            }
            volume.write(settings, &data).map_err(image_error)?;
            volume.flush().map_err(image_error)?;
        }
        Ok(())
    }

    /// The power switch's input changes, which QEMU's machine logs.
    fn power_input(&mut self, pressed: bool) {
        let line = format!(
            "l6 main power input={} at {} ms\n",
            u8::from(pressed),
            self.now_ms
        );
        self.reports.push(Output::Trace(line));
    }

    /// Whether the device has powered itself off.
    pub fn powered_off(&self) -> bool {
        matches!(self.power, Power::Off { .. })
    }

    /// The user lets go of a control.
    pub fn release(&mut self, control: &str) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        self.held.remove(control);
        if self.startup_holds(control) {
            return Ok(());
        }
        if control == "power" {
            self.power_input(false);
            self.power_held = false;
            return self.button_event(l6max::UiEventId::POWER.0, EDGE_RELEASE);
        }
        match route_event(control) {
            Some(event) => self.button_event(event, edge(control, false)),
            None => Ok(()),
        }
    }

    /// Whether startup only notes `control`: sound pads until startup is
    /// done, and every control but Power in factory mode, whose own
    /// controls the HLE does not model.
    fn startup_holds(&self, control: &str) -> bool {
        (self.factory && control != "power") || (!self.mixer && control.starts_with("sound-pad-"))
    }

    /// Whether the card in the slot has no system file.
    fn card_lacks_system_file(&self) -> Result<bool, Error> {
        let Some(card) = &self.card else {
            return Ok(false);
        };
        let (name, _) = sd_image::system_file(l6fw::Model::L6max);
        Ok(!sd_image::open(card).map_err(image_error)?.exists(name))
    }

    /// A panel button's route-0 event goes through the UI task.
    fn button_event(&mut self, event: u32, edge: u32) -> Result<(), Error> {
        self.machine.queue_ui_event([0, edge, event, 0, 0]);
        self.ui_events()
    }

    /// Hand the queued UI events to the button handler, in order.
    fn ui_events(&mut self) -> Result<(), Error> {
        while let Some(words) = self.machine.next_ui_event() {
            if self.machine.ui_event(words)? {
                self.stock_ui_event(words)?;
            }
        }
        if let Some(lit) = self.machine.take_play_lamp() {
            self.lamps.leds[panel::LED_PLAY] = lit;
        }
        Ok(())
    }

    /// The stock handler's part: a recorder button acts on the current
    /// window, through its key table for a payload's window.
    fn stock_ui_event(&mut self, [route, edge, event, ..]: [u32; 5]) -> Result<(), Error> {
        if [route, edge, event]
            == [
                l6max::UiRoute::SYSTEM.0,
                EDGE_PRESS,
                l6max::UiEventId::POWER_OFF.0,
            ]
        {
            return self.shut_down();
        }
        let Some((control, key)) = (route == 0)
            .then(|| ROUTE_EVENTS.iter().find(|(_, id, _)| *id == event))
            .flatten()
            .map(|(control, _, key)| (*control, *key))
        else {
            return Ok(());
        };
        // TAP leaves a notification on screen and acts, as QEMU shows.
        if control != "tap-button" && self.machine.notification_takes(edge)? {
            return Ok(());
        }
        let window = self.machine.current_window()?;
        let stock = crate::machine::STOCK_WINDOWS.contains(&window);
        // The analog front end changes; the screen does not. The audio
        // path does not use these controls yet.
        if let Some((_, led)) = TOGGLES.iter().find(|(name, _)| *name == control) {
            if edge == EDGE_PRESS {
                self.lamps.leds[*led] = !self.lamps.leds[*led];
                if let Some((_, global)) = MODE_GLOBALS.iter().find(|(name, _)| *name == control) {
                    self.machine.toggle_mixer_global(*global)?;
                }
            }
            return Ok(());
        }
        if SWITCHES.iter().any(|(name, _)| *name == control) {
            return Ok(());
        }
        if let Some(pad) = PAD_CONTROLS.iter().position(|name| *name == control) {
            return self.pad_event(pad, edge);
        }
        if control == "rec-record" && stock {
            return self.rec_edge(edge);
        }
        match (key, stock) {
            (Some(key), false) => self.machine.window_key(key as u32, edge == EDGE_PRESS),
            _ if edge == EDGE_PRESS => self.stock_press(control),
            _ => Ok(()),
        }
    }

    /// REC starts a take when it is let go, unless a pad was pressed while
    /// it was held, which samples into that pad instead.
    fn rec_edge(&mut self, edge: u32) -> Result<(), Error> {
        match edge {
            EDGE_PRESS => {
                self.rec_held = Some(false);
                Ok(())
            }
            _ => match self.rec_held.take() {
                // REC stops a take in progress, as QEMU shows.
                Some(false) if self.take.is_some() => self.stop_take(),
                Some(false) => self.record(),
                _ => Ok(()),
            },
        }
    }

    /// A sound pad's press or release: with REC held, it starts sampling
    /// into the pad and a second press stops; otherwise the pad plays.
    fn pad_event(&mut self, pad: usize, edge: u32) -> Result<(), Error> {
        if edge == EDGE_RELEASE {
            self.pads.release(pad);
            return Ok(());
        }
        if edge != EDGE_PRESS {
            return Ok(());
        }
        if let Some(sampling) = &self.sampling {
            return if usize::from(sampling.pad) == pad {
                self.finish_sampling()
            } else {
                Ok(())
            };
        }
        if let Some(chord) = &mut self.rec_held {
            if self.take.is_none() && self.card.is_some() {
                *chord = true;
                return self.start_sampling(pad as u8);
            }
        }
        let Some(card) = self.card.clone() else {
            return Ok(());
        };
        let machine = &mut self.machine;
        self.pads.press(pad, &card, |format| {
            // The rate a pad WAV must have: the stock check loads it into r0
            // for PCM and r2 for float, where hooks may change it.
            let (offset, register) = match format {
                WAV_FLOAT => (PAD_OPEN_FLOAT_RATE, 2),
                _ => (PAD_OPEN_PCM_RATE, 0),
            };
            let mut registers = [0; 4];
            registers[register] = STOCK_RATE;
            let (registers, _) =
                machine.stock(|call| call.offset_hooks(PAD_OPEN_SITE, offset, registers))?;
            Ok(registers[register])
        })
    }

    /// The pad sampler starts recording the main mix.
    fn start_sampling(&mut self, pad: u8) -> Result<(), Error> {
        self.machine.send(Event::PadSampleStart(pad))?;
        self.rec_mode(l6max::RecMode::RECORDING)?;
        self.sampling = Some(Sampling {
            pad,
            started_ms: self.now_ms,
            samples: Vec::new(),
        });
        self.machine.update_recorder(|recorder| {
            recorder.transport = Transport::Recording;
            recorder.elapsed_seconds = 0;
        })?;
        self.at(self.now_ms + 1000, Timed::Tick);
        Ok(())
    }

    /// The pad sampler writes its WAV into the pad's folder, named by when
    /// the file was created, and assigns it to the pad.
    fn finish_sampling(&mut self) -> Result<(), Error> {
        let Some(sampling) = self.sampling.take() else {
            return Ok(());
        };
        let card = self.card.clone().expect("sampling needs a card");
        let pad = usize::from(sampling.pad);
        // QEMU creates the file once the first second is buffered.
        let created_ms = sampling.started_ms + 1000;
        let name = self.clock_name(created_ms);
        let file = format!("SOUND_PAD/PAD{}/{name}.wav", pad + 1);
        let mut volume = sd_image::open(&card).map_err(image_error)?;
        for directory in ["SOUND_PAD".to_string(), format!("SOUND_PAD/PAD{}", pad + 1)] {
            if !volume.exists(&directory) {
                volume.create_dir(&directory).map_err(image_error)?;
            }
        }
        volume
            .write(
                &file,
                &pad_wav(
                    &sampling.samples,
                    &self.clock_stamp(created_ms),
                    self.file_rate,
                ),
            )
            .map_err(image_error)?;
        let settings = sd_image::pad_settings::settings_path(l6fw::Model::L6max);
        if let Ok(mut data) = volume.read(settings) {
            sd_image::pad_settings::set_file(&mut data, pad, &file);
            volume.write(settings, &data).map_err(image_error)?;
            self.machine.guest().write(
                l6max::sound_pad_paths,
                sd_image::pad_settings::fields(&data),
            )?;
        }
        volume.flush().map_err(image_error)?;
        self.pads.assign(pad, &file);
        self.machine.send(Event::PadSampleStop)?;
        self.rec_mode(l6max::RecMode::STOPPED)?;
        self.machine.update_recorder(|recorder| {
            recorder.transport = Transport::Stopped;
            recorder.elapsed_seconds = 0;
        })
    }

    /// Stock shutdown: save, say goodbye, power off.
    fn shut_down(&mut self) -> Result<(), Error> {
        if self
            .timeline
            .values()
            .flatten()
            .any(|step| *step == Timed::Goodbye)
        {
            return Ok(());
        }
        self.machine.shutdown_save()?;
        self.at(self.now_ms + l6max::SHUTDOWN_GOODBYE_MS, Timed::Goodbye);
        Ok(())
    }

    /// What a press does without a payload taking it.
    fn stock_press(&mut self, control: &str) -> Result<(), Error> {
        if let Some(setting) = crate::mixer::mode_control(control) {
            return self.machine.select_mode(setting);
        }
        if let Some(channel) = crate::mixer::mute_control(control) {
            return self.machine.press_mute(channel);
        }
        if let Some(key) = control
            .strip_prefix("recorder-function-")
            .and_then(|key| key.parse().ok())
            .filter(|key| (1..=4).contains(key))
        {
            return self.machine.press_function(key);
        }
        if let Some(scene) = ["scene-a", "scene-b", "scene-c", "scene-d"]
            .iter()
            .position(|name| *name == control)
        {
            return self.machine.press_scene(scene);
        }
        match control {
            "tap-button" => self.machine.press_tap(),
            "efx-select" => self.machine.next_effect(),
            "rec-record" => self.record(),
            "rec-play-stop" => self.play_stop(),
            "rec-bounce" => self.machine.open_bounce_menu(),
            other => Err(Error::Unsupported {
                service: format!("pressing {other}"),
                payload: "the panel".into(),
            }),
        }
    }

    /// The user turns channel `channel`'s encoder (0-7) by `detents`,
    /// negative down.
    /// MAIN knob `knob` (SOUND PAD, EFX RTN, MASTER, MONITOR, SUB-OUT) is at
    /// ADC reading `value`.
    pub fn set_knob(&mut self, knob: usize, value: u16) {
        self.knobs[knob] = value;
        self.pads
            .set_knobs(self.knobs[SOUND_PAD_KNOB], self.knobs[MASTER_KNOB]);
    }

    /// The encoder turns `detents` further; the detents arrive one by one.
    pub fn turn(&mut self, channel: usize, detents: i32) -> Result<(), Error> {
        self.detents[channel] = self.detents[channel].saturating_add(detents);
        let armed = self
            .timeline
            .values()
            .any(|steps| steps.contains(&Timed::Detent(channel)));
        if !armed && self.detents[channel] != 0 {
            self.at(self.now_ms + DETENT_MS, Timed::Detent(channel));
        }
        Ok(())
    }

    /// Whether firmware has started its USB controller: from the end of
    /// startup, except while a mode change restarts it.
    pub fn usb_running(&self) -> bool {
        (self.mixer || self.factory_usb) && !self.machine.usb_restarting()
    }

    /// Whether the USB audio interface is in its Stereo Mix mode.
    pub fn usb_stereo_mix(&self) -> bool {
        self.machine.usb_stereo_mix()
    }

    /// The host connected, or configured the device: the streaming
    /// interfaces return to alternate 0.
    pub fn usb_reset(&mut self) {
        if let Some(reply) = self.machine.usb_audio().reset() {
            self.machine.state_mut().usb_replies.push(reply);
        }
    }

    pub fn usb_set_interface(&mut self, interface: u8, alternate: u8) {
        self.machine.usb_audio().set_interface(interface, alternate);
    }

    pub fn usb_clock_range(&mut self) -> Result<Vec<u8>, Error> {
        self.machine.usb_clock_range()
    }

    pub fn usb_clock_current(&mut self) -> Result<u32, Error> {
        self.machine.usb_clock_current()
    }

    pub fn usb_clock_select(&mut self, hz: u32) -> Result<bool, Error> {
        self.machine.usb_clock_select(hz)
    }

    /// The host starts a timed burst; it ends at guest time, with a reply.
    pub fn usb_burst(&mut self, sequence: u32, endpoints: u32, data: &[u8]) -> Result<(), i32> {
        let now_us = self.now_ms * 1000;
        self.machine
            .usb_audio()
            .start_burst(sequence, endpoints, data, now_us)
    }

    /// Transfer the microframes due by `until_us`.
    fn run_usb_bursts(&mut self, until_us: u64) -> Result<(), Error> {
        if self
            .machine
            .usb_audio()
            .next_microframe_us()
            .is_none_or(|at| at > until_us)
        {
            return Ok(());
        }
        let rate = self.machine.usb_rate()?;
        if let Some(reply) = self.machine.usb_audio().run_burst(until_us, rate) {
            self.machine.state_mut().usb_replies.push(reply);
        }
        Ok(())
    }

    /// The card USB File Transfer exposes as a card reader, once it has
    /// started the USB device again.
    pub fn usb_card_reader(&self) -> Option<&Path> {
        self.card
            .as_deref()
            .filter(|_| self.machine.usb_card_reader())
    }

    /// The card is ejected: the recorder loses its project and says so.
    pub fn eject_card(&mut self) -> Result<(), Error> {
        if self.card.take().is_none() {
            return Ok(());
        }
        self.machine.set_now(self.now_ms);
        self.machine.remove_card();
        self.machine.state_mut().card_image = None;
        self.playback = None;
        self.project = None;
        self.lamps.leds[panel::LED_PLAY] = false;
        self.rec_mode(l6max::RecMode::STOPPED)?;
        self.machine.update_recorder(|recorder| {
            recorder.project = None;
            recorder.length_seconds = None;
            recorder.transport = Transport::Stopped;
            recorder.elapsed_seconds = 0;
        })?;
        self.machine.notify(l6max::NotificationId::CARD_REMOVED)
    }

    /// The card image at `path` is inserted.
    pub fn insert_card(&mut self, path: &Path) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        let card = crate::services::fs::Card::from_image(path)?;
        self.card = Some(path.to_owned());
        self.machine.state_mut().card_image = Some(path.to_owned());
        self.machine.card_inserted(card)?;
        self.machine.update_recorder(|_| {})?;
        self.project_opened = false;
        self.open_card_project()
    }

    /// A USB host connects.
    pub fn usb_host_connected(&mut self) -> Result<(), Error> {
        self.machine
            .notify(l6max::NotificationId::USB_HOST_CONNECTED)
    }

    /// Write the main mix to `path` as signed 32-bit stereo frames.
    pub fn capture_to(&mut self, path: &std::path::Path) -> Result<(), Error> {
        let file = std::fs::File::create(path)
            .map_err(|error| Error::Image(format!("{}: {error}", path.display())))?;
        self.capture = Some(std::io::BufWriter::new(file));
        Ok(())
    }

    /// Persist the NOR and RTC in state directory `directory`.
    pub fn persist_in(&mut self, directory: PathBuf) {
        self.state_dir = Some(directory);
    }

    /// The USB host sent a complete MIDI message on `cable`.
    pub fn midi_from_usb(&mut self, cable: u32, bytes: &[u8]) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        self.machine.midi_from_usb(cable, bytes)?;
        if self.machine.factory_session() {
            self.at(
                self.now_ms + l6max::FACTORY_SESSION_TIMEOUT_MS,
                Timed::FactorySession,
            );
        }
        // The Editor may assign a pad.
        if let Some((pad, path)) = self.machine.take_pad_assignment() {
            self.assign_pad(pad, path.as_deref())?;
        }
        Ok(())
    }

    /// Bytes arrived on the MIDI IN jack.
    pub fn midi_from_din(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        self.machine.midi_from_din(bytes)
    }

    /// USB MIDI event packets for the host's MIDI IN endpoint, oldest first.
    pub fn take_usb_midi(&mut self, most: usize) -> Vec<[u8; 4]> {
        let queue = &mut self.machine.state_mut().midi.usb_in;
        queue.drain(..most.min(queue.len())).collect()
    }

    /// Bytes for the MIDI OUT jack.
    pub fn take_din_midi(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.machine.state_mut().midi.din_out)
    }

    fn rec_mode(&mut self, mode: l6max::RecMode) -> Result<(), Error> {
        self.machine.guest().write(l6max::rec_mode, &[mode.0])
    }

    fn record(&mut self) -> Result<(), Error> {
        if self.take.is_some() || self.machine.recorder().transport != Transport::Stopped {
            return Ok(());
        }
        let card = self.card.clone().ok_or_else(|| Error::Unsupported {
            service: "recording without a card".into(),
            payload: "the recorder".into(),
        })?;
        // A take starts a new project, except in bounce mode, where it
        // records over the bounced project as its next take.
        let project = match (&self.project, self.bounce_mode) {
            (Some(project), true) => project.clone(),
            _ => {
                self.project = None;
                self.project_name()
            }
        };
        let mut volume = sd_image::open(&card).map_err(image_error)?;
        let number = TRACKS
            .iter()
            .take(l6max::MIXER_CHANNELS)
            .filter_map(|(name, _)| latest_take(&mut volume, &project, name))
            .max()
            .map_or(1, |latest| latest + 1);
        for directory in ["RECORDER".to_string(), format!("RECORDER/{project}")] {
            if !volume.exists(&directory) {
                volume.create_dir(&directory).map_err(image_error)?;
            }
        }
        volume.flush().map_err(image_error)?;
        for directory in ["RECORDER".to_string(), format!("RECORDER/{project}")] {
            self.machine.add_card_directory(&directory);
        }
        // The take's folder and number, as the recorder sets them before
        // its start callback.
        let folder = format!("A:\\RECORDER\\{project}");
        let mut units: Vec<u8> = folder
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        units.truncate(2 * 256);
        self.machine
            .guest()
            .write(l6max::recording_date_directory, &units)?;
        self.machine
            .guest()
            .set_u32(l6max::current_project, number)?;
        self.machine.guest().set_u32(l6max::next_project, number)?;
        self.machine
            .guest()
            .set_u32(l6max::rec_stream_position, 0)?;
        self.machine
            .guest()
            .write(l6max::rec_stream_position_valid, &[1])?;
        self.machine.send(Event::RecordStart)?;
        self.rec_mode(l6max::RecMode::RECORDING)?;
        let started_ms = self.now_ms;
        self.machine.update_recorder(|recorder| {
            recorder.project = Some(project.clone());
            recorder.transport = Transport::Recording;
            recorder.elapsed_seconds = 0;
        })?;
        self.start_playback()?;
        self.take = Some(Take {
            project,
            started_ms,
            number,
            tracks: vec![Vec::new(); TRACKS.len()],
        });
        self.at(started_ms + 1000, Timed::Tick);
        Ok(())
    }

    /// The take in progress ends and is written.
    fn stop_take(&mut self) -> Result<(), Error> {
        let Some(take) = self.take.take() else {
            return Ok(());
        };
        self.playback = None;
        self.write_take(&take)?;
        self.machine.send(Event::RecordStop)?;
        self.machine
            .guest()
            .write(l6max::rec_stream_position_valid, &[0])?;
        self.project = Some(take.project);
        self.rec_mode(l6max::RecMode::STOPPED)?;
        self.machine.update_recorder(|recorder| {
            recorder.transport = Transport::Stopped;
            recorder.elapsed_seconds = 0;
        })
    }

    fn play_stop(&mut self) -> Result<(), Error> {
        if self.take.is_some() {
            return self.stop_take();
        }
        match self.machine.recorder().transport {
            Transport::Playing => {
                self.playback = None;
                self.rec_mode(l6max::RecMode::STOPPED)?;
                self.lamps.leds[panel::LED_PLAY] = false;
                self.machine
                    .update_recorder(|recorder| recorder.transport = Transport::Stopped)
            }
            _ => {
                self.start_playback()?;
                // A project with no published track does not play.
                if self.playback.is_none() && self.project.is_some() {
                    return Ok(());
                }
                self.rec_mode(l6max::RecMode::PLAYING)?;
                self.lamps.leds[panel::LED_PLAY] = true;
                self.machine
                    .update_recorder(|recorder| recorder.transport = Transport::Playing)
            }
        }
    }

    /// `YYMMDD_HHMMSS` from the device clock.
    fn project_name(&self) -> String {
        self.clock_name(self.now_ms)
    }

    /// The device clock at guest time `ms`: year (two digits), month, day,
    /// hour, minute and second.
    fn clock(&self, ms: u64) -> [u32; 6] {
        let (year, month, day, hour, minute, second) = POWER_ON;
        let seconds = second + minute * 60 + hour * 3600 + (ms / 1000) as u32;
        [
            year,
            month,
            day,
            seconds / 3600 % 24,
            seconds / 60 % 60,
            seconds % 60,
        ]
    }

    /// `YYMMDD_HHMMSS` at guest time `ms`.
    fn clock_name(&self, ms: u64) -> String {
        let [year, month, day, hour, minute, second] = self.clock(ms);
        format!("{year:02}{month:02}{day:02}_{hour:02}{minute:02}{second:02}")
    }

    /// `YYYY-MM-DD` and `HH:MM:SS` at guest time `ms`, as a WAV's
    /// broadcast extension dates it.
    fn clock_stamp(&self, ms: u64) -> (String, String) {
        let [year, month, day, hour, minute, second] = self.clock(ms);
        (
            format!("{:04}-{month:02}-{day:02}", 2000 + year),
            format!("{hour:02}:{minute:02}:{second:02}"),
        )
    }

    /// The recorder's stream position: samples into the take, valid while
    /// one records.
    fn stream_position(&mut self) -> Result<(), Error> {
        let Some(take) = &self.take else {
            return Ok(());
        };
        let samples = (self.now_ms - take.started_ms) * u64::from(self.audio_rate()) / 1000;
        let mut guest = self.machine.guest();
        guest.set_u32(l6max::rec_stream_position, samples as u32)?;
        guest.write(l6max::rec_stream_position_valid, &[1])
    }

    fn store_written_files(&mut self) -> Result<(), Error> {
        store_written_files(&mut self.machine, self.card.as_deref())
    }

    /// The selected project's tracks, at source level, by channel: the
    /// latest take of each, or none.
    fn project_tracks(&mut self) -> Result<Vec<Vec<(f32, f32)>>, Error> {
        let (Some(project), Some(card)) = (self.project.clone(), self.card.clone()) else {
            return Ok(Vec::new());
        };
        let project = project.as_str();
        let mut volume = sd_image::open(&card).map_err(image_error)?;
        let mut tracks = Vec::new();
        for (channel, (name, _)) in TRACKS.iter().take(l6max::MIXER_CHANNELS).enumerate() {
            let Some(number) = latest_take(&mut volume, project, name) else {
                tracks.push(Vec::new());
                continue;
            };
            let path = format!("RECORDER/{project}/{name}_{number:02}.wav");
            let frames = self.scan_track(&mut volume, &path)?.unwrap_or_default();
            tracks.push(
                frames
                    .into_iter()
                    .map(|frame| crate::mix::from_track(channel, frame))
                    .collect(),
            );
        }
        Ok(tracks)
    }

    /// Track file `path`'s frames, if the track scanner publishes it: only
    /// at a nonzero rate, as the hooks placed after it reads the rate leave
    /// it.
    fn scan_track<D: sd_image::BlockDevice>(
        &mut self,
        volume: &mut sd_image::Volume<D>,
        path: &str,
    ) -> Result<Option<Vec<(f32, f32)>>, Error> {
        let bytes = volume.read(path).map_err(image_error)?;
        let rate = wav_rate(&bytes).unwrap_or(0);
        let ([rate, ..], _) = self
            .machine
            .stock(|call| call.offset_hooks(SCAN_SITE, SCAN_RATE_OFFSET, [rate, 0, 0, 0]))?;
        if rate == 0 {
            return Ok(None);
        }
        decode_wav(&bytes)
            .map(Some)
            .map_err(|error| Error::Image(format!("{path}: {error}")))
    }

    /// Once the recorder screen first shows, it opens the newest project on
    /// the card: tracks it lacks and its first MASTER take are written
    /// silent, as long as its longest track. Observed in QEMU with one
    /// project; that the newest by name is chosen among several is assumed.
    fn open_card_project(&mut self) -> Result<(), Error> {
        if self.project_opened
            || !self.mixer
            || self.machine.current_window()? != l6max::gui_recorder_window
        {
            return Ok(());
        }
        self.project_opened = true;
        let (None, Some(card)) = (&self.project, self.card.clone()) else {
            return Ok(());
        };
        let mut volume = sd_image::open(&card).map_err(image_error)?;
        let Ok(entries) = volume.entries("RECORDER") else {
            return Ok(());
        };
        let mut names: Vec<String> = entries
            .into_iter()
            .filter(|entry| entry.directory)
            .map(|entry| entry.name)
            .collect();
        names.sort();
        let Some(project) = names
            .into_iter()
            .rev()
            .find(|name| volume.exists(&format!("RECORDER/{name}/{PROJECT_FILE}")))
        else {
            return Ok(());
        };
        let mut frames = 0;
        let mut missing = false;
        for (name, _) in TRACKS {
            if let Some(number) = latest_take(&mut volume, &project, name) {
                let path = format!("RECORDER/{project}/{name}_{number:02}.wav");
                if let Some(track) = self.scan_track(&mut volume, &path)? {
                    frames = frames.max(track.len());
                }
            } else {
                missing = true;
            }
        }
        for (name, channels) in TRACKS {
            if missing && latest_take(&mut volume, &project, name).is_none() {
                let path = format!("RECORDER/{project}/{name}_01.wav");
                volume
                    .write(&path, &silent_wav(channels, frames as u32, self.file_rate))
                    .map_err(image_error)?;
            }
        }
        // The project's channel levels become the mixer's.
        let settings = volume
            .read(&format!("RECORDER/{project}/{PROJECT_FILE}"))
            .map_err(image_error)?;
        if let Some(levels) = settings.get(PROJECT_LEVELS..PROJECT_LEVELS + 12) {
            let mut guest = self.machine.guest();
            for channel in 0..l6max::MIXER_CHANNELS {
                let level = levels[l6max::MIXER_CHANNEL_INDEX[channel] as usize];
                let parameter =
                    crate::mixer::Parameter::Channel(l6max::MixerSetting::Level, channel);
                crate::mixer::set(&mut guest, parameter, level)?;
            }
            drop(guest);
            self.machine.show_mixer()?;
        }
        volume.flush().map_err(image_error)?;
        let length = (frames as u64 / u64::from(self.file_rate)) as u32;
        self.project = Some(project.clone());
        self.machine.update_recorder(|recorder| {
            recorder.project = Some(project);
            recorder.length_seconds = Some(length);
        })
    }

    /// The selected project starts playing into the channels from its start.
    fn start_playback(&mut self) -> Result<(), Error> {
        let tracks = self.project_tracks()?;
        self.playback = (!tracks.iter().all(Vec::is_empty)).then(|| Playback {
            tracks,
            start_frame: self.dsp_frames,
        });
        Ok(())
    }

    /// Channel `channel`'s playing track at audio frame `at`, or silence.
    fn playback_frame(&self, channel: usize, at: u64) -> (f32, f32) {
        let Some(playback) = &self.playback else {
            return (0.0, 0.0);
        };
        let Some(index) = at.checked_sub(playback.start_frame) else {
            return (0.0, 0.0);
        };
        playback
            .tracks
            .get(channel)
            .and_then(|track| track.get(index as usize))
            .copied()
            .unwrap_or((0.0, 0.0))
    }

    /// A Bounce menu action starts a bounce of the selected project: the
    /// recorder screen shows BOUNCE... while it runs.
    fn start_bounce(&mut self, real_time: bool) -> Result<(), Error> {
        if self.project.is_none() || self.bounce.is_some() {
            return Ok(());
        }
        let tracks = self.project_tracks()?;
        let frames = tracks.iter().map(Vec::len).max().unwrap_or(0);
        if real_time {
            self.start_playback()?;
        }
        self.bounce = Some(Bounce {
            real_time,
            started_ms: self.now_ms,
            frames,
        });
        let length = (frames as u64 / u64::from(self.file_rate)) as u32;
        self.machine.update_recorder(|recorder| {
            recorder.bouncing = true;
            recorder.elapsed_seconds = 0;
            recorder.progress_percent = 0;
            recorder.length_seconds = Some(length);
        })?;
        self.at(self.now_ms + BOUNCE_STEP_MS, Timed::BounceStep);
        Ok(())
    }

    /// A running bounce counts through the project, then writes the next
    /// MASTER file and shows Done.
    fn bounce_step(&mut self) -> Result<(), Error> {
        let Some(bounce) = &self.bounce else {
            return Ok(());
        };
        let elapsed = self.now_ms - bounce.started_ms;
        let length_ms = bounce.frames as u64 * 1000 / u64::from(self.file_rate);
        let (position_ms, done) = if bounce.real_time {
            (
                elapsed.min(length_ms),
                elapsed >= length_ms + BOUNCE_STEP_MS,
            )
        } else {
            (
                (elapsed * QUICK_BOUNCE_SPEED).min(length_ms),
                elapsed >= QUICK_BOUNCE_MS,
            )
        };
        if !done {
            let percent = if length_ms == 0 {
                100
            } else {
                (position_ms * 100 / length_ms) as u32
            };
            self.machine.update_recorder(|recorder| {
                recorder.elapsed_seconds = (position_ms / 1000) as u32;
                recorder.progress_percent = percent;
            })?;
            self.at(self.now_ms + BOUNCE_STEP_MS, Timed::BounceStep);
            return Ok(());
        }
        self.bounce = None;
        self.playback = None;
        self.write_bounce()?;
        self.bounce_mode = true;
        self.machine.update_recorder(|recorder| {
            recorder.bouncing = false;
            recorder.elapsed_seconds = 0;
            recorder.progress_percent = 0;
        })?;
        self.machine.notify(l6max::NotificationId::DONE)
    }

    /// Mix the selected project's tracks through the faders to its next
    /// MASTER file.
    fn write_bounce(&mut self) -> Result<(), Error> {
        let (Some(project), Some(card)) = (self.project.clone(), self.card.clone()) else {
            return Ok(());
        };
        let tracks = self.project_tracks()?;
        let faders = (0..l6max::MIXER_CHANNELS)
            .map(|channel| self.machine.fader_gain(channel))
            .collect::<Result<Vec<_>, _>>()?;
        let frames = tracks.iter().map(Vec::len).max().unwrap_or(0);
        let mut samples = Vec::with_capacity(frames * 2);
        for index in 0..frames {
            let sources: Vec<_> = tracks
                .iter()
                .map(|track| track.get(index).copied().unwrap_or((0.0, 0.0)))
                .collect();
            let (left, right) = crate::mix::bounce_frame(&sources, &faders);
            samples.extend([left, right]);
        }
        let mut volume = sd_image::open(&card).map_err(image_error)?;
        let number = latest_take(&mut volume, &project, "MASTER").map_or(1, |n| n + 1);
        let path = format!("RECORDER/{project}/MASTER_{number:02}.wav");
        volume
            .write(&path, &float_wav(2, &samples, self.file_rate))
            .map_err(image_error)?;
        volume.flush().map_err(image_error)
    }

    /// Write each track of a take.
    fn write_take(&mut self, take: &Take) -> Result<(), Error> {
        let card = self.card.clone().expect("a take has a card");
        let mut volume = sd_image::open(&card).map_err(image_error)?;
        for ((name, channels), samples) in TRACKS.into_iter().zip(&take.tracks) {
            let wav = float_wav(channels, samples, self.file_rate);
            // A take's MASTER follows any bounce already in the project.
            let number = if name == "MASTER" {
                latest_take(&mut volume, &take.project, name)
                    .map_or(take.number, |n| (n + 1).max(take.number))
            } else {
                take.number
            };
            let path = format!("RECORDER/{}/{name}_{number:02}.wav", take.project);
            volume.write(&path, &wav).map_err(image_error)?;
        }
        volume.flush().map_err(image_error)
    }
}

/// Store the files payloads wrote on the card image.
pub(crate) fn store_written_files(machine: &mut Machine, card: Option<&Path>) -> Result<(), Error> {
    let written = machine.take_written_files();
    if written.is_empty() {
        return Ok(());
    }
    let card = card.ok_or_else(|| Error::Unsupported {
        service: "writing files without a card image".into(),
        payload: "a payload".into(),
    })?;
    let mut volume = sd_image::open(card).map_err(image_error)?;
    for (path, bytes) in written {
        match bytes {
            Some(bytes) => volume.write(&path, &bytes).map_err(image_error)?,
            None if !volume.exists(&path) => volume.create_dir(&path).map_err(image_error)?,
            None => {}
        }
    }
    volume.flush().map_err(image_error)
}

pub(crate) fn image_error(error: std::io::Error) -> Error {
    Error::Image(format!("card image: {error}"))
}

/// The bytes the `PAD ` chunk holds, which puts the samples at 910.
const PAD_BYTES: u32 = 0x35a;

/// Route-0 event word 1: a press, then its release.
const EDGE_PRESS: u32 = 0;
const EDGE_RELEASE: u32 = 1;
const EDGE_HOLD: u32 = 2;

/// Panel buttons whose presses reach the UI task as route-0 events, observed
/// in QEMU, with their slot in a window's key table.
const ROUTE_EVENTS: [(&str, u32, Option<RecorderKey>); 30] = [
    ("sound-pad-1", l6max::UiEventId::SOUND_PAD_1.0, None),
    ("sound-pad-2", l6max::UiEventId::SOUND_PAD_1.0 + 1, None),
    ("sound-pad-3", l6max::UiEventId::SOUND_PAD_1.0 + 2, None),
    ("sound-pad-4", l6max::UiEventId::SOUND_PAD_1.0 + 3, None),
    ("tap-button", l6max::UiEventId::TAP.0, None),
    ("compressor", l6max::UiEventId::COMPRESSOR.0, None),
    ("ch5-mode", l6max::UiEventId::CH5_MODE.0, None),
    ("ch6-mode", l6max::UiEventId::CH5_MODE.0 + 1, None),
    ("ch7-mode", l6max::UiEventId::CH5_MODE.0 + 2, None),
    ("ch8-mode", l6max::UiEventId::CH5_MODE.0 + 3, None),
    (
        "master-submix-switch",
        l6max::UiEventId::MASTER_SUBMIX.0,
        None,
    ),
    ("input1-hi-z", l6max::UiEventId::INPUT1_HI_Z.0, None),
    ("input2-hi-z", l6max::UiEventId::INPUT2_HI_Z.0, None),
    ("input1-48v", l6max::UiEventId::INPUT1_48V.0, None),
    ("input3-48v", l6max::UiEventId::INPUT3_48V.0, None),
    ("ch5-pad-switch", l6max::UiEventId::CH5_PAD.0, None),
    ("ch6-pad-switch", l6max::UiEventId::CH5_PAD.0 + 1, None),
    ("ch7-pad-switch", l6max::UiEventId::CH5_PAD.0 + 2, None),
    ("ch8-pad-switch", l6max::UiEventId::CH5_PAD.0 + 3, None),
    ("scene-a", l6max::UiEventId::SCENE_A.0, None),
    ("scene-b", l6max::UiEventId::SCENE_A.0 + 1, None),
    ("scene-c", l6max::UiEventId::SCENE_A.0 + 2, None),
    ("scene-d", l6max::UiEventId::SCENE_A.0 + 3, None),
    (
        "rec-record",
        l6max::UiEventId::RECORD.0,
        Some(RecorderKey::Record),
    ),
    (
        "rec-play-stop",
        l6max::UiEventId::PLAY_STOP.0,
        Some(RecorderKey::PlayStop),
    ),
    (
        "rec-bounce",
        l6max::UiEventId::BOUNCE.0,
        Some(RecorderKey::Bounce),
    ),
    (
        "recorder-function-1",
        l6max::UiEventId::MENU.0,
        Some(RecorderKey::Menu),
    ),
    (
        "recorder-function-2",
        l6max::UiEventId::UP.0,
        Some(RecorderKey::Up),
    ),
    (
        "recorder-function-3",
        l6max::UiEventId::DOWN.0,
        Some(RecorderKey::Down),
    ),
    (
        "recorder-function-4",
        l6max::UiEventId::CONFIRM.0,
        Some(RecorderKey::Confirm),
    ),
];

/// The buttons that toggle a lamp and the audio path, and their lamps.
const TOGGLES: [(&str, usize); 9] = [
    ("input1-hi-z", l6max::FRONT_END_LEDS[0]),
    ("input2-hi-z", l6max::FRONT_END_LEDS[1]),
    ("input1-48v", l6max::FRONT_END_LEDS[2]),
    ("input3-48v", l6max::FRONT_END_LEDS[3]),
    ("ch5-mode", l6max::FRONT_END_LEDS[4]),
    ("ch6-mode", l6max::FRONT_END_LEDS[5]),
    ("ch7-mode", l6max::FRONT_END_LEDS[6]),
    ("ch8-mode", l6max::FRONT_END_LEDS[7]),
    ("compressor", l6max::COMPRESSOR_LED),
];

/// The channel mode buttons each switch a mixer setting too, as QEMU shows.
/// Whether the change is announced over MIDI is not observed.
const MODE_GLOBALS: [(&str, l6max::MixerGlobal); 4] = [
    ("ch5-mode", l6max::MixerGlobal::Ch5MonoX2),
    ("ch6-mode", l6max::MixerGlobal::Ch6MonoX2),
    ("ch7-mode", l6max::MixerGlobal::Usb12),
    ("ch8-mode", l6max::MixerGlobal::Usb34),
];

/// The latching switches, and whether turning one on posts a release edge.
const SWITCHES: [(&str, bool); 5] = [
    ("ch5-pad-switch", true),
    ("ch6-pad-switch", true),
    ("ch7-pad-switch", true),
    ("ch8-pad-switch", true),
    ("master-submix-switch", false),
];

/// The edge a control's press or release posts.
fn edge(control: &str, pressed: bool) -> u32 {
    let inverted = SWITCHES
        .iter()
        .any(|(name, inverted)| *name == control && *inverted);
    if pressed != inverted {
        EDGE_PRESS
    } else {
        EDGE_RELEASE
    }
}

/// Held through the factory check, these start factory mode.
const FACTORY_CHORD: [&str; 3] = ["sound-pad-1", "sound-pad-2", "sound-pad-3"];

fn route_event(control: &str) -> Option<u32> {
    ROUTE_EVENTS
        .iter()
        .find(|(name, ..)| *name == control)
        .map(|(_, event, _)| *event)
}

/// The number a take's files carry, as in `TRACK01_01.wav`.
/// Take numbers a project's files can have.
const MAX_TAKES: u32 = 99;
/// A bounce redraws its progress this often.
const BOUNCE_STEP_MS: u64 = 100;
/// A quick bounce counts through the project ten times faster than it
/// plays, and ends this long after it starts, as QEMU shows.
const QUICK_BOUNCE_SPEED: u64 = 10;
const QUICK_BOUNCE_MS: u64 = 1_200;

/// A 32-bit float WAV of `frames` silent frames at 48 kHz, laid out as the
/// recorder writes its tracks.
/// The highest take number of track file `name` in `project`, if any.
fn latest_take<D: sd_image::BlockDevice>(
    volume: &mut sd_image::Volume<D>,
    project: &str,
    name: &str,
) -> Option<u32> {
    (1..=MAX_TAKES)
        .rev()
        .find(|number| volume.exists(&format!("RECORDER/{project}/{name}_{number:02}.wav")))
}

/// A WAV's sample rate, from its format chunk.
pub(crate) fn wav_rate(bytes: &[u8]) -> Option<u32> {
    wav_format(bytes).map(|(_, rate)| rate)
}

/// A WAV's format tag and sample rate, from its format chunk.
pub(crate) fn wav_format(bytes: &[u8]) -> Option<(u16, u32)> {
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        if &bytes[at..at + 4] == b"fmt " {
            let format = u16::from_le_bytes(bytes.get(at + 8..at + 10)?.try_into().ok()?);
            return Some((
                format,
                u32::from_le_bytes(bytes.get(at + 12..at + 16)?.try_into().ok()?),
            ));
        }
        at += 8 + len + (len & 1);
    }
    None
}

/// The WAV format tag of 32-bit float samples.
pub(crate) const WAV_FLOAT: u16 = 3;

/// A recorder WAV's frames as stereo: a mono file feeds both sides. PCM of
/// 16, 24 or 32 bits and 32-bit float.
pub(crate) fn decode_wav(bytes: &[u8]) -> Result<Vec<(f32, f32)>, String> {
    let word = |at: usize| -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            bytes
                .get(at..at + 4)
                .ok_or("truncated WAV")?
                .try_into()
                .unwrap(),
        ))
    };
    let half = |at: usize| -> Result<u16, String> {
        Ok(u16::from_le_bytes(
            bytes
                .get(at..at + 2)
                .ok_or("truncated WAV")?
                .try_into()
                .unwrap(),
        ))
    };
    let mut at = 12;
    let mut format = None;
    while at + 8 <= bytes.len() {
        let len = word(at + 4)? as usize;
        let body = at + 8;
        match &bytes[at..at + 4] {
            b"fmt " => format = Some((half(body)?, half(body + 2)?, half(body + 14)?)),
            b"data" => {
                let (kind, channels, bits) = format.ok_or("WAV data before its format")?;
                let width = usize::from(bits / 8);
                let channels = usize::from(channels.max(1));
                let data = bytes
                    .get(body..body + len)
                    .unwrap_or(&bytes[body.min(bytes.len())..]);
                let sample = |chunk: &[u8]| -> f32 {
                    match (kind, bits) {
                        (3, 32) => f32::from_le_bytes(chunk.try_into().unwrap()),
                        (_, 16) => {
                            f32::from(i16::from_le_bytes(chunk.try_into().unwrap())) / 32768.0
                        }
                        (_, 24) => {
                            (i32::from_le_bytes([0, chunk[0], chunk[1], chunk[2]]) as f32)
                                / 2147483648.0
                        }
                        _ => i32::from_le_bytes(chunk.try_into().unwrap()) as f32 / 2147483648.0,
                    }
                };
                if ![16, 24, 32].contains(&bits) || (kind != 1 && kind != 3 && kind != 0xfffe) {
                    return Err(format!("unsupported WAV format {kind}, {bits} bits"));
                }
                return Ok(data
                    .chunks_exact(width * channels)
                    .map(|frame| {
                        let left = sample(&frame[..width]);
                        let right = if channels > 1 {
                            sample(&frame[width..2 * width])
                        } else {
                            left
                        };
                        (left, right)
                    })
                    .collect());
            }
            _ => {}
        }
        at = body + len + (len & 1);
    }
    Err("WAV has no data".into())
}

/// A take's WAV: interleaved 32-bit float `samples` after the recorder's
/// header and padding.
pub(crate) fn float_wav(channels: u16, samples: &[f32], rate: u32) -> Vec<u8> {
    let mut wav = silent_wav(
        channels,
        (samples.len() / usize::from(channels)) as u32,
        rate,
    );
    let start = wav.len() - samples.len() * 4;
    for (bytes, sample) in wav[start..].chunks_exact_mut(4).zip(samples) {
        bytes.copy_from_slice(&sample.to_le_bytes());
    }
    wav
}

/// A pad sample as the sampler writes it: a broadcast extension naming the
/// device and dating the file, then 32-bit float stereo.
fn pad_wav(samples: &[f32], (date, time): &(String, String), rate: u32) -> Vec<u8> {
    const BEXT_BYTES: usize = 858;
    let mut bext = vec![0u8; BEXT_BYTES];
    bext[256..256 + 10].copy_from_slice(b"ZOOM L6max");
    bext[320..330].copy_from_slice(date.as_bytes());
    bext[330..338].copy_from_slice(time.as_bytes());
    bext[346..348].copy_from_slice(&1u16.to_le_bytes());
    let block = 8u32;
    let data = (samples.len() * 4) as u32;
    let mut wav = Vec::with_capacity(BEXT_BYTES + data as usize + 64);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(4 + 8 + BEXT_BYTES as u32 + 24 + 8 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEbext");
    wav.extend_from_slice(&(BEXT_BYTES as u32).to_le_bytes());
    wav.extend_from_slice(&bext);
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&3u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * block).to_le_bytes());
    wav.extend_from_slice(&(block as u16).to_le_bytes());
    wav.extend_from_slice(&32u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

impl SampleTrace {
    /// Count one output frame, played at audio frame `at`; at the end of a
    /// window, the line QEMU logs for SAI1. The output takes two of the
    /// frame's TDM words.
    pub(crate) fn frame(
        &mut self,
        (left, right): (f32, f32),
        at: u64,
        rate: u32,
    ) -> Option<String> {
        for sample in [left, right] {
            let word = u32::from_le_bytes(
                crate::mix::capture_bytes((sample, 0.0))[..4]
                    .try_into()
                    .unwrap(),
            );
            if word != 0 {
                self.nonzero += 1;
                self.first.get_or_insert(word);
                self.last = word;
            }
        }
        self.frames += 1;
        if self.frames < SAMPLE_TRACE_WINDOW_FRAMES {
            return None;
        }
        let line = format!(
            "l6 audio TX samples sai=00384000 words={} nonzero={} underruns=0 first={:08x} last={:08x} at={}ms\n",
            self.frames * SAI1_WORDS_PER_FRAME,
            self.nonzero,
            self.first.unwrap_or(0),
            self.last,
            (at + 1) * 1000 / u64::from(rate),
        );
        *self = Self::default();
        Some(line)
    }
}

pub(crate) fn silent_wav(channels: u16, frames: u32, rate: u32) -> Vec<u8> {
    let block = 4 * u32::from(channels);
    let data = frames * block;
    let mut wav = Vec::with_capacity((data + 910) as usize);
    let mut put = |bytes: &[u8]| wav.extend_from_slice(bytes);
    put(b"RIFF");
    put(&(4 + 24 + 8 + PAD_BYTES + 8 + data).to_le_bytes());
    put(b"WAVEfmt ");
    put(&16u32.to_le_bytes());
    put(&3u16.to_le_bytes());
    put(&channels.to_le_bytes());
    put(&rate.to_le_bytes());
    put(&(rate * block).to_le_bytes());
    put(&(block as u16).to_le_bytes());
    put(&32u16.to_le_bytes());
    put(b"PAD ");
    put(&PAD_BYTES.to_le_bytes());
    wav.resize(wav.len() + PAD_BYTES as usize, 0);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.resize(wav.len() + data as usize, 0);
    wav
}

/// The DSP processes blocks on a grid of whole blocks of audio clock frames.
/// The audio input starts playing on that grid too, so every capture of the
/// same input sits at the same phase within its blocks.
pub(crate) fn block_start(frames: u64) -> u64 {
    frames - frames % crate::audio_input::BLOCK_FRAMES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_match_the_recorders_layout() {
        // A 4.7 s mono take as the recorder wrote it in QEMU.
        let mono = silent_wav(1, 227_392, STOCK_RATE);
        assert_eq!(mono.len(), 910_478);
        assert_eq!(&mono[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(mono[4..8].try_into().unwrap()), 910_470);
        assert_eq!(&mono[36..44], b"PAD \x5a\x03\0\0");
        assert_eq!(&mono[902..906], b"data");
        assert_eq!(silent_wav(2, 10, STOCK_RATE).len(), 910 + 80);
    }
}

impl crate::hardware::Hardware for Device {
    fn model(&self) -> l6fw::Model {
        l6fw::Model::L6max
    }
    fn machine(&mut self) -> &mut Machine {
        Device::machine(self)
    }
    fn now_ms(&self) -> u64 {
        Device::now_ms(self)
    }
    fn advance(&mut self, ms: u64, input: &AudioInput) -> Result<Vec<Output>, Error> {
        Device::advance(self, ms, input)
    }
    fn audio_rate(&self) -> u32 {
        Device::audio_rate(self)
    }
    fn powered_off(&self) -> bool {
        Device::powered_off(self)
    }
    fn reset(&mut self) -> Result<Carried, Error> {
        Device::reset(self)
    }
    fn control_name(&self, target: u32) -> Option<&'static str> {
        l6max_host::controls::CONTROLS
            .iter()
            .find(|control| control.id == target)
            .map(|control| control.name)
    }
    fn press(&mut self, control: &str) -> Result<(), Error> {
        Device::press(self, control)
    }
    fn release(&mut self, control: &str) -> Result<(), Error> {
        Device::release(self, control)
    }
    fn turn(&mut self, channel: usize, steps: i32) -> Result<(), Error> {
        // A positive host step turns the encoder toward lower values.
        Device::turn(self, channel, -steps)
    }
    fn set_knob(&mut self, knob: usize, value: u16) {
        Device::set_knob(self, knob, value)
    }
    fn key_report(&mut self, target: u32, pressed: bool) -> Vec<String> {
        if let Some((word, bit)) = l6max::panel_key_held_bit(target) {
            let address = l6max::panel_key_state + word * 4;
            let mut guest = self.machine.guest();
            if let Ok(value) = guest.u32(address) {
                let value = if pressed {
                    value | 1 << bit
                } else {
                    value & !(1 << bit)
                };
                let _ = guest.set_u32(address, value);
            }
        }
        let Some((row, column)) = l6max::panel_key_position(target) else {
            return Vec::new();
        };
        let status = if pressed {
            l6max::PanelStatus::KeyPress as u8
        } else {
            l6max::PanelStatus::KeyRelease as u8
        };
        panel_uart(&[status, column, row])
    }
    fn detent_report(&self, channel: usize, lower: bool) -> Vec<String> {
        // A positive host step turns the encoder toward lower values.
        let direction = if lower {
            l6max::EncoderDirection::Positive as u8
        } else {
            l6max::EncoderDirection::Negative as u8
        };
        panel_uart(&[
            (l6max::PanelStatus::Encoder as u8),
            channel as u8,
            direction,
        ])
    }
    fn midi_from_usb(&mut self, cable: u32, bytes: &[u8]) -> Result<(), Error> {
        Device::midi_from_usb(self, cable, bytes)
    }
    fn midi_from_din(&mut self, bytes: &[u8]) -> Result<(), Error> {
        Device::midi_from_din(self, bytes)
    }
    fn take_usb_midi(&mut self, most: usize) -> Vec<[u8; 4]> {
        Device::take_usb_midi(self, most)
    }
    fn take_din_midi(&mut self) -> Vec<u8> {
        Device::take_din_midi(self)
    }
    fn usb_running(&self) -> bool {
        Device::usb_running(self)
    }
    fn usb_card_reader(&self) -> Option<&Path> {
        Device::usb_card_reader(self)
    }
    fn usb_stereo_mix(&self) -> bool {
        Device::usb_stereo_mix(self)
    }
    fn usb_reset(&mut self) {
        Device::usb_reset(self)
    }
    fn usb_host_connected(&mut self) -> Result<(), Error> {
        Device::usb_host_connected(self)
    }
    fn usb_set_interface(&mut self, interface: u8, alternate: u8) {
        Device::usb_set_interface(self, interface, alternate)
    }
    fn usb_clock_range(&mut self) -> Result<Vec<u8>, Error> {
        Device::usb_clock_range(self)
    }
    fn usb_clock_current(&mut self) -> Result<u32, Error> {
        Device::usb_clock_current(self)
    }
    fn usb_clock_select(&mut self, hz: u32) -> Result<bool, Error> {
        Device::usb_clock_select(self, hz)
    }
    fn usb_burst(&mut self, sequence: u32, endpoints: u32, data: &[u8]) -> Result<(), i32> {
        Device::usb_burst(self, sequence, endpoints, data)
    }
    fn eject_card(&mut self) -> Result<(), Error> {
        Device::eject_card(self)
    }
    fn insert_card(&mut self, path: &Path) -> Result<(), Error> {
        Device::insert_card(self, path)
    }
    fn persist_in(&mut self, directory: PathBuf) {
        Device::persist_in(self, directory)
    }
    fn capture_to(&mut self, path: &Path) -> Result<(), Error> {
        Device::capture_to(self, path)
    }
    fn trace_samples(&mut self) {
        Device::trace_samples(self)
    }
}

/// The trace lines of three bytes the panel MCU sends MAIN on its UART, as
/// QEMU logs them.
pub(crate) fn panel_uart(bytes: &[u8]) -> Vec<String> {
    bytes
        .iter()
        .map(|byte| format!("l6 panel USART1 TX {byte:02x}\n"))
        .collect()
}
