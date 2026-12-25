//! The MASTER meters: six segments a side, lit by the output's peak and
//! falling back one segment at a time. Measured in QEMU from a pad
//! playing a 3 dB staircase.

/// The peak level in dBFS each segment lights at.
const SEGMENT_DB: [f32; 6] = [-47.5, -36.0, -24.0, -12.0, -6.0, -0.5];
/// Frames a lit segment holds once the peak falls below it, and each
/// further segment takes to fall: 250 ms.
const FALL_FRAMES: u64 = 12_000;

#[derive(Default)]
pub struct Meter {
    shown: [usize; 2],
    /// Frames since each side's peak last reached what it shows.
    falling: [u64; 2],
}

impl Meter {
    /// `frames` more frames played, whose peak magnitude was `peaks`.
    pub fn block(&mut self, peaks: [f32; 2], frames: u64) {
        for side in 0..2 {
            let db = 20.0 * peaks[side].max(1e-9).log10();
            let reached = SEGMENT_DB.iter().filter(|segment| db >= **segment).count();
            if reached >= self.shown[side] {
                self.shown[side] = reached;
                self.falling[side] = 0;
            } else {
                self.falling[side] += frames;
                if self.falling[side] >= FALL_FRAMES {
                    self.shown[side] -= 1;
                    self.falling[side] -= FALL_FRAMES;
                }
            }
        }
    }

    /// The segments lit on the left and right.
    pub fn segments(&self) -> [usize; 2] {
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lights_by_peak_and_falls_a_segment_at_a_time() {
        let mut meter = Meter::default();
        meter.block([0.35, 0.0], 64);
        assert_eq!(meter.segments(), [4, 0]);
        meter.block([1.0, 0.0045], 64);
        assert_eq!(meter.segments(), [6, 1]);
        for _ in 0..FALL_FRAMES.div_ceil(64) {
            meter.block([0.0, 0.0], 64);
        }
        assert_eq!(meter.segments(), [5, 0]);
    }
}
