//! Exact rational-phase filters. Run tools/design_coefficients.py to regenerate
//! the delta-packed coefficient banks. The patch expands them at boot.
use core::ptr;

pub const TAPS: usize = 56;
pub const USB_STEP: usize = 147;
pub const MIXER_STEP: usize = 160;

const CAPTURE_PHASES: usize = USB_STEP / 2 + 1;
const PLAYBACK_PHASES: usize = MIXER_STEP / 2 + 1;
static CAPTURE: &[u8] = include_bytes!("capture-coefficients.q15");
static PLAYBACK: &[u8] = include_bytes!("playback-coefficients.q15");

pub struct Coefficients {
    capture: [[f32; TAPS]; CAPTURE_PHASES],
    playback: [[f32; TAPS]; PLAYBACK_PHASES],
}

impl Coefficients {
    pub fn decode(&mut self) -> bool {
        decode(CAPTURE, &mut self.capture).is_some()
            && decode(PLAYBACK, &mut self.playback).is_some()
    }
}

/// Convert a compact read-only bank to ready-to-use FPU values. The first
/// row is absolute Q15. Following rows have one signed delta per tap, with
/// 0x80 escaping to a new absolute Q15 value. No decode runs in the mixer.
fn decode(mut packed: &[u8], bank: &mut [[f32; TAPS]]) -> Option<()> {
    fn absolute(data: &mut &[u8]) -> Option<i16> {
        let (n, rest) = data.split_first_chunk::<2>()?;
        *data = rest;
        Some(i16::from_le_bytes(*n))
    }

    let mut previous = [0_i16; TAPS];
    for (phase, row) in bank.iter_mut().enumerate() {
        for (last, out) in previous.iter_mut().zip(row) {
            *last = if phase == 0 {
                absolute(&mut packed)?
            } else {
                let (&delta, rest) = packed.split_first()?;
                packed = rest;
                if delta == 0x80 {
                    absolute(&mut packed)?
                } else {
                    last.checked_add(delta as i8 as i16)?
                }
            };
            *out = f32::from(*last) * (1.0 / 32768.0);
        }
    }
    packed.is_empty().then_some(())
}

pub struct History<const C: usize> {
    // Duplicate the ring to keep each tap span contiguous across wrap.
    frames: [[f32; C]; TAPS * 2],
    next: usize,
}

impl<const C: usize> History<C> {
    pub fn clear(&mut self) {
        self.frames.fill([0.0; C]);
        self.next = 0;
    }

    /// The source holds a full frame and does not alias this history.
    pub unsafe fn push(&mut self, source: *const f32) {
        let dst = self.frames.as_mut_ptr().cast::<f32>();
        unsafe {
            ptr::copy_nonoverlapping(source, dst.add(self.next * C), C);
            ptr::copy_nonoverlapping(source, dst.add((self.next + TAPS) * C), C);
        }
        self.next += 1;
        if self.next == TAPS {
            self.next = 0;
        }
    }

    /// `back` is a fractional delay from the newest frame, in 1/147 samples.
    pub unsafe fn capture(&self, coefficients: &Coefficients, back: usize, out: *mut f32) {
        unsafe { self.filter::<USB_STEP>(coefficients.capture.as_ptr().cast(), back, out) }
    }

    /// `back` is a fractional delay from the newest frame, in 1/160 samples.
    pub unsafe fn playback(&self, coefficients: &Coefficients, back: usize, out: *mut f32) {
        unsafe { self.filter::<MIXER_STEP>(coefficients.playback.as_ptr().cast(), back, out) }
    }

    /// The output is a full frame. The input span starts at the oldest tap.
    /// Banks store newest-first weights. The complementary phase reverses them.
    unsafe fn filter<const PHASES: usize>(&self, bank: *const f32, back: usize, out: *mut f32) {
        let (first, step) = if back <= PHASES / 2 {
            (back * TAPS + TAPS - 1, -1)
        } else {
            ((PHASES - back) * TAPS, 1)
        };
        let src = unsafe { self.frames.as_ptr().add(self.next).cast::<f32>() };
        #[cfg(target_arch = "arm")]
        unsafe {
            // Reuse every coefficient across the entire frame. The target
            // kernel keeps the sums in VFP registers and loads contiguous
            // lanes together, rather than scanning the history in groups.
            if C == 4 {
                arm::dot4(src, bank.add(first), step * 4, out);
            } else if C == 12 {
                arm::dot12(src, bank.add(first), step * 4, out);
            } else if C == 14 {
                arm::dot14(src, bank.add(first), step * 4, out);
            } else {
                unreachable!();
            }
        }
        #[cfg(not(target_arch = "arm"))]
        unsafe {
            self.portable_filter(src, bank, first, step, out);
        }
    }

