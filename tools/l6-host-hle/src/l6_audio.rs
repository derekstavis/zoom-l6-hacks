//! The L6's main mix: each input channel through its fader and MUTE to the
//! MASTER output, and what the recorder takes from it. Channels 1-2 are mono
//! and 3-6 stereo, as on the L6max's first four and last four channels, and
//! the L6 follows the L6max's measured laws (`crate::mix`) except that its
//! stereo channels sit lower.
use crate::l6_mixer::{CHANNELS, LEVEL, Mixer};
use crate::mix;

/// Mono channels, the first of the six.
const MONO_CHANNELS: usize = 2;
/// The L6's stereo channels sit this far below the L6max's in QEMU, both
/// in the main mix (a channel at level 127 plays 10 dB above its source
/// with MASTER at its centre) and in takes (a stereo track records at the
/// source's level).
const STEREO_TRIM_DB: f32 = -6.0;

/// Each channel's linear gain into the main mix, MUTE included.
pub fn gains(mixer: &Mixer) -> [f32; CHANNELS] {
    std::array::from_fn(|channel| {
        if mixer.mutes[channel] {
            return 0.0;
        }
        let level = mixer.values[channel][LEVEL];
        if channel < MONO_CHANNELS {
            mix::channel_gain(0, level)
        } else {
            mix::channel_gain(mix::MONO_CHANNELS, level) * mix::amplitude(STEREO_TRIM_DB)
        }
    })
}

/// One output frame from each channel's source frame: mono channels mix
/// their source down and feed both sides alike. `after` joins after MASTER.
pub fn frame(
    sources: &[(f32, f32); CHANNELS],
    gains: &[f32; CHANNELS],
    master: f32,
    after: (f32, f32),
) -> (f32, f32) {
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
        (left * master + after.0).clamp(-1.0, 1.0),
        (right * master + after.1).clamp(-1.0, 1.0),
    )
}

/// Append one frame to each of a take's tracks: the channels before their
/// faders, then the main mix after MASTER.
pub fn record(sources: &[(f32, f32); CHANNELS], mixed: (f32, f32), tracks: &mut [Vec<f32>]) {
    let mono = mix::amplitude(mix::MONO_RECORD_DB);
    let stereo = mix::amplitude(mix::STEREO_RECORD_DB + STEREO_TRIM_DB);
    for (channel, ((left, right), track)) in sources.iter().zip(tracks.iter_mut()).enumerate() {
        if channel < MONO_CHANNELS {
            track.push(((left + right) / 2.0 * mono).clamp(-1.0, 1.0));
        } else {
            track.push((left * stereo).clamp(-1.0, 1.0));
            track.push((right * stereo).clamp(-1.0, 1.0));
        }
    }
    let master = &mut tracks[CHANNELS];
    master.push(mixed.0);
    master.push(mixed.1);
}

/// A frame's USB capture lanes: the main mix, then each channel as the
/// recorder takes it.
pub fn capture_lanes(
    sources: &[(f32, f32); CHANNELS],
    mixed: (f32, f32),
) -> [f32; crate::usb_audio::CAPTURE_LANES] {
    let mut tracks = vec![Vec::new(); CHANNELS + 1];
    record(sources, mixed, &mut tracks);
    let mut lanes = [0.0; crate::usb_audio::CAPTURE_LANES];
    lanes[0] = mixed.0;
    lanes[1] = mixed.1;
    for (lane, sample) in lanes[2..]
        .iter_mut()
        .zip(tracks[..CHANNELS].iter().flatten())
    {
        *lane = *sample;
    }
    lanes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(gain: f32) -> f32 {
        20.0 * gain.log10()
    }

    #[test]
    fn audio_input_levels() {
        // The L6 audio-input case: every channel at level 127, MASTER at
        // its centre. A 0.0004 tone on channel 1 plays at -44 dB, 0.05 on
        // channel 2 at -1.5 dB, and 0.002 on a stereo channel at -44 dB.
        let mut mixer = Mixer::default();
        for values in &mut mixer.values {
            values[LEVEL] = 127;
        }
        let gains = gains(&mixer);
        let master = mix::master_gain(512);
        assert!((db(0.0004 * gains[0] * master) + 44.0).abs() < 1.0);
        assert!((db(0.05 * gains[1] * master) + 1.5).abs() < 1.0);
        assert!((db(0.002 * gains[2] * master) + 44.0).abs() < 1.0);
    }

    #[test]
    fn takes_record_before_the_faders() {
        // The audio-input-record case: 0.0004 on channel 1 records at
        // -53 dB, 0.002 on a stereo channel at -54 dB.
        let mut tracks = vec![Vec::new(); CHANNELS + 1];
        let mut sources = [(0.0, 0.0); CHANNELS];
        sources[0] = (0.0004, 0.0004);
        sources[2] = (0.002, 0.002);
        record(&sources, (0.0, 0.0), &mut tracks);
        assert!((db(tracks[0][0]) + 53.0).abs() < 0.5);
        assert!((db(tracks[2][0]) + 54.0).abs() < 0.5);
        assert_eq!(tracks[CHANNELS].len(), 2);
    }
}
