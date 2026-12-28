//! The L6 over time: six channel strips with their rings and buttons, no
//! screen. Every behavior here is modeled from what the device shows under
//! QEMU, not from firmware code.
use crate::audio_input::AudioInput;
use crate::device::{Carried, Output};
use crate::hardware::Hardware;
use crate::{Error, Machine};
use firmware_api::l6;
use l6max_host::indicators::{
    L6_BUTTON_PINS, L6_EFFECT_PINS, L6_MASTER_METER_PINS, L6_MODE_PINS, L6_PLAY_PIN, L6_RECORD_PIN,
    L6_SCENE_PINS, L6_SOUND_PAD_PINS, RING_PINS,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::l6_mixer::{self, CHANNELS, GROUPS, Mixer};

const SCENES: usize = 3;
/// The knobs where the panel starts them.
const KNOB_START: u16 = 512;
/// The SOUND PAD knob's place among the knobs.
const SOUND_PAD_KNOB: usize = 0;
const PAD_FOLDERS: [&str; 4] = [
    "SOUND_PAD/PAD1",
    "SOUND_PAD/PAD2",
    "SOUND_PAD/PAD3",
    "SOUND_PAD/PAD4",
];
/// The WAV format tag for 32-bit float, and where the stock pad check loads
/// the rate it requires for PCM and for float.
const WAV_FLOAT: u16 = 3;
const PAD_OPEN_PCM_RATE: u32 = 0xe0;
const PAD_OPEN_FLOAT_RATE: u32 = 0x128;
/// Where the track scanner holds a track's sample rate in r0, which hooks
/// placed there may clear to reject the track.
const SCAN_RATE_OFFSET: u32 = 0xd6;
/// A playing pad's lamp blinks this long lit, then dark.
const PAD_BLINK_HALF_MS: u64 = 256;
/// A lit MASTER meter segment's PWM level.
const METER_LEVEL: u8 = 45;
/// Frames the audio path mixes at a time.
const BLOCK_FRAMES: usize = 64;
/// The buttons that put USB 1-2 and USB 3-4 in CH 5's and CH 6's place.
const USB_1_2_BUTTON: usize = 2;
const USB_3_4_BUTTON: usize = 3;
const USB_1_2_CHANNEL: usize = 4;
const USB_3_4_CHANNEL: usize = 5;
/// The MASTER knob's place among the knobs.
const MASTER_KNOB: usize = 2;

/// The tracks of an L6 take, and their channels, in the order the recorder
/// writes them.
const TRACKS: [(&str, u16); 7] = [
    ("TRACK01.WAV", 1),
    ("TRACK02.WAV", 1),
    ("TRACK03_ST.WAV", 2),
    ("TRACK04_ST.WAV", 2),
    ("TRACK05_ST.WAV", 2),
    ("TRACK06_ST.WAV", 2),
    ("MASTER.WAV", 2),
];

/// What the recorder does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Transport {
    Stopped,
    /// A take records into this project since this guest time.
    Recording {
        project: String,
        started_ms: u64,
    },
    /// The take has stopped; its files are finished as the recorder
    /// settles.
    Finishing {
        project: String,
        frames: u32,
    },
    /// Playback has been asked for, then runs.
    Starting,
    Playing,
    /// Sound pad `pad` samples the mix into a file named for its start.
    Sampling {
        pad: usize,
        name: String,
        started_ms: u64,
    },
    /// The sample has stopped; its file is finished as the recorder
    /// settles.
    SampleFinishing {
        pad: usize,
        name: String,
        frames: u32,
    },
}

const PADS: [&str; 4] = ["sound-pad-1", "sound-pad-2", "sound-pad-3", "sound-pad-4"];

/// The ring pattern each group shows, by the L6max setting that shows it
/// the same way: QEMU's L6 rings match the L6max patterns value for value.
const GROUP_SETTINGS: [firmware_api::l6max::MixerSetting; GROUPS] = {
    use firmware_api::l6max::MixerSetting::*;
    [High, Freq, Mid, Low, Aux1, Aux2, Efx, Pan, Level]
};
/// The mixer's latched buttons, in `l6_mixer::BUTTONS` order; PHANTOM's
/// lamp follows theirs.
const BUTTONS: [&str; l6_mixer::BUTTONS] = [
    "ch3-mono",
    "ch4-mono",
    "ch5-usb-1-2",
    "ch6-usb-3-4",
    "comp-master",
];
const PHANTOM: &str = "phantom-48v";
/// The USB 1-2 and 3-4 buttons, whose lamps blink while on.
const BLINKING_BUTTONS: [usize; 2] = [2, 3];
const MODES: [&str; GROUPS] = [
    "mode.eq-high",
    "mode.freq",
    "mode.mid",
    "mode.low",
    "mode.aux1",
    "mode.aux2",
    "mode.efx",
    "mode.pan",
    "mode.level",
];
const SCENE_CONTROLS: [&str; SCENES] = ["scene-a", "scene-b", "scene-c"];
/// Every L6 control, by the names the host's control table gives them.
const CONTROL_NAMES: [&str; 33] = [
    "channel.1.mute",
    "channel.2.mute",
    "channel.3.mute",
    "channel.4.mute",
    "channel.5.mute",
    "channel.6.mute",
    "mode.eq-high",
    "mode.freq",
    "mode.mid",
    "mode.low",
    "mode.aux1",
    "mode.aux2",
    "mode.efx",
    "mode.pan",
    "mode.level",
    "scene-a",
    "scene-b",
    "scene-c",
    "phantom-48v",
    "ch3-mono",
    "ch4-mono",
    "ch5-usb-1-2",
    "ch6-usb-3-4",
    "comp-master",
    "efx-type",
    "play",
    "rec-record",
    "tap",
    "sound-pad-1",
    "sound-pad-2",
    "sound-pad-3",
    "sound-pad-4",
    "power",
];

/// The PWM level a fully lit lamp shows: QEMU reads 64 to 68 for a full
/// L6 lamp, 65 on rings and most buttons.
const FULL_LEVEL: u8 = 65;
/// How long an encoder takes per detent, as on the L6max.
const DETENT_MS: u64 = 40;
/// How long the recorder's card work takes after a press: finishing a take
/// or a pad sample after STOP, and opening the take after PLAY. These are
/// not firmware constants. In QEMU they are as long as the recorder's card
/// writes and reads take there, which vary from run to run: two identical
/// runs finished a take 0.69 s and 1.01 s after STOP. Across takes `rec_mode`
/// returned to 0 0.7 to 1.3 s after STOP and became `RecMode::PLAYING` 0.64
/// to 0.84 s after PLAY. The model takes the quick end of each range.
const TAKE_FINISH_MS: u64 = 700;
const PLAYBACK_START_MS: u64 = 650;
const STOCK_RATE: u32 = 48_000;

