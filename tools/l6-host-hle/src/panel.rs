//! The panel's lamps: eight encoder rings and the other LEDs, as the panel
//! MCU drives its LED matrix. Rows use the host's pin tables, so the HLE and
//! QEMU report the same rows for the same lamps.
use crate::mixer::Ring;
use l6max_host::indicators::{LED_PINS, RING_PINS};

pub const CHANNELS: usize = 8;
pub const LEDS: usize = LED_PINS.len();

/// The brightness steps a ring segment shows; see `crate::mixer::Ring`.
pub const FULL: u8 = firmware_api::l6max::MIXER_RING_STEPS as u8;
/// A ring with all nine segments lit.
pub const RING_FULL: Ring = [FULL; 9];
pub const RING_DARK: Ring = [0; 9];

/// The Play/Stop lamp, lit during playback.
pub const LED_PLAY: usize = l6max_host::indicators::L6MAX_PLAY_LED;
/// Lit from the end of startup.
pub const LED_STARTED: usize = firmware_api::l6max::MIXER_RUNNING_LED;

/// The PWM level a fully lit lamp shows. QEMU measures each output's duty
/// over a scan window and reads 40 to 42 for a full lamp, as its scan timing
/// varies; 40 is the steady reading on every row while rings are edited.
const FULL_LEVEL: u8 = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lamps {
    pub rings: [Ring; CHANNELS],
    pub leds: [bool; LEDS],
    /// Each channel's green SIGNAL brightness step while its lamp is lit;
    /// 0 lights it fully.
    pub signal: [u8; CHANNELS],
}

impl Default for Lamps {
    fn default() -> Self {
        Self {
            rings: [RING_DARK; CHANNELS],
            leds: [false; LEDS],
            signal: [0; CHANNELS],
        }
    }
}

impl Lamps {
    /// Each matrix output's PWM level: a ring segment at brightness step
    /// `s` shows `1 / 2^(5 - s)` of its row's full scale.
    pub fn levels(&self) -> [[u8; 24]; 8] {
        let mut levels = [[0u8; 24]; 8];
        let mut light = |(row, column): (usize, u32), step: u8| {
            if step > 0 {
                levels[row][(column ^ 7) as usize] = FULL_LEVEL >> (FULL - step);
            }
        };
        for (ring, pins) in self.rings.iter().zip(RING_PINS) {
            for (&step, &pin) in ring.iter().zip(pins.iter()) {
                light(pin, step);
            }
        }
        for (led, (lit, &pin)) in self.leds.iter().zip(LED_PINS.iter()).enumerate() {
            if *lit {
                let green = led
                    .checked_sub(firmware_api::l6max::SIGNAL_GREEN_LED_FIRST)
                    .and_then(|channel| self.signal.get(channel));
                light(pin, green.copied().filter(|step| *step > 0).unwrap_or(FULL));
            }
        }
        levels
    }

    /// The eight matrix rows, one bit per lit lamp.
    pub fn rows(&self) -> [u32; 8] {
        self.levels().map(|row| {
            row.iter()
                .enumerate()
                .filter(|(_, level)| **level > 0)
                .fold(0, |mask, (bit, _)| mask | 1 << bit)
        })
    }
}

/// A ring with the segments in `mask` fully lit.
pub fn segments(mask: u16) -> Ring {
    std::array::from_fn(|segment| if mask & (1 << segment) != 0 { FULL } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use l6max_host::indicators::{leds, ring_levels, rings};

    #[test]
    fn rows_and_levels_decode_to_the_same_lamps() {
        let mut lamps = Lamps {
            rings: [
                crate::mixer::ring(firmware_api::l6max::MixerSetting::Level, 30),
                segments(1),
                segments(1),
                segments(1),
                segments(1),
                segments(1),
                segments(1),
                RING_FULL,
            ],
            ..Default::default()
        };
        lamps.leds[LED_STARTED] = true;
        lamps.leds[LED_PLAY] = true;
        let rows = lamps.rows();
        assert_eq!(rings(rows), [7, 1, 1, 1, 1, 1, 1, 0x1ff]);
        assert_eq!(leds(rows), lamps.leds);
        // Channel 1 at 30: two segments full, the third at 1/16, as QEMU
        // reports it.
        let levels = ring_levels(lamps.levels());
        assert_eq!(levels[0][..3], [40, 40, 2]);
    }
}
