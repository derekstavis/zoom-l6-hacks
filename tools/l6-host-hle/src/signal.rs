//! The channel SIGNAL lamps: each channel's input peak, shown in five green
//! steps or red at full scale on a 128 ms tick. Measured in QEMU from tone
//! inputs; see `firmware_api::l6max::SIGNAL_TICK_MS`.
use firmware_api::l6max;
use std::collections::VecDeque;

use crate::panel::CHANNELS;

/// What one channel's lamps show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// Green's brightness step, 0 when dark.
    pub green: u8,
    pub red: bool,
}

#[derive(Default)]
pub struct Signal {
    /// Each block's end in guest ms and its peak magnitude per channel.
    blocks: VecDeque<(u64, [f32; CHANNELS])>,
    shown: [Shown; CHANNELS],
}

impl Signal {
    /// A block ending at `end_ms` whose peak magnitudes were `peaks`.
    pub fn block(&mut self, end_ms: u64, peaks: [f32; CHANNELS]) {
        self.blocks.push_back((end_ms, peaks));
        let keep = l6max::SIGNAL_GREEN_HOLD_MS.max(l6max::SIGNAL_RED_HOLD_MS);
        while self
            .blocks
            .front()
            .is_some_and(|(end, _)| end + keep < end_ms)
        {
            self.blocks.pop_front();
        }
    }

    /// The tick at `now_ms`; channels 1–4 show nothing until `mono_open`.
    pub fn tick(&mut self, now_ms: u64, mono_open: bool) {
        let peak = |channel: usize, hold: u64| {
            self.blocks
                .iter()
                .filter(|(end, _)| end + hold > now_ms)
                .map(|(_, peaks)| peaks[channel])
                .fold(0.0f32, f32::max)
        };
        let db = |level: f32| 20.0 * level.max(1e-9).log10();
        self.shown = std::array::from_fn(|channel| {
            let mono = channel < crate::mix::MONO_CHANNELS;
            if mono && !mono_open {
                return Shown::default();
            }
            if db(peak(channel, l6max::SIGNAL_RED_HOLD_MS)) >= l6max::SIGNAL_CLIP_DB {
                return Shown {
                    green: 0,
                    red: true,
                };
            }
            let steps = if mono {
                l6max::SIGNAL_MONO_DB
            } else {
                l6max::SIGNAL_STEREO_DB
            };
            let level = db(peak(channel, l6max::SIGNAL_GREEN_HOLD_MS));
            Shown {
                green: steps.iter().filter(|step| level >= **step).count() as u8,
                red: false,
            }
        });
    }

    pub fn shown(&self) -> [Shown; CHANNELS] {
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amplitude(db: f32) -> f32 {
        10f32.powf(db / 20.0)
    }

    #[test]
    fn green_steps_follow_level_and_red_replaces_green_at_full_scale() {
        let mut signal = Signal::default();
        let mut peaks = [0.0; CHANNELS];
        peaks[0] = amplitude(-58.5);
        peaks[4] = amplitude(-30.0);
        peaks[5] = 1.0;
        signal.block(1_000, peaks);
        signal.tick(1_010, true);
        let shown = signal.shown();
        assert_eq!(
            shown[0],
            Shown {
                green: 2,
                red: false
            }
        );
        assert_eq!(
            shown[4],
            Shown {
                green: 5,
                red: false
            }
        );
        assert_eq!(
            shown[5],
            Shown {
                green: 0,
                red: true
            }
        );
        assert_eq!(shown[1], Shown::default());
    }

    #[test]
    fn mono_channels_wait_and_lamps_hold_after_the_input_stops() {
        let mut signal = Signal::default();
        let mut peaks = [0.0; CHANNELS];
        peaks[0] = amplitude(-20.0);
        peaks[6] = 1.0;
        signal.block(1_000, peaks);
        signal.tick(1_010, false);
        assert_eq!(signal.shown()[0], Shown::default());
        // Red has gone; green still shows the full-scale peak.
        signal.block(1_200, [0.0; CHANNELS]);
        signal.tick(1_200, true);
        assert_eq!(signal.shown()[0].green, 5);
        assert_eq!(
            signal.shown()[6],
            Shown {
                green: 5,
                red: false
            }
        );
        signal.tick(1_300, true);
        assert_eq!(signal.shown()[0], Shown::default());
    }
}
