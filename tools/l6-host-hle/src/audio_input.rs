//! Prepared audio played into the input channels, with the transport the
//! host drives: the host engine writes each channel as
//! `channel-N.f32`, 48 kHz stereo 32-bit float, in its audio input
//! directory (see the host's `audio_input` module).
use std::path::{Path, PathBuf};

/// The rate the stock firmware runs the audio clock at. The input plays
/// one frame per audio clock frame, whatever rate that runs at.
pub const SAMPLE_RATE_HZ: u64 = 48_000;
/// How often a playing transport reports its position, in frames.
/// Position reports fall due every quarter second of audio frames.
const REPORTS_PER_SECOND: u64 = 4;

/// The DSP block, in frames. A transport that starts playing waits for the
/// next block boundary, as the firmware's audio interface takes the input
/// a block at a time and QEMU applies the command between blocks.
pub const BLOCK_FRAMES: u64 = firmware_api::l6max::DSP_EFFECT_BLOCK_FRAMES as u64;

pub const STOP: u32 = 0;
pub const PLAY: u32 = 1;
pub const PAUSE: u32 = 2;
pub const SEEK: u32 = 3;

pub struct AudioInput {
    directory: Option<PathBuf>,
    /// Each channel's interleaved stereo frames, when loaded.
    channels: Vec<Option<Vec<f32>>>,
    pub playing: bool,
    /// The shared position, in frames.
    position: u64,
    /// Guest time the position was last advanced to, in frames.
    clock_frames: u64,
    /// A position report fell due.
    report: bool,
    /// Audio clock frames a second.
    rate: u64,
    /// Frames of silence before a transport that started playing reaches
    /// the next block boundary.
    delay: u64,
}

impl AudioInput {
    /// Start with every channel whose prepared audio exists loaded, as the
    /// machine does at power-on.
    pub fn new(directory: Option<PathBuf>, channels: usize) -> Self {
        let mut input = Self {
            directory,
            channels: vec![None; channels],
            playing: false,
            position: 0,
            clock_frames: 0,
            report: false,
            rate: SAMPLE_RATE_HZ,
            delay: 0,
        };
        for channel in 0..channels {
            input.load(channel, true);
        }
        input
    }

    /// Map or drop channel `channel`'s prepared audio. False when the
    /// channel does not exist or its audio cannot be read.
    pub fn load(&mut self, channel: usize, loaded: bool) -> bool {
        let Some(slot) = self.channels.get_mut(channel) else {
            return false;
        };
        if !loaded {
            *slot = None;
            return true;
        }
        let Some(directory) = &self.directory else {
            return false;
        };
        match read_channel(directory, channel) {
            Some(samples) => {
                *slot = Some(samples);
                true
            }
            None => false,
        }
    }

    /// The audio clock runs at `hz` from guest time `now_ms` on, as the
    /// firmware selects it at startup.
    pub fn set_rate(&mut self, hz: u64, now_ms: u64) {
        if hz != self.rate {
            self.rate = hz;
            self.clock_frames = now_ms * hz / 1000;
        }
    }

    /// Audio clock frames a second.
    pub fn rate(&self) -> u64 {
        self.rate
    }

    /// Apply a transport command at guest time `now_ms`.
    pub fn transport(&mut self, command: u32, position_ms: u64, now_ms: u64) {
        self.advance(now_ms);
        match command {
            SEEK => self.position = position_ms * self.rate / 1000,
            STOP => {
                self.playing = false;
                self.position = 0;
            }
            _ => {
                if command == PLAY && !self.playing {
                    self.delay = (BLOCK_FRAMES - self.clock_frames % BLOCK_FRAMES) % BLOCK_FRAMES;
                }
                self.playing = command == PLAY;
            }
        }
    }

    fn length(&self) -> u64 {
        self.channels
            .iter()
            .flatten()
            .map(|samples| samples.len() as u64 / 2)
            .max()
            .unwrap_or(0)
    }

