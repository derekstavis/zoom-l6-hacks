//! The main mix: each input channel through its fader and MUTE to the MASTER
//! output. The laws are measurements of the emulated machine's SAI output,
//! not firmware tables: a tone on each channel at each fader level and MASTER
//! position, read back from the raw capture.

/// A mono channel's gain at each fader level with MASTER at its centre (ADC
/// 512), in dB from the channel's source to the output. Levels 0 and 1 are
/// silent.
const MONO_FADER_DB: [f32; 128] = [
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
    -75.5,
    -65.5,
    -60.5,
    -55.5,
    -50.5,
    -45.5,
    -40.5,
    -35.5,
    -34.8,
    -34.2,
    -33.6,
    -32.9,
    -32.3,
    -31.6,
    -31.0,
    -30.3,
    -29.7,
    -29.0,
    -28.4,
    -27.8,
    -27.1,
    -26.5,
    -25.8,
    -25.1,
    -24.5,
    -23.9,
    -23.3,
    -22.6,
    -22.0,
    -21.3,
    -20.6,
    -20.0,
    -19.3,
    -18.7,
    -18.1,
    -17.5,
    -16.8,
    -16.2,
    -15.5,
    -15.1,
    -14.6,
    -14.2,
    -13.8,
    -13.4,
    -13.0,
    -12.6,
    -12.1,
    -11.7,
    -11.3,
    -10.9,
    -10.5,
    -10.1,
    -9.7,
    -9.3,
    -8.8,
    -8.4,
    -8.0,
    -7.6,
    -7.2,
    -6.8,
    -6.3,
    -5.9,
    -5.5,
    -5.0,
    -4.6,
    -4.2,
    -3.8,
    -3.3,
    -2.9,
    -2.5,
    -2.0,
    -1.6,
    -1.1,
    -0.7,
    -0.3,
    0.1,
    0.6,
    1.0,
    1.5,
    1.9,
    2.4,
    2.8,
    3.2,
    3.6,
    4.0,
    4.5,
    4.9,
    5.4,
    5.8,
    6.2,
    6.6,
    7.0,
    7.4,
    7.8,
    8.3,
    8.7,
    9.1,
    9.5,
    9.9,
    10.3,
    10.7,
    11.2,
    11.6,
    12.0,
    12.4,
    12.9,
    13.2,
    13.7,
    14.1,
    14.5,
    15.2,
    15.9,
    16.5,
    17.2,
    17.8,
    18.5,
    19.2,
    19.8,
    20.5,
    21.2,
    21.9,
    22.5,
    23.2,
    23.8,
    24.5,
    24.5,
];

/// A stereo channel sits this far below a mono one at the same level.
const STEREO_OFFSET_DB: f32 = -8.9;

/// MASTER's gain at each 32-count ADC position from 0 to 1024 (read as
/// 1023), in dB from its centre; silent at 0.
const MASTER_DB: [f32; 33] = [
    f32::NEG_INFINITY,
    -59.58,
    -39.58,
    -28.29,
    -25.71,
    -23.13,
    -20.55,
    -17.97,
    -15.39,
    -12.81,
    -10.23,
    -8.33,
    -6.67,
    -4.98,
    -3.33,
    -1.67,
    0.0,
    1.73,
    3.46,
    5.20,
    6.94,
    8.68,
    10.42,
    12.08,
    13.78,
    15.42,
    17.08,
    18.75,
    20.42,
    23.08,
    25.75,
    28.17,
    28.40,
];

/// The number of mono input channels; the rest are stereo.
pub const MONO_CHANNELS: usize = 4;