    #[cfg(not(target_arch = "arm"))]
    unsafe fn portable_filter(
        &self,
        src: *const f32,
        bank: *const f32,
        first: usize,
        step: isize,
        out: *mut f32,
    ) {
        // Keep a small batch of accumulators in registers rather than
        // updating a scratch frame in memory for every tap.
        let mut ch = 0;
        while ch + 4 <= C {
            let mut sum = [0.0_f32; 4];
            let mut tap = first as isize;
            for i in 0..TAPS {
                unsafe {
                    let weight = bank.offset(tap).read();
                    let x = src.add(i * C + ch);
                    sum[0] += x.read() * weight;
                    sum[1] += x.add(1).read() * weight;
                    sum[2] += x.add(2).read() * weight;
                    sum[3] += x.add(3).read() * weight;
                }
                tap += step;
            }
            unsafe { ptr::copy_nonoverlapping(sum.as_ptr(), out.add(ch), 4) };
            ch += 4;
        }
        while ch < C {
            let mut sum = 0.0;
            let mut tap = first as isize;
            for i in 0..TAPS {
                unsafe { sum += src.add(i * C + ch).read() * bank.offset(tap).read() };
                tap += step;
            }
            unsafe { out.add(ch).write(sum) };
            ch += 1;
        }
    }
}

#[cfg(target_arch = "arm")]
mod arm {
    use super::TAPS;
    use core::arch::asm;

    macro_rules! kernel {
        ($name:ident, $load:literal, $store:literal,
         $(($sum:tt, $sample:tt)),+ $(,)?) => {
            #[inline(always)]
            pub unsafe fn $name(
                samples: *const f32, coeffs: *const f32, stride: isize, output: *mut f32,
            ) {
                unsafe {
                    asm!(
                        $(concat!("vmov ", $sum, ", {zero}"),)+
                        "2:",
                        concat!("vldmia {samples}!, {{", $load, "}}"),
                        "vldr s30, [{coeffs}]",
                        "add {coeffs}, {stride}",
                        $(concat!("vfma.f32 ", $sum, ", ", $sample, ", s30"),)+
                        "subs {left}, #1",
                        "bne 2b",
                        concat!("vstmia {output}, {{", $store, "}}"),
                        samples = inout(reg) samples => _,
                        coeffs = inout(reg) coeffs => _,
                        stride = in(reg) stride,
                        output = in(reg) output,
                        zero = in(reg) 0u32,
                        left = inout(reg) TAPS => _,
                        $(out($sum) _, out($sample) _,)+
                        out("s30") _,
                        options(nostack)
                    );
                }
            }
        };
    }