fn mixer_ring(mixer: &Mixer, mode: usize, channel: usize) -> crate::mixer::Ring {
    crate::mixer::ring(GROUP_SETTINGS[mode], mixer.values[channel][mode])
}

/// Steps of startup and the timed panel behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Timed {
    /// MAIN first reads the power switch's input.
    PowerInput,
    /// The power switch went down at this time; held this long, it powers
    /// the L6 off.
    PowerHeld(u64),
    Chase(usize),
    AllLit,
    Fade(u8),
    Dark,
    /// The mixer shows on the panel.
    Ready,
    ModeLamp,
    /// An encoder completes its next detent.
    Detent(usize),
    /// A scene key has been held long enough to save, if it still is.
    SceneHeld(usize, u64),
    /// The recorder has finished a take, or started playback.
    RecorderSettled,
}

/// What the rings show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rings {
    Dark,
    /// The startup chaser's one segment.
    Chase(usize),
    /// Every segment at a PWM level.
    All(u8),
    Mixer,
}

pub struct L6Device {
    machine: Machine,
    now_ms: u64,
    timeline: BTreeMap<u64, Vec<Timed>>,
    rings: Rings,
    mode_lamp: bool,
    reported: Option<[[u8; 24]; 8]>,
    reports: Vec<Output>,
    detents: [i32; CHANNELS],
    card: Option<PathBuf>,
    state_dir: Option<PathBuf>,
    knobs: [u16; 5],
    held: BTreeSet<String>,
    /// Saved scenes, and the scene last saved or recalled.
    scenes: [Option<Mixer>; SCENES],
    scene: Option<usize>,
    /// The current scene differs from the mixer.
    scene_edited: bool,
    /// When each blinking button was last turned on.
    blink_from: [u64; l6_mixer::BUTTONS],
    /// The scene key down, and when it went down.
    scene_down: Option<(usize, u64)>,
    /// Whether each encoder's next detent starts a burst.
    burst_start: [bool; CHANNELS],
    transport: Transport,
    /// When the power switch went down, while it is held.
    power_down: Option<u64>,
    /// Powered off; whether the host has been told.
    power_off: Option<bool>,
    /// A sound pad was pressed while RECORD was held, which then starts no
    /// take.
    record_chorded: bool,
    /// The audio frame the next block starts at.
    dsp_frames: u64,
    capture: Option<std::io::BufWriter<std::fs::File>>,
    sample_trace: Option<crate::device::SampleTrace>,
    /// The take's tracks so far, in `TRACKS` order, interleaved.
    take_tracks: Option<Vec<Vec<f32>>>,
    /// The project PLAY plays: the newest on the card, or the last take.
    project: Option<String>,
    /// The playing project's MASTER.WAV, and the audio frame it started at.
    playback: Option<(Vec<(f32, f32)>, u64)>,
    /// The sampled pad's interleaved stereo samples so far.
    pad_samples: Option<Vec<f32>>,
    pads: crate::sound_pad::Pads,
    /// When each pad last started playing, for its lamp's blink.
    pad_started: [u64; 4],
    meter: crate::meter::Meter,
}

impl L6Device {
    pub fn start(machine: Machine, card: Option<PathBuf>) -> Result<Self, Error> {
        Self::start_at(machine, card, 0)
    }

    fn start_at(mut machine: Machine, card: Option<PathBuf>, origin: u64) -> Result<Self, Error> {
        machine.set_now(origin);
        // Startup loads the settings into RAM, the live mixer with them.
        let payload = machine.state().persistent.settings.payload().to_vec();
        machine.guest().write(l6::settings_image, &payload)?;
        machine.state_mut().l6 = l6_mixer::Panel::default();
        machine.boot()?;
        machine.state_mut().card_image = card.clone();
        let status = if card.is_some() {
            l6::SdStatus::MOUNTED.0
        } else {
            l6::SdStatus::UNAVAILABLE.0
        };
        machine.guest().write(l6::sd_mount_status, &[status])?;
        let mut timeline: BTreeMap<u64, Vec<Timed>> = BTreeMap::new();
        let mut at = |ms: u64, step: Timed| timeline.entry(origin + ms).or_default().push(step);
        at(0, Timed::PowerInput);
        let steps =
            (l6::STARTUP_ALL_LIT_MS - l6::STARTUP_CHASE_START_MS) / l6::STARTUP_CHASE_STEP_MS;
        for step in 0..steps {
            at(
                l6::STARTUP_CHASE_START_MS + step * l6::STARTUP_CHASE_STEP_MS,
                Timed::Chase(step as usize),
            );
        }
        at(l6::STARTUP_ALL_LIT_MS, Timed::AllLit);
        for (ms, level) in l6::STARTUP_FADE {
            at(ms, Timed::Fade(level));
        }
        at(l6::STARTUP_DARK_MS, Timed::Dark);
        at(l6::STARTUP_READY_MS, Timed::Ready);
        at(l6::STARTUP_MODE_LAMP_MS, Timed::ModeLamp);
        Self {
            machine,
            now_ms: origin,
            timeline,
            rings: Rings::Dark,
            mode_lamp: false,
            reported: None,
            reports: Vec::new(),
            detents: [0; CHANNELS],
            card,
            state_dir: None,
            knobs: [512; 5],
            held: BTreeSet::new(),
            scenes: Default::default(),
            scene: None,
            scene_edited: false,
            blink_from: [0; l6_mixer::BUTTONS],
            scene_down: None,
            burst_start: [true; CHANNELS],
            transport: Transport::Stopped,
            power_down: None,
            power_off: None,
            record_chorded: false,
            dsp_frames: 0,
            capture: None,
            sample_trace: None,
            take_tracks: None,
            project: None,
            playback: None,
            pad_samples: None,
            pads: crate::sound_pad::Pads::with_knobs(KNOB_START, KNOB_START),
            pad_started: [0; 4],
            meter: crate::meter::Meter::default(),
        }
        .with_card_pads()
    }

    pub fn resume(machine: Machine, carried: Carried, origin: u64) -> Result<Self, Error> {
        let mut device = Self::start_at(machine, carried.card, origin)?;
        device.state_dir = carried.state_dir;
        device.knobs = carried.knobs;
        device.capture = carried.capture;
        device.sample_trace = carried.sample_trace;
        Ok(device)
    }