pub fn amplitude(db: f32) -> f32 {
    if db == f32::NEG_INFINITY {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// Channel `channel`'s linear gain at fader `level`.
pub fn channel_gain(channel: usize, level: u8) -> f32 {
    let db = MONO_FADER_DB[usize::from(level.min(127))];
    amplitude(if channel < MONO_CHANNELS {
        db
    } else {
        db + STEREO_OFFSET_DB
    })
}

/// MASTER's linear gain at ADC reading `adc`, between the measured
/// positions in dB.
pub fn master_gain(adc: u16) -> f32 {
    let position = f32::from(adc.min(1023)) / 32.0;
    let below = position.floor() as usize;
    if below == 0 && position < 1.0 {
        return amplitude(MASTER_DB[1]) * position;
    }
    let above = (below + 1).min(MASTER_DB.len() - 1);
    let fraction = position - below as f32;
    amplitude(MASTER_DB[below] + (MASTER_DB[above] - MASTER_DB[below]) * fraction)
}

/// A sound pad's level in dB above its WAV, with both knobs at their top,
/// is its pad level minus 19, silent at 0. Measured in QEMU.
const PAD_LEVEL_OFFSET_DB: f32 = -19.0;

/// The SOUND PAD knob in dB below its top at ADC readings, silent at 0.
/// Measured in QEMU.
const SOUND_PAD_KNOB_DB: [(u16, f32); 7] = [
    (128, -47.3),
    (256, -40.2),
    (384, -33.2),
    (640, -19.7),
    (768, -12.9),
    (896, -6.3),
    (1023, 0.0),
];

/// MASTER on the sound pads' path, in dB below its top, silent at 0: not
/// the curve the channels take. Measured in QEMU.
const PAD_MASTER_DB: [(u16, f32); 10] = [
    (128, -56.1),
    (256, -45.8),
    (384, -37.1),
    (480, -32.1),
    (512, -30.4),
    (640, -23.5),
    (768, -16.7),
    (896, -10.0),
    (992, -2.0),
    (1023, 0.0),
];

/// `curve`'s dB at ADC reading `adc`, between its points; `None` at 0.
fn knob_db(curve: &[(u16, f32)], adc: u16) -> Option<f32> {
    let adc = adc.min(1023);
    if adc == 0 {
        return None;
    }
    let above = curve
        .iter()
        .position(|(at, _)| *at >= adc)
        .unwrap_or(0)
        .max(1);
    let ((low, low_db), (high, high_db)) = (curve[above - 1], curve[above]);
    Some(low_db + (high_db - low_db) * (f32::from(adc) - f32::from(low)) / f32::from(high - low))
}

/// A sound pad's linear gain at pad level `level` (0-59), with the SOUND
/// PAD and MASTER knobs at ADC readings `(pad, master)`.
pub fn pad_gain(level: u8, (pad, master): (u16, u16)) -> f32 {
    let knobs_db = knob_db(&SOUND_PAD_KNOB_DB, pad)
        .zip(knob_db(&PAD_MASTER_DB, master))
        .map(|(pad, master)| pad + master);
    match knobs_db {
        Some(db) if level > 0 => amplitude(f32::from(level.min(59)) + PAD_LEVEL_OFFSET_DB + db),
        _ => 0.0,
    }
}

/// One output frame from each channel's source frame and linear gain: mono
/// channels mix their source down and feed both sides alike. `pads` joins
/// after MASTER.
pub fn frame(sources: &[(f32, f32)], gains: &[f32], master: f32, pads: (f32, f32)) -> (f32, f32) {
    let (mut left, mut right) = (0.0, 0.0);
    for (channel, ((source_left, source_right), gain)) in sources.iter().zip(gains).enumerate() {
        if channel < MONO_CHANNELS {
            let mono = (source_left + source_right) / 2.0 * gain;
            left += mono;
            right += mono;
        } else {
            left += source_left * gain;
            right += source_right * gain;
        }
    }
    (
        (left * master + pads.0).clamp(-1.0, 1.0),
        (right * master + pads.1).clamp(-1.0, 1.0),
    )
}

/// The recorder's gain from a channel's source to its track, before the
/// fader, in dB: QEMU's takes put a mono channel 15 dB and a stereo one 6 dB
/// above the source.
pub const MONO_RECORD_DB: f32 = 15.0;
pub const STEREO_RECORD_DB: f32 = 6.0;

/// The mixer strips' signals before their faders, in strip order (a stereo
/// channel's left, then right): what the recorder's tracks take, and what
/// the live mixer's input planes hold, as QEMU's looper records them.
pub fn pre_fader(sources: &[(f32, f32)]) -> impl Iterator<Item = f32> + '_ {
    let (mono, stereo) = (amplitude(MONO_RECORD_DB), amplitude(STEREO_RECORD_DB));
    sources
        .iter()
        .enumerate()
        .flat_map(move |(channel, (left, right))| {
            if channel < MONO_CHANNELS {
                vec![(left + right) / 2.0 * mono]
            } else {
                vec![left * stereo, right * stereo]
            }
        })
}

/// The live mixer's output planes join the main mix this far down, before
/// MASTER: QEMU plays the looper's full-level parts 10.42 dB below their
/// samples with MASTER at its centre.
pub const LIVE_OUTPUT_DB: f32 = -10.42;

pub fn live_output_gain() -> f32 {
    amplitude(LIVE_OUTPUT_DB)
}

/// Append one frame to each track: the channels before their faders, then
/// the main mix, after MASTER as QEMU's takes have it.
pub fn record(sources: &[(f32, f32)], gains: &[f32], master: f32, tracks: &mut [Vec<f32>]) {
    let mut strips = pre_fader(sources);
    for (channel, track) in tracks.iter_mut().enumerate().take(sources.len()) {
        let samples = if channel < MONO_CHANNELS { 1 } else { 2 };
        track.extend(
            strips
                .by_ref()
                .take(samples)
                .map(|sample| sample.clamp(-1.0, 1.0)),
        );
    }
    let (left, right) = frame(sources, gains, master, (0.0, 0.0));
    let master = &mut tracks[sources.len()];
    master.push(left);
    master.push(right);
}

/// A track frame back at the level of the source that recorded it, so it
/// plays through the channel as live input does.
pub fn from_track(channel: usize, (left, right): (f32, f32)) -> (f32, f32) {
    let gain = amplitude(if channel < MONO_CHANNELS {
        -MONO_RECORD_DB
    } else {
        -STEREO_RECORD_DB
    });
    (left * gain, right * gain)
}

/// A bounce sits this far above the main mix with MASTER at its centre,
/// whatever MASTER's position: QEMU's bounces measure track + fader - 4.55 dB.
const BOUNCE_DB: f32 = 10.45;

/// One bounced frame from each channel's source-level track frame.
pub fn bounce_frame(sources: &[(f32, f32)], gains: &[f32]) -> (f32, f32) {
    frame(sources, gains, amplitude(BOUNCE_DB), (0.0, 0.0))
}

/// A frame as the raw capture stores it: signed 32-bit little-endian words,
/// left then right.
pub fn capture_bytes((left, right): (f32, f32)) -> [u8; 8] {
    let word = |sample: f32| {
        ((f64::from(sample) * 2147483648.0).clamp(-2147483648.0, 2147483647.0) as i32).to_le_bytes()
    };
    let (l, r) = (word(left), word(right));
    [l[0], l[1], l[2], l[3], r[0], r[1], r[2], r[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(gain: f32) -> f32 {
        20.0 * gain.log10()
    }

    #[test]
    fn pad_levels() {
        // QEMU's pad cases: level 49 before the knobs move plays 30 dB up;
        // level 30 with both knobs up at 11 dB; level 20 with SOUND PAD up
        // and MASTER at 768 at -15.7 dB, and with both at rest at -55.8 dB.
        // QEMU played a 0.5 tone at pad level 49 at -32.9 dB with both knobs
        // where the panel starts them.
        assert!((db(0.5 * pad_gain(49, (512, 512))) + 32.9).abs() < 0.2);
        assert!((db(pad_gain(30, (1023, 1023))) - 11.0).abs() < 0.05);
        assert!((db(pad_gain(20, (1023, 768))) + 15.7).abs() < 0.05);
        assert!((db(pad_gain(20, (512, 512))) + 55.8).abs() < 0.2);
        assert_eq!(pad_gain(0, (1023, 1023)), 0.0);
        assert_eq!(pad_gain(49, (0, 1023)), 0.0);
    }

    #[test]
    fn audio_input_levels() {
        // The audio-input case: level 30, MASTER eight steps up.
        let master = master_gain(768);
        // A 0.004 tone (-48 dB) on a mono channel, 0.02 (-34 dB) on a stereo one.
        assert!((db(channel_gain(0, 30) * master) - 48.0 + 56.3).abs() < 0.3);
        assert!((db(channel_gain(4, 30) * master) - 34.0 + 51.1).abs() < 0.3);
        assert_eq!(channel_gain(0, 0), 0.0);
        assert_eq!(master_gain(0), 0.0);
        assert!((db(master_gain(512))).abs() < 1e-4);
    }
}