    /// Advance to guest time `now_ms`, looping after the longest channel.
    /// Returns whether a position report fell due.
    pub fn advance(&mut self, now_ms: u64) -> bool {
        let now = now_ms * self.rate / 1000;
        let elapsed = now.saturating_sub(self.clock_frames);
        // Guest time never runs back; a late caller's time changes nothing.
        self.clock_frames = self.clock_frames.max(now);
        if !self.playing || elapsed == 0 {
            return false;
        }
        let waited = elapsed.min(self.delay);
        self.delay -= waited;
        let elapsed = elapsed - waited;
        if elapsed == 0 {
            return false;
        }
        let before = self.position;
        let length = self.length();
        let after = before + elapsed;
        self.position = if length == 0 { 0 } else { after % length };
        let report = self.rate / REPORTS_PER_SECOND;
        let due = length == 0 || after / report != before / report;
        self.report |= due;
        due
    }

    /// Whether a position report fell due since the last call.
    pub fn take_report(&mut self) -> bool {
        std::mem::take(&mut self.report)
    }

    /// The guest time the input stands at, in frames.
    pub fn clock_frames(&self) -> u64 {
        self.clock_frames
    }

    pub fn position_ms(&self) -> u64 {
        self.position * 1000 / self.rate
    }

    /// Channel `channel`'s stereo frame `back` frames before the current
    /// position, or silence.
    pub fn frame(&self, channel: usize, back: u64) -> (f32, f32) {
        let Some(Some(samples)) = self.channels.get(channel) else {
            return (0.0, 0.0);
        };
        if !self.playing || self.delay != 0 {
            return (0.0, 0.0);
        }
        let frames = (samples.len() as u64 / 2).max(1);
        let index = ((self.position + frames - back % frames) % frames) as usize * 2;
        match samples.get(index..index + 2) {
            Some(&[left, right]) => (left, right),
            _ => (0.0, 0.0),
        }
    }
}

fn read_channel(directory: &Path, channel: usize) -> Option<Vec<f32>> {
    let bytes = std::fs::read(directory.join(format!("channel-{}.f32", channel + 1))).ok()?;
    Some(
        bytes
            .chunks_exact(4)
            .map(|word| f32::from_le_bytes(word.try_into().unwrap()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_reports_every_quarter_second_and_loops() {
        let directory = std::env::temp_dir().join(format!("hle-audio-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let frames = SAMPLE_RATE_HZ as usize; // one second
        let bytes: Vec<u8> = (0..frames * 2).flat_map(|_| 0.5f32.to_le_bytes()).collect();
        std::fs::write(directory.join("channel-1.f32"), bytes).unwrap();
        let mut input = AudioInput::new(Some(directory.clone()), 8);
        assert!(input.load(0, true));
        assert!(!input.load(1, true));
        input.transport(PLAY, 0, 1000);
        assert!(!input.advance(1100));
        assert!(input.advance(1300));
        assert_eq!(input.position_ms(), 300);
        assert_eq!(input.frame(0, 0), (0.5, 0.5));
        input.advance(2200);
        assert_eq!(input.position_ms(), 200);
        input.transport(STOP, 0, 2300);
        assert_eq!((input.playing, input.position_ms()), (false, 0));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn playing_starts_on_the_next_block_boundary() {
        let mut input = AudioInput::new(None, 1);
        input.channels[0] = Some(vec![0.25; SAMPLE_RATE_HZ as usize * 2]);
        // 1001 ms is 48,048 frames: 16 frames before a block boundary.
        input.transport(PLAY, 0, 1001);
        assert_eq!(input.delay, 16);
        assert_eq!(input.frame(0, 0), (0.0, 0.0));
        input.advance(1002);
        assert_eq!(input.delay, 0);
        assert_eq!(input.position, 48 - 16);
        assert_eq!(input.frame(0, 0), (0.25, 0.25));
    }
}