    /// Startup readies the card's sound pads: the firmware makes their
    /// folders and settings file on a card without them, then loads the
    /// assignments.
    fn with_card_pads(mut self) -> Result<Self, Error> {
        self.load_card_pads()?;
        Ok(self)
    }

    fn load_card_pads(&mut self) -> Result<(), Error> {
        let Some(card) = self.card.clone() else {
            return Ok(());
        };
        let path = sd_image::pad_settings::settings_path(l6fw::Model::L6);
        let mut volume = sd_image::open(&card).map_err(crate::device::image_error)?;
        for directory in
            std::iter::once("SOUND_PAD".to_string()).chain(PAD_FOLDERS.map(String::from))
        {
            if !volume.exists(&directory) {
                volume
                    .create_dir(&directory)
                    .map_err(crate::device::image_error)?;
            }
            self.machine.add_card_directory(&directory);
        }
        let data = match volume.read(path) {
            Ok(data) => data,
            Err(_) => {
                let data = sd_image::pad_settings::firmware_default(l6fw::Model::L6);
                volume
                    .write(path, &data)
                    .map_err(crate::device::image_error)?;
                data
            }
        };
        volume.flush().map_err(crate::device::image_error)?;
        // The recorder selects the newest project in its folder.
        self.project = volume
            .entries("RECORDER")
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| entry.directory && !entry.name.starts_with('.'))
            .map(|entry| entry.name)
            .max();
        self.pads = crate::sound_pad::Pads::load(&data)?;
        self.pads
            .set_knobs(self.knobs[SOUND_PAD_KNOB], self.knobs[MASTER_KNOB]);
        let slots = sd_image::pad_settings::slots(&data).map_err(Error::Image)?;
        for (pad, slot) in slots.iter().enumerate() {
            self.publish_pad(pad, slot)?;
        }
        Ok(())
    }

    /// Pad `pad`'s assignment as the Editor reads it, and pad 1's as the
    /// firmware keeps it: its path and play mode.
    fn publish_pad(
        &mut self,
        pad: usize,
        slot: &sd_image::pad_settings::Slot,
    ) -> Result<(), Error> {
        self.machine.state_mut().l6_pad_paths[pad] =
            slot.file.as_ref().map(|file| file.replace('/', "\\"));
        if pad != 0 {
            return Ok(());
        }
        let path: Vec<u8> = match &slot.file {
            Some(file) => format!("A:\\{}", file.replace('/', "\\")),
            None => "NO ASSIGN".into(),
        }
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
        let mut guest = self.machine.guest();
        guest.write(l6::sound_pad1_path, &path)?;
        guest.write(l6::sound_pad1_play_mode, &[slot.mode])
    }

    fn at(&mut self, ms: u64, step: Timed) {
        self.timeline.entry(ms).or_default().push(step);
    }

    fn ready(&self) -> bool {
        self.rings == Rings::Mixer
    }

    fn mixer(&mut self) -> Result<Mixer, Error> {
        Mixer::read(&self.machine.guest())
    }

    fn panel(&mut self) -> &mut l6_mixer::Panel {
        &mut self.machine.state_mut().l6
    }

    fn run(&mut self, step: Timed) -> Result<(), Error> {
        match step {
            Timed::PowerInput => self.power_input(false),
            Timed::PowerHeld(down) => {
                if self.power_down == Some(down) {
                    self.timeline.clear();
                    self.power_off = Some(false);
                    if let Some(directory) = &self.state_dir {
                        self.machine.save_persistent(directory)?;
                    }
                }
            }
            Timed::Chase(step) => self.rings = Rings::Chase(step),
            Timed::AllLit => self.rings = Rings::All(FULL_LEVEL),
            Timed::Fade(level) => self.rings = Rings::All(level),
            Timed::Dark => self.rings = Rings::Dark,
            Timed::Ready => self.rings = Rings::Mixer,
            Timed::ModeLamp => self.mode_lamp = true,
            Timed::Detent(channel) => self.detent(channel)?,
            Timed::RecorderSettled => self.recorder_settled()?,
            Timed::SceneHeld(scene, down) => {
                if self.held.contains(SCENE_CONTROLS[scene])
                    && self.scene_down == Some((scene, down))
                {
                    self.scene_down = None;
                    self.save_scene(scene)?;
                }
            }
        }
        Ok(())
    }

    /// One detent of `channel`'s encoder, as its burst continues.
    fn detent(&mut self, channel: usize) -> Result<(), Error> {
        let remaining = self.detents[channel];
        if remaining == 0 {
            return Ok(());
        }
        let direction = remaining.signum();
        self.detents[channel] -= direction;
        self.reports.push(Output::Detent {
            channel,
            lower: direction < 0,
        });
        if self.ready() {
            let mode = self.machine.state().l6.mode;
            let value = self.mixer()?.values[channel][mode];
            // The first detent of a burst moves by one, the rest faster.
            let step = if self.burst_start[channel] {
                l6::MIXER_ENCODER_FIRST_STEP
            } else {
                l6::MIXER_ENCODER_FAST_STEP
            };
            let next = (i32::from(value) + i32::from(step) * direction).clamp(0, 127) as u8;
            if next != value {
                l6_mixer::set_value(&mut self.machine.guest(), channel, mode, next)?;
                self.mixer_edited();
                self.send_mapped(channel as u32, mode as u32, next)?;
            }
            self.burst_start[channel] = false;
        }
        if self.detents[channel] != 0 {
            self.at(self.now_ms + DETENT_MS, Timed::Detent(channel));
        } else {
            self.burst_start[channel] = true;
        }
        Ok(())
    }

    /// Announce a mixer change through the stock mapped sender.
    fn send_mapped(&mut self, channel: u32, group: u32, value: u8) -> Result<(), Error> {
        self.machine
            .call_site("midi_send_mapped_cc", &[channel, group, u32::from(value)])
            .map(|_| ())
    }

    /// Send a message on the MIDI OUT jack and the Mixer Control cable, as
    /// the mapped sender does.
    fn send_message(&mut self, message: &[u8]) -> Result<(), Error> {
        let length = message.len() as u32;
        self.machine.stock(|call| {
            call.with_bytes(message, |call, data| {
                call.site("din_midi_queue_send", &[data, length, l6::MIDI_ROUTE_MIXER])?;
                call.site("midi_send", &[data, length, l6::MIDI_CABLE_MIXER])
            })
            .map(|_| ())
        })
    }

    fn mixer_edited(&mut self) {
        if self.scene.is_some() {
            self.scene_edited = true;
        }
    }

    fn save_scene(&mut self, scene: usize) -> Result<(), Error> {
        self.scenes[scene] = Some(self.mixer()?);
        self.scene = Some(scene);
        self.scene_edited = false;
        self.program_change(scene)
    }

    fn recall_scene(&mut self, scene: usize) -> Result<(), Error> {
        let Some(saved) = self.scenes[scene].clone() else {
            return Ok(());
        };
        saved.write(&mut self.machine.guest())?;
        self.scene = Some(scene);
        self.scene_edited = false;
        self.program_change(scene)
    }

    fn program_change(&mut self, scene: usize) -> Result<(), Error> {
        let channel = l6_mixer::midi_channel(&self.machine.guest())?;
        self.send_message(&[l6::SCENE_PROGRAM_CHANGE | channel, scene as u8])
    }

    /// Mix each audio block due by now: the main mix to the capture, the
    /// sample trace, a take and a pad being sampled.
    fn audio_blocks(&mut self, input: &AudioInput) -> Result<(), Error> {
        use std::io::Write;
        const FRAMES: u64 = BLOCK_FRAMES as u64;
        let rate = self.audio_rate();
        let now = (self.now_ms * u64::from(rate) / 1000).min(input.clock_frames());
        let due =
            (now.saturating_sub(self.dsp_frames) / FRAMES).min(crate::device::MAX_CATCH_UP_BLOCKS);
        if due == 0 {
            return Ok(());
        }
        let mixer = self.mixer()?;
        let gains = crate::l6_audio::gains(&mixer);
        let master = crate::mix::master_gain(self.knobs[MASTER_KNOB]);
        // USB 1-2 and USB 3-4 take CH 5's and CH 6's place.
        let usb_routes = [mixer.buttons[USB_1_2_BUTTON], mixer.buttons[USB_3_4_BUTTON]];
        let (playback_open, capture_open) = {
            let usb = self.machine.usb_audio();
            (usb.playback_open(), usb.capture_open())
        };
        let start = self.dsp_frames.max(crate::device::block_start(
            now.saturating_sub(crate::device::MAX_CATCH_UP_BLOCKS * FRAMES),
        ));
        let recording = matches!(self.transport, Transport::Recording { .. });
        let sampling = matches!(self.transport, Transport::Sampling { .. });
        for block in 0..due {
            // Microframes before the block's end reach the USB path first.
            let block_at = start + block * FRAMES;
            self.run_usb_bursts((block_at + FRAMES) * 1_000_000 / u64::from(rate))?;
            let usb_playback = if playback_open {
                self.machine.usb_playback_block()?
            } else {
                Vec::new()
            };
            let mut usb_capture = Vec::new();
            let mut peaks = [0.0f32; 2];
            for frame in 0..BLOCK_FRAMES {
                let at = block_at + frame as u64;
                let back = input.clock_frames().saturating_sub(at);
                let usb = usb_playback.get(frame);
                let sources: [(f32, f32); CHANNELS] =
                    std::array::from_fn(|channel| match (channel, usb) {
                        (USB_1_2_CHANNEL, Some(lanes)) if usb_routes[0] => (lanes[0], lanes[1]),
                        (USB_3_4_CHANNEL, Some(lanes)) if usb_routes[1] => (lanes[2], lanes[3]),
                        (USB_1_2_CHANNEL, None) if usb_routes[0] => (0.0, 0.0),
                        (USB_3_4_CHANNEL, None) if usb_routes[1] => (0.0, 0.0),
                        _ => input.frame(channel, back),
                    });
                let pads = self.pads.frame();
                let (track_left, track_right) = self.playback_frame(at);
                let after = (pads.0 + track_left, pads.1 + track_right);
                let mixed = crate::l6_audio::frame(&sources, &gains, master, after);
                peaks = [peaks[0].max(mixed.0.abs()), peaks[1].max(mixed.1.abs())];
                if recording && let Some(tracks) = &mut self.take_tracks {
                    crate::l6_audio::record(&sources, mixed, tracks);
                }
                if capture_open {
                    usb_capture.push(crate::l6_audio::capture_lanes(&sources, mixed));
                }
                if sampling && let Some(samples) = &mut self.pad_samples {
                    samples.extend([mixed.0, mixed.1]);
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

    /// Transfer the USB microframes due by `until_us`.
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

    /// RECORD: start a take in a new project, or stop the one recording.
    fn record(&mut self) -> Result<(), Error> {
        match self.transport.clone() {
            Transport::Stopped => {}
            Transport::Recording {
                project,
                started_ms,
            } => return self.stop_take(&project, started_ms),
            _ => return Ok(()),
        }
        let Some(card) = self.card.clone() else {
            return Ok(());
        };
        let project = self.clock_name();
        let mut volume = sd_image::open(&card).map_err(crate::device::image_error)?;
        for directory in ["RECORDER".to_string(), format!("RECORDER/{project}")] {
            if !volume.exists(&directory) {
                volume
                    .create_dir(&directory)
                    .map_err(crate::device::image_error)?;
            }
            self.machine.add_card_directory(&directory);
        }
        volume.flush().map_err(crate::device::image_error)?;
        let folder: Vec<u8> = format!("A:\\RECORDER\\{project}")
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut guest = self.machine.guest();
        guest.write(l6::recording_date_directory, &folder)?;
        guest.set_u32(l6::rec_mode, l6::RecMode::RECORDING.0)?;
        guest.write(l6::rec_record_lamp, &l6::Lamp::ON.0.to_le_bytes())?;
        self.machine.call_site("rec_start_callback", &[])?;
        self.take_tracks = Some(vec![Vec::new(); TRACKS.len()]);
        self.transport = Transport::Recording {
            project,
            started_ms: self.now_ms,
        };
        Ok(())
    }

    /// The take stops: its lamp goes out at once, and its files are
    /// written as the recorder settles.
    fn stop_take(&mut self, project: &str, started_ms: u64) -> Result<(), Error> {
        self.machine
            .guest()
            .write(l6::rec_record_lamp, &0u16.to_le_bytes())?;
        self.machine.guest().set_u32(l6::rec_play_ctl_word, 1)?;
        let frames = ((self.now_ms - started_ms) * u64::from(self.audio_rate()) / 1000) as u32;
        self.machine.call_site("rec_stop_callback", &[0])?;
        self.transport = Transport::Finishing {
            project: project.to_owned(),
            frames,
        };
        self.at(self.now_ms + TAKE_FINISH_MS, Timed::RecorderSettled);
        Ok(())
    }

    fn write_take(&mut self, project: &str, frames: u32) -> Result<(), Error> {
        let Some(card) = self.card.clone() else {
            return Ok(());
        };
        let tracks = self.take_tracks.take();
        self.project = Some(project.to_owned());
        let mut volume = sd_image::open(&card).map_err(crate::device::image_error)?;
        for (index, (name, channels)) in TRACKS.into_iter().enumerate() {
            let wav = match &tracks {
                Some(tracks) if !tracks[index].is_empty() => {
                    crate::device::float_wav(channels, &tracks[index], self.audio_rate())
                }
                _ => crate::device::silent_wav(channels, frames, self.audio_rate()),
            };
            volume
                .write(&format!("RECORDER/{project}/{name}"), &wav)
                .map_err(crate::device::image_error)?;
        }
        volume.flush().map_err(crate::device::image_error)
    }

    /// PLAY/STOP: play the recorder, or stop it.
    fn play_stop(&mut self) -> Result<(), Error> {
        let lamp = match self.transport {
            Transport::Stopped => {
                self.transport = Transport::Starting;
                self.machine.renew_card_semaphore()?;
                self.machine.guest().set_u32(l6::rec_play_ctl_word, 1)?;
                self.at(self.now_ms + PLAYBACK_START_MS, Timed::RecorderSettled);
                l6::Lamp::ON.0
            }
            Transport::Starting | Transport::Playing => {
                self.transport = Transport::Stopped;
                self.playback = None;
                let mut guest = self.machine.guest();
                guest.set_u32(l6::rec_mode, l6::RecMode::STOPPED.0)?;
                guest.set_u32(l6::rec_play_ctl_word, 0)?;
                0
            }
            _ => return Ok(()),
        };
        self.machine
            .guest()
            .write(l6::rec_playstop_lamp, &lamp.to_le_bytes())
    }

    /// A sound pad: chorded with RECORD it starts sampling, and it stops
    /// its own sampling.
    fn press_pad(&mut self, pad: usize) -> Result<(), Error> {
        match self.transport.clone() {
            Transport::Stopped if self.held.contains("rec-record") && self.card.is_some() => {
                self.record_chorded = true;
                let name = self.clock_name();
                let mut guest = self.machine.guest();
                guest.write(l6::rec_state, &[pad as u8])?;
                guest.set_u32(l6::rec_mode, l6::RecMode::RECORDING.0)?;
                let pulsing = l6::Lamp::PULSING.0.to_le_bytes();
                guest.write(l6::rec_record_lamp, &pulsing)?;
                guest.write(l6::sound_pad_lamps + 2 * pad as u32, &pulsing)?;
                self.machine.call_site("rec_start_callback", &[])?;
                self.pad_samples = Some(Vec::new());
                self.transport = Transport::Sampling {
                    pad,
                    name,
                    started_ms: self.now_ms,
                };
            }
            Transport::Sampling {
                pad: sampling,
                name,
                started_ms,
            } if sampling == pad => {
                self.machine.guest().set_u32(l6::rec_play_ctl_word, 1)?;
                self.machine.call_site("rec_stop_callback", &[0])?;
                let frames =
                    ((self.now_ms - started_ms) * u64::from(self.audio_rate()) / 1000) as u32;
                self.transport = Transport::SampleFinishing { pad, name, frames };
                self.at(self.now_ms + TAKE_FINISH_MS, Timed::RecorderSettled);
            }
            Transport::Sampling { .. } | Transport::SampleFinishing { .. } => {}
            _ => self.play_pad(pad)?,
        }
        Ok(())
    }

    /// Pad `pad` now plays `file`, a `/`-separated card path, or nothing; its
    /// settings file keeps the assignment.
    fn assign_pad(&mut self, pad: usize, file: Option<String>) -> Result<(), Error> {
        self.pads.set_file(pad, file.as_deref());
        let Some(card) = self.card.clone() else {
            return Ok(());
        };
        let mut volume = sd_image::open(&card).map_err(crate::device::image_error)?;
        let settings = sd_image::pad_settings::settings_path(l6fw::Model::L6);
        if let Ok(mut data) = volume.read(settings) {
            match &file {
                Some(file) => sd_image::pad_settings::set_file(&mut data, pad, file),
                None => sd_image::pad_settings::clear_file(&mut data, pad),
            }
            volume
                .write(settings, &data)
                .map_err(crate::device::image_error)?;
            volume.flush().map_err(crate::device::image_error)?;
            let slots = sd_image::pad_settings::slots(&data).map_err(Error::Image)?;
            self.publish_pad(pad, &slots[pad])?;
        }
        Ok(())
    }

    /// A pad plays its WAV, at the rate the stock check, hooks included,
    /// requires.
    fn play_pad(&mut self, pad: usize) -> Result<(), Error> {
        let Some(card) = self.card.clone() else {
            return Ok(());
        };
        let rate = self.audio_rate();
        let machine = &mut self.machine;
        self.pads.press(pad, &card, |format| {
            // The stock check loads the rate into r0 for PCM and r2 for
            // float, where hooks may change it.
            let (offset, register) = match format {
                WAV_FLOAT => (PAD_OPEN_FLOAT_RATE, 2),
                _ => (PAD_OPEN_PCM_RATE, 0),
            };
            let mut registers = [0; 4];
            registers[register] = rate;
            let (registers, _) =
                machine.stock(|call| call.offset_hooks("pad_open_wave", offset, registers))?;
            Ok(registers[register])
        })?;
        self.pad_started[pad] = self.now_ms;
        Ok(())
    }

    fn recorder_settled(&mut self) -> Result<(), Error> {
        if let Transport::SampleFinishing { pad, name, frames } = self.transport.clone() {
            self.transport = Transport::Stopped;
            if let Some(card) = self.card.clone() {
                let mut volume = sd_image::open(&card).map_err(crate::device::image_error)?;
                let wav = match self.pad_samples.take() {
                    Some(samples) if !samples.is_empty() => {
                        crate::device::float_wav(2, &samples, self.audio_rate())
                    }
                    _ => crate::device::silent_wav(2, frames, self.audio_rate()),
                };
                for directory in ["SOUND_PAD".to_string(), format!("SOUND_PAD/PAD{}", pad + 1)] {
                    if !volume.exists(&directory) {
                        volume
                            .create_dir(&directory)
                            .map_err(crate::device::image_error)?;
                    }
                    self.machine.add_card_directory(&directory);
                }
                let path = format!("SOUND_PAD/PAD{}/{name}.WAV", pad + 1);
                volume
                    .write(&path, &wav)
                    .map_err(crate::device::image_error)?;
                // The pad now plays its sample, which its settings keep.
                let settings = sd_image::pad_settings::settings_path(l6fw::Model::L6);
                if let Ok(mut data) = volume.read(settings) {
                    sd_image::pad_settings::set_file(&mut data, pad, &path);
                    volume
                        .write(settings, &data)
                        .map_err(crate::device::image_error)?;
                    let slots = sd_image::pad_settings::slots(&data).map_err(Error::Image)?;
                    self.publish_pad(pad, &slots[pad])?;
                }
                volume.flush().map_err(crate::device::image_error)?;
                self.pads.assign(pad, &path);
            }
            let mut guest = self.machine.guest();
            guest.write(l6::rec_state, &[(l6::REC_STATE_IDLE as u8)])?;
            guest.set_u32(l6::rec_mode, l6::RecMode::STOPPED.0)?;
            guest.set_u32(l6::rec_play_ctl_word, 0)?;
            guest.write(l6::rec_record_lamp, &0u16.to_le_bytes())?;
            // The pad now holds a sample.
            let lit = l6::Lamp::ON.0.to_le_bytes();
            return guest.write(l6::sound_pad_lamps + 2 * pad as u32, &lit);
        }
        let mode = match self.transport.clone() {
            Transport::Finishing { project, frames } => {
                self.transport = Transport::Stopped;
                self.write_take(&project, frames)?;
                0
            }
            Transport::Starting => {
                self.transport = Transport::Playing;
                self.playback = self
                    .project_master()?
                    .map(|frames| (frames, self.dsp_frames));
                l6::RecMode::PLAYING.0
            }
            _ => return Ok(()),
        };
        let mut guest = self.machine.guest();
        guest.set_u32(l6::rec_mode, mode)?;
        guest.set_u32(l6::rec_play_ctl_word, 0)
    }

    /// The selected project's MASTER.WAV, if the card holds it.
    fn project_master(&mut self) -> Result<Option<Vec<(f32, f32)>>, Error> {
        let (Some(project), Some(card)) = (self.project.clone(), self.card.clone()) else {
            return Ok(None);
        };
        let mut volume = sd_image::open(&card).map_err(crate::device::image_error)?;
        let Ok(bytes) = volume.read(&format!("RECORDER/{project}/MASTER.WAV")) else {
            return Ok(None);
        };
        // The scanner rejects a track whose rate it, or a hook, leaves zero.
        let rate = crate::device::wav_rate(&bytes).unwrap_or(0);
        let ([rate, ..], _) = self.machine.stock(|call| {
            call.offset_hooks(
                "rec_scan_audio_track_files",
                SCAN_RATE_OFFSET,
                [rate, 0, 0, 0],
            )
        })?;
        if rate == 0 {
            return Ok(None);
        }
        Ok(crate::device::decode_wav(&bytes).ok())
    }

    /// The playing project at audio frame `at`: its MASTER.WAV, which the
    /// output carries `l6::REC_PLAYBACK_DB` from file level.
    fn playback_frame(&self, at: u64) -> (f32, f32) {
        let Some((frames, start)) = &self.playback else {
            return (0.0, 0.0);
        };
        let gain = crate::mix::amplitude(l6::REC_PLAYBACK_DB);
        at.checked_sub(*start)
            .and_then(|index| frames.get(index as usize))
            .map_or((0.0, 0.0), |(left, right)| (left * gain, right * gain))
    }

    /// `YYMMDD_HHMMSS` from the real-time clock.
    fn clock_name(&self) -> String {
        let seconds = self.now_ms.saturating_sub(l6::RTC_EPOCH_MS) / 1000;
        let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        // The clock starts at 2024-01-01; tests run for under a day.
        format!("240101_{:02}{minutes:02}{seconds:02}", hours % 24)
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

    fn press_control(&mut self, control: &str) -> Result<(), Error> {
        if control == "power" {
            self.power_input(true);
            self.power_down = Some(self.now_ms);
            self.at(
                self.now_ms + l6::POWER_OFF_HOLD_MS,
                Timed::PowerHeld(self.now_ms),
            );
            return Ok(());
        }
        if !self.ready() {
            return Ok(());
        }
        match control {
            // RECORD acts on release, unless a sound pad is chorded with it.
            "rec-record" => return Ok(()),
            "play" => return self.play_stop(),
            _ => {}
        }
        if let Some(pad) = PADS.iter().position(|name| *name == control) {
            return self.press_pad(pad);
        }
        if let Some(mode) = MODES.iter().position(|name| *name == control) {
            self.panel().mode = mode;
            return Ok(());
        }
        if control == PHANTOM {
            let panel = self.panel();
            panel.phantom = !panel.phantom;
            return Ok(());
        }
        if let Some(channel) = mute_channel(control) {
            let muted = !self.mixer()?.mutes[channel];
            l6_mixer::set_mute(&mut self.machine.guest(), channel, muted)?;
            self.mixer_edited();
            let value = if muted {
                l6::MIDI_CC_ON
            } else {
                l6::MIDI_CC_OFF
            };
            return self.send_mapped(channel as u32, l6::MIXER_MUTE_GROUP, value);
        }
        if let Some(button) = BUTTONS.iter().position(|name| *name == control) {
            let on = !self.mixer()?.buttons[button];
            l6_mixer::set_button(&mut self.machine.guest(), button, on)?;
            if on {
                self.blink_from[button] = self.now_ms;
            }
            self.mixer_edited();
            let value = if on { l6::MIDI_CC_ON } else { l6::MIDI_CC_OFF };
            return self.send_entry(l6_mixer::BUTTON_ENTRIES[button], value);
        }
        if control == "efx-type" {
            let efx_type = (self.mixer()?.efx_type + 1) % l6::MIXER_EFX_TYPES;
            l6_mixer::set_efx_type(&mut self.machine.guest(), efx_type)?;
            self.mixer_edited();
            return self.send_entry(l6::MIDI_CC_EFX_TYPE, l6_mixer::efx_value(efx_type));
        }
        if let Some(scene) = SCENE_CONTROLS.iter().position(|name| *name == control) {
            self.scene_down = Some((scene, self.now_ms));
            self.at(
                self.now_ms + l6::SCENE_SAVE_HOLD_MS,
                Timed::SceneHeld(scene, self.now_ms),
            );
        }
        Ok(())
    }

    /// Announce CC map entry `entry`, whose group and channel are its
    /// position in the map's six-entry rows.
    fn send_entry(&mut self, entry: usize, value: u8) -> Result<(), Error> {
        self.send_mapped((entry % CHANNELS) as u32, (entry / CHANNELS) as u32, value)
    }

    /// Each matrix output's PWM level.
    fn levels(&self, mixer: &Mixer) -> [[u8; 24]; 8] {
        let panel = &self.machine.state().l6;
        let mut levels = [[0u8; 24]; 8];
        let mut ring = |channel: usize, segment: usize, level: u8| {
            let (row, column) = RING_PINS[channel][segment];
            levels[row][(column ^ 7) as usize] = level;
        };
        match self.rings {
            Rings::Dark => {}
            Rings::Chase(step) => {
                let segment = step % (CHANNELS * 9);
                ring(segment * CHANNELS / (CHANNELS * 9), segment % 9, FULL_LEVEL);
            }
            Rings::All(level) => {
                for channel in 0..CHANNELS {
                    for segment in 0..9 {
                        ring(channel, segment, level);
                    }
                }
            }
            Rings::Mixer => {
                for channel in 0..CHANNELS {
                    for (segment, step) in mixer_ring(mixer, panel.mode, channel)
                        .into_iter()
                        .enumerate()
                    {
                        if step > 0 {
                            let steps = firmware_api::l6max::MIXER_RING_STEPS as u8;
                            ring(channel, segment, FULL_LEVEL >> (steps - step));
                        }
                    }
                }
            }
        }
        if self.rings != Rings::Mixer {
            return levels;
        }
        for (side, segments) in self.meter.segments().into_iter().enumerate() {
            for &(row, bit) in &L6_MASTER_METER_PINS[side][..segments] {
                levels[row][bit] = METER_LEVEL;
            }
        }
        let mut lamp = |(row, mask): (usize, u32), lit: bool| {
            if lit {
                levels[row][mask.trailing_zeros() as usize] = FULL_LEVEL;
            }
        };
        let blink =
            |from: u64| (self.now_ms.saturating_sub(from) / l6::LAMP_BLINK_HALF_MS) % 2 == 0;
        for channel in 0..CHANNELS {
            lamp(L6_BUTTON_PINS[channel], mixer.mutes[channel]);
        }
        for (button, on) in mixer.buttons.iter().enumerate() {
            let lit =
                *on && (!BLINKING_BUTTONS.contains(&button) || blink(self.blink_from[button]));
            lamp(L6_BUTTON_PINS[CHANNELS + button], lit);
        }
        lamp(L6_BUTTON_PINS[CHANNELS + l6_mixer::BUTTONS], panel.phantom);
        lamp(L6_EFFECT_PINS[usize::from(mixer.efx_type)], true);
        lamp(
            L6_RECORD_PIN,
            matches!(
                self.transport,
                Transport::Recording { .. } | Transport::Sampling { .. }
            ),
        );
        for pad in 0..4 {
            let lit = match self.pads.lamp(pad) {
                Some(true) => {
                    (self.now_ms.saturating_sub(self.pad_started[pad]) / PAD_BLINK_HALF_MS) % 2 == 0
                }
                Some(false) => true,
                None => false,
            };
            lamp(L6_SOUND_PAD_PINS[pad], lit);
        }
        lamp(
            L6_PLAY_PIN,
            matches!(self.transport, Transport::Starting | Transport::Playing),
        );
        if self.mode_lamp {
            lamp(L6_MODE_PINS[panel.mode], true);
        }
        if let Some(scene) = self.scene {
            lamp(L6_SCENE_PINS[scene], !self.scene_edited || blink(0));
        }
        levels
    }

    fn outputs(&mut self) -> Result<Vec<Output>, Error> {
        let mut outputs = std::mem::take(&mut self.reports);
        outputs.extend(self.machine.take_trace().into_iter().map(Output::Trace));
        outputs.extend(
            std::mem::take(&mut self.machine.state_mut().usb_replies)
                .into_iter()
                .map(Output::UsbReply),
        );
        if std::mem::take(&mut self.machine.state_mut().l6.edited) {
            self.mixer_edited();
        }
        let mixer = self.mixer()?;
        let levels = self.levels(&mixer);
        if self.reported != Some(levels) {
            self.reported = Some(levels);
            outputs.push(Output::Lamps(levels));
        }
        Ok(outputs)
    }
}

/// The channel whose MUTE button `control` is.
fn mute_channel(control: &str) -> Option<usize> {
    let channel: usize = control
        .strip_prefix("channel.")?
        .strip_suffix(".mute")?
        .parse()
        .ok()?;
    (1..=CHANNELS).contains(&channel).then(|| channel - 1)
}

impl Hardware for L6Device {
    fn model(&self) -> l6fw::Model {
        l6fw::Model::L6
    }

    fn machine(&mut self) -> &mut Machine {
        &mut self.machine
    }

    fn now_ms(&self) -> u64 {
        self.now_ms
    }

    fn advance(&mut self, ms: u64, input: &AudioInput) -> Result<Vec<Output>, Error> {
        if let Some(reported) = &mut self.power_off {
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
            let task = self
                .machine
                .next_task_deadline()
                .filter(|&at| at > self.now_ms && at <= ms);
            let Some(at) = timeline.into_iter().chain(task).min() else {
                break;
            };
            self.now_ms = at;
            self.machine.set_now(at);
            self.audio_blocks(input)?;
            if timeline == Some(at) {
                let (_, steps) = self.timeline.pop_first().unwrap();
                for step in steps {
                    self.run(step)?;
                }
            } else {
                self.machine.run_tasks()?;
            }
        }
        self.now_ms = self.now_ms.max(ms);
        self.machine.set_now(self.now_ms);
        self.audio_blocks(input)?;
        // The Editor may assign a pad.
        if let Some((pad, path)) = self.machine.take_pad_assignment() {
            self.assign_pad(pad, path.map(|path| path.replace('\\', "/")))?;
        }
        for pad in std::mem::take(&mut self.machine.state_mut().editor_pad_plays) {
            self.play_pad(pad)?;
        }
        self.machine.state_mut().pads_playing =
            std::array::from_fn(|pad| self.pads.lamp(pad) == Some(true));
        self.machine.run_periodic()?;
        self.machine.run_tasks()?;
        // The audio task applies channel 1's HIGH shelf between blocks.
        self.machine.publish_eq()?;
        crate::device::store_written_files(&mut self.machine, self.card.as_deref())?;
        if let Some(directory) = &self.state_dir {
            self.machine.save_persistent(directory)?;
        }
        self.outputs()
    }

    fn audio_rate(&self) -> u32 {
        match self.machine.state().audio_clock_hz {
            0 => STOCK_RATE,
            hz => hz,
        }
    }

    fn powered_off(&self) -> bool {
        self.power_off.is_some()
    }

    fn reset(&mut self) -> Result<Carried, Error> {
        Ok(Carried {
            persistent: Some(self.machine.take_persistent()?),
            card: self.card.clone(),
            state_dir: self.state_dir.take(),
            capture: self.capture.take(),
            sample_trace: self.sample_trace.take(),
            knobs: self.knobs,
        })
    }

    /// QEMU's L6 inputs: the panel's five direct inputs and 3 x 8 switch
    /// matrix, and MAIN's PLAY and timed keys.
    fn button_valid(&self, panel: bool, target: u32) -> bool {
        if panel {
            matches!(target, 1 | 2 | 3 | 6 | 47 | 7..=30)
        } else {
            target == 4 || (48..l6max_host::controls::INPUT_COUNT as u32).contains(&target)
        }
    }

    fn control_name(&self, target: u32) -> Option<&'static str> {
        CONTROL_NAMES
            .iter()
            .find(|name| l6max_host::controls::control_target(l6fw::Model::L6, name) == Ok(target))
            .copied()
    }

    fn press(&mut self, control: &str) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        self.held.insert(control.to_owned());
        self.press_control(control)
    }

    fn release(&mut self, control: &str) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        self.held.remove(control);
        if control == "power" {
            self.power_input(false);
            self.power_down = None;
            return Ok(());
        }
        if control == "rec-record" && self.ready() && !std::mem::take(&mut self.record_chorded) {
            return self.record();
        }
        if let Some(pad) = PADS.iter().position(|name| *name == control) {
            self.pads.release(pad);
            return Ok(());
        }
        if let Some(scene) = SCENE_CONTROLS.iter().position(|name| *name == control)
            && self.scene_down.is_some_and(|(down, _)| down == scene)
        {
            self.scene_down = None;
            return self.recall_scene(scene);
        }
        Ok(())
    }

    fn turn(&mut self, channel: usize, steps: i32) -> Result<(), Error> {
        if channel >= CHANNELS {
            return Ok(());
        }
        // A positive protocol step turns the encoder toward lower values,
        // as on the L6max.
        self.detents[channel] = self.detents[channel].saturating_sub(steps);
        let armed = self
            .timeline
            .values()
            .any(|steps| steps.contains(&Timed::Detent(channel)));
        if !armed && self.detents[channel] != 0 {
            self.at(self.now_ms + DETENT_MS, Timed::Detent(channel));
        }
        Ok(())
    }

    fn set_knob(&mut self, knob: usize, value: u16) {
        self.knobs[knob] = value;
        self.pads
            .set_knobs(self.knobs[SOUND_PAD_KNOB], self.knobs[MASTER_KNOB]);
    }

    fn key_report(&mut self, target: u32, pressed: bool) -> Vec<String> {
        let Some((row, column)) = l6::panel_key_position(target) else {
            return Vec::new();
        };
        let status = if pressed {
            l6::PanelStatus::KeyPress as u8
        } else {
            l6::PanelStatus::KeyRelease as u8
        };
        crate::device::panel_uart(&[status, column, row])
    }

    fn detent_report(&self, channel: usize, lower: bool) -> Vec<String> {
        let direction = if lower {
            l6::EncoderDirection::Down as u8
        } else {
            l6::EncoderDirection::Up as u8
        };
        crate::device::panel_uart(&[
            (l6::PanelStatus::Encoder as u8),
            channel as u8,
            direction,
            l6::PANEL_ENCODER_DETENTS,
        ])
    }

    fn midi_from_usb(&mut self, cable: u32, bytes: &[u8]) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        self.machine.midi_from_usb(cable, bytes)
    }

    fn midi_from_din(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        self.machine.midi_from_din(bytes)
    }

    fn take_usb_midi(&mut self, most: usize) -> Vec<[u8; 4]> {
        let queue = &mut self.machine.state_mut().midi.usb_in;
        queue.drain(..most.min(queue.len())).collect()
    }

    fn take_din_midi(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.machine.state_mut().midi.din_out)
    }

    fn usb_running(&self) -> bool {
        self.ready() && !self.machine.usb_restarting()
    }

    fn usb_card_reader(&self) -> Option<&Path> {
        self.card
            .as_deref()
            .filter(|_| self.machine.usb_card_reader())
    }

    fn usb_stereo_mix(&self) -> bool {
        self.machine.usb_stereo_mix()
    }

    fn usb_reset(&mut self) {
        if let Some(reply) = self.machine.usb_audio().reset() {
            self.machine.state_mut().usb_replies.push(reply);
        }
    }

    fn usb_host_connected(&mut self) -> Result<(), Error> {
        Ok(())
    }

    fn usb_set_interface(&mut self, interface: u8, alternate: u8) {
        self.machine.usb_audio().set_interface(interface, alternate);
    }

    fn usb_clock_range(&mut self) -> Result<Vec<u8>, Error> {
        self.machine.usb_clock_range()
    }

    fn usb_clock_current(&mut self) -> Result<u32, Error> {
        self.machine.usb_clock_current()
    }

    fn usb_clock_select(&mut self, hz: u32) -> Result<bool, Error> {
        self.machine.usb_clock_select(hz)
    }

    fn usb_burst(&mut self, sequence: u32, endpoints: u32, data: &[u8]) -> Result<(), i32> {
        let now_us = self.now_ms * 1000;
        self.machine
            .usb_audio()
            .start_burst(sequence, endpoints, data, now_us)
    }

    fn eject_card(&mut self) -> Result<(), Error> {
        if self.card.take().is_none() {
            return Ok(());
        }
        self.machine.set_now(self.now_ms);
        self.machine
            .guest()
            .write(l6::sd_mount_status, &[l6::SdStatus::UNAVAILABLE.0])?;
        self.machine.remove_card();
        self.machine.state_mut().card_image = None;
        Ok(())
    }

    fn insert_card(&mut self, path: &Path) -> Result<(), Error> {
        self.machine.set_now(self.now_ms);
        let card = crate::services::fs::Card::from_image(path)?;
        self.card = Some(path.to_owned());
        self.machine.state_mut().card_image = Some(path.to_owned());
        self.machine.card_inserted(card)?;
        self.machine
            .guest()
            .write(l6::sd_mount_status, &[l6::SdStatus::MOUNTED.0])?;
        self.load_card_pads()
    }

    fn persist_in(&mut self, directory: PathBuf) {
        self.state_dir = Some(directory);
    }

    fn capture_to(&mut self, path: &Path) -> Result<(), Error> {
        let file = std::fs::File::create(path)
            .map_err(|error| Error::Image(format!("{}: {error}", path.display())))?;
        self.capture = Some(std::io::BufWriter::new(file));
        Ok(())
    }

    fn trace_samples(&mut self) {
        self.sample_trace = Some(crate::device::SampleTrace::default());
    }
}