    kernel!(
        dot4,
        "s16-s19",
        "s0-s3",
        ("s0", "s16"),
        ("s1", "s17"),
        ("s2", "s18"),
        ("s3", "s19")
    );
    kernel!(
        dot12,
        "s16-s27",
        "s0-s11",
        ("s0", "s16"),
        ("s1", "s17"),
        ("s2", "s18"),
        ("s3", "s19"),
        ("s4", "s20"),
        ("s5", "s21"),
        ("s6", "s22"),
        ("s7", "s23"),
        ("s8", "s24"),
        ("s9", "s25"),
        ("s10", "s26"),
        ("s11", "s27")
    );
    kernel!(
        dot14,
        "s16-s29",
        "s0-s13",
        ("s0", "s16"),
        ("s1", "s17"),
        ("s2", "s18"),
        ("s3", "s19"),
        ("s4", "s20"),
        ("s5", "s21"),
        ("s6", "s22"),
        ("s7", "s23"),
        ("s8", "s24"),
        ("s9", "s25"),
        ("s10", "s26"),
        ("s11", "s27"),
        ("s12", "s28"),
        ("s13", "s29")
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn blank<const C: usize>() -> History<C> {
        History {
            frames: [[0.0; C]; TAPS * 2],
            next: 0,
        }
    }

    fn coefficients() -> Coefficients {
        let mut coefficients = Coefficients {
            capture: [[0.; TAPS]; CAPTURE_PHASES],
            playback: [[0.; TAPS]; PLAYBACK_PHASES],
        };
        assert!(coefficients.decode());
        coefficients
    }

    #[test]
    fn decoder_detects_truncation_and_invalid_deltas() {
        let mut c = coefficients();
        assert!(decode(&CAPTURE[..CAPTURE.len() - 1], &mut c.capture).is_none());
        let mut broken = [0_u8; TAPS * 3];
        broken[..2].copy_from_slice(&i16::MAX.to_le_bytes());
        broken[TAPS * 2] = 1;
        assert!(decode(&broken, &mut c.capture[..2]).is_none());
    }

    #[test]
    fn retains_each_lane_across_wrap_and_all_phases() {
        fn check<const C: usize>() {
            let mut history = blank::<C>();
            let coefficients = coefficients();
            let source = core::array::from_fn::<_, C, _>(|ch| (ch + 1) as f32);
            for _ in 0..TAPS * 3 + 5 {
                unsafe { history.push(source.as_ptr()) };
            }
            let mut output = [0.0; C];
            for delay in 0..=USB_STEP {
                unsafe { history.capture(&coefficients, delay, output.as_mut_ptr()) };
                assert!(output.iter().zip(source).all(|(a, b)| (a - b).abs() < 0.02));
            }
            for delay in 0..=MIXER_STEP {
                unsafe { history.playback(&coefficients, delay, output.as_mut_ptr()) };
                assert!(output.iter().zip(source).all(|(a, b)| (a - b).abs() < 0.02));
            }
            history.clear();
            unsafe { history.capture(&coefficients, 0, output.as_mut_ptr()) };
            assert_eq!(output, [0.0; C]);
        }

        check::<4>();
        check::<12>();
        check::<14>();
    }

    fn peak(samples: &[f32], rate: f32, frequency: f32) -> f32 {
        let (mut real, mut imag) = (0.0, 0.0);
        for (i, s) in samples.iter().enumerate() {
            let (sin, cos) = (i as f32 * TAU * frequency / rate).sin_cos();
            real += s * cos;
            imag += s * sin;
        }
        2.0 * real.hypot(imag) / samples.len() as f32
    }

    #[test]
    fn capture_preserves_top_octave_and_rejects_above_nyquist() {
        let mut history = blank::<1>();
        let coefficients = coefficients();
        let mut phase = 0;
        let mut result = Vec::new();
        for i in 0..5280 {
            let input = (i as f32 * TAU * 19000.0 / 48000.0).sin()
                + (i as f32 * TAU * 23000.0 / 48000.0).sin();
            unsafe { history.push(&input) };
            phase += USB_STEP;
            if phase >= MIXER_STEP {
                phase -= MIXER_STEP;
                let mut output = 0.0;
                unsafe { history.capture(&coefficients, phase, &mut output) };
                result.push(output);
            }
        }
        let steady = &result[441..];
        assert_eq!(steady.len(), 4410);
        assert!((peak(steady, 44100.0, 19000.0) - 1.0).abs() < 0.01);
        assert!(peak(steady, 44100.0, 21100.0) < 0.004);
    }

    #[test]
    fn playback_preserves_top_octave_and_rejects_interpolation_image() {
        let mut history = blank::<1>();
        let coefficients = coefficients();
        let mut phase = 0;
        let mut at = 0;
        let mut result = Vec::new();
        for _ in 0..5280 {
            let mut output = 0.0;
            unsafe { history.playback(&coefficients, MIXER_STEP - phase, &mut output) };
            result.push(output);
            phase += USB_STEP;
            if phase >= MIXER_STEP {
                phase -= MIXER_STEP;
                let input = (at as f32 * TAU * 19000.0 / 44100.0).sin();
                unsafe { history.push(&input) };
                at += 1;
            }
        }
        let steady = &result[480..];
        assert!((peak(steady, 48000.0, 19000.0) - 1.0).abs() < 0.01);
        assert!(peak(steady, 48000.0, 22900.0) < 0.004);
    }
}
