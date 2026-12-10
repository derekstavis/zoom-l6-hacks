//! Exercise the whole USB OUT → mixer → USB IN path on the guest's audio clock.
use l6ctl::OwnedControl;
use l6max_host::{
    audio_analysis::{compare_with_fractional_delay, decode_capture, decode_wav},
    usb::Budget,
};
use serde_json::{Value, json};
use std::{f64::consts::TAU, fs, path::Path};

const MICROFRAMES_PER_SECOND: usize = 8000;
const STEREO_MICROFRAMES: u16 = 7200;
const MULTITRACK_MICROFRAMES: u16 = 1200;
const FRAME_BYTES: usize = 8;

fn wav(rate: u32, encoding: u16, data: &[u8]) -> Vec<u8> {
    let size = data.len() as u32;
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend(b"RIFF");
    wav.extend((36 + size).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend(encoding.to_le_bytes());
    wav.extend(2_u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 8).to_le_bytes());
    wav.extend(8_u16.to_le_bytes());
    wav.extend(32_u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(size.to_le_bytes());
    wav.extend(data);
    wav
}

fn stimulus(rate: u32, milliseconds: u32) -> Vec<u8> {
    // Different nonperiodic signals on both channels so swaps, collapsed
    // stereo, shifted clocks and repeated blocks all fail the comparison.
    let seconds = f64::from(milliseconds) / 1000.;
    let samples = rate * milliseconds / 1000;
    let data: Vec<_> = (0..samples)
        .flat_map(|frame| {
            let t = f64::from(frame) / f64::from(rate);
            let envelope = (t / 0.008).min(1.).min((seconds - t) / 0.008);
            [
                0.055 * envelope * (TAU * t * (230. + 1200. * t)).sin(),
                0.043 * envelope * (TAU * t * (1021. - 900. * t)).sin(),
            ]
            .into_iter()
            .flat_map(|sample| (sample as f32).to_le_bytes())
        })
        .collect();
    wav(rate, 3, &data)
}

fn packets(
    rate: usize,
    source: &[[f64; 2]],
    float: bool,
    microframes: u16,
    preroll: usize,
    output_channels: usize,
) -> Vec<Vec<u8>> {
    (0..usize::from(microframes))
        .map(|microframe| {
            let start = microframe * rate / MICROFRAMES_PER_SECOND;
            let end = (microframe + 1) * rate / MICROFRAMES_PER_SECOND;
            (start..end)
                .flat_map(|frame| {
                    frame
                        .checked_sub(preroll)
                        .and_then(|index| source.get(index))
                        .copied()
                        .unwrap_or([0.; 2])
                        // UAC uses 24 valid bits in a 32-bit little-endian slot.
                        .into_iter()
                        .chain(std::iter::repeat_n(0., output_channels - 2))
                        .flat_map(|sample| {
                            if float {
                                (sample as f32).to_le_bytes()
                            } else {
                                (((sample * 8388608.).round() as i32) << 8).to_le_bytes()
                            }
                        })
                })
                .collect()
        })
        .collect()
}

pub(super) fn roundtrip(
    control: &OwnedControl<'_>,
    budget: &Budget,
    logs: &Path,
    rate: u32,
    float: bool,
    capture_channels: u16,
    expect_silence: bool,
) -> Result<Value, String> {
    let kind = if expect_silence { "muted" } else { "roundtrip" };
    let encoding = if float { "float" } else { "pcm" };
    let stereo = capture_channels == 2;
    let (layout, microframes, output_channels, signal_ms, lead_ms) = if stereo {
        ("stereo", STEREO_MICROFRAMES, 2, 300, 200)
    } else {
        // The transport caps each reply at 512 KiB. A full-width frame has
        // up to 14 lanes, so use a short burst with a smaller chirp.
        ("multitrack", MULTITRACK_MICROFRAMES, 4, 70, 35)
    };
    let prefix = format!("usb-audio-{rate}-{encoding}-{layout}-{kind}");
    let input = stimulus(rate, signal_ms);
    fs::write(logs.join(format!("{prefix}-input.wav")), &input).map_err(|e| e.to_string())?;
    let source = decode_wav(&input)?;
    let packets = packets(
        rate as usize,
        &source,
        float,
        microframes,
        rate as usize * lead_ms / 1000,
        output_channels,
    );
    let capture_frame_bytes = usize::from(capture_channels) * 4;
    // L6 starts its multitrack frame with the master. L6max puts it last.
    let master_offset = if capture_channels == 14 {
        capture_frame_bytes - FRAME_BYTES
    } else {
        0
    };
    let transfer = control
        .usb_iso_before(
            microframes,
            Some((0x81, capture_channels * 4 * 7)),
            Some((2, &packets)),
            budget,
        )
        .map_err(|e| format!("duplex USB audio: {e}"))?;
    let mut capture = Vec::new();
    let mut out_errors = 0;
    let mut in_errors = 0;
    for frame in transfer {
        out_errors += usize::from(frame.out_status != 0);
        match frame.input {
            Ok(bytes)
                if bytes.len() == 6 * capture_frame_bytes
                    || (rate == 44100 && bytes.len() == 5 * capture_frame_bytes) =>
            {
                for frame in bytes.chunks_exact(capture_frame_bytes) {
                    capture.extend(&frame[master_offset..master_offset + FRAME_BYTES]);
                }
            }
            Ok(bytes) if bytes.is_empty() => in_errors += 1,
            Ok(bytes) => {
                return Err(format!(
                    "unexpected USB {layout} packet size at {rate} Hz: {} bytes",
                    bytes.len()
                ));
            }
            Err(_) => in_errors += 1,
        }
    }
    let output = wav(rate, if float { 3 } else { 1 }, &capture);
    fs::write(logs.join(format!("{prefix}-output.wav")), &output).map_err(|e| e.to_string())?;
    let captured = if float {
        decode_wav(&output)?
    } else {
        decode_capture(&capture)
    };
    if captured.iter().flatten().any(|sample| !sample.is_finite()) {
        return Err("USB capture contains a non-finite sample".into());
    }
    let expected = usize::from(microframes) * rate as usize / MICROFRAMES_PER_SECOND;
    let stats = json!({
        "sample_rate": rate,
        "microframes": microframes,
        "capture_channels": capture_channels,
        "out_errors": out_errors,
        "in_errors_or_empty": in_errors,
        "capture_frames": captured.len(),
        "expected_frames": expected,
    });
    fs::write(
        logs.join(format!("{prefix}-packets.json")),
        stats.to_string(),
    )
    .map_err(|e| e.to_string())?;
    if out_errors > 24 || in_errors > 24 || captured.len().abs_diff(expected) > 144 {
        return Err(format!("unstable USB audio cadence: {stats}"));
    }
    if expect_silence {
        let peak = captured
            .iter()
            .flatten()
            .fold(0.0_f64, |peak, s| peak.max(s.abs()));
        if peak > 0.001 {
            return Err(format!(
                "USB playback leaked into USB capture (peak {peak:.6})"
            ));
        }
        return Ok(json!({ "packets": stats, "peak": peak }));
    }
    let (result, fractional_delay) = compare_with_fractional_delay(&source, &captured)?;
    let comparison = json!({ "comparison": result, "fractional_delay_frames": fractional_delay });
    fs::write(
        logs.join(format!("{prefix}-comparison.json")),
        serde_json::to_vec_pretty(&comparison).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if result.residual_db > -28.
        || result
            .gains
            .iter()
            .any(|gain| !(0.04..=8.).contains(&gain.abs()))
    {
        return Err(format!("USB audio did not match the input WAV: {result:?}"));
    }
    Ok(json!({ "packets": stats, "waveform": comparison }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packetization_preserves_pcm_frames_at_both_rates() {
        for rate in [44100, 48000] {
            let source = decode_wav(&stimulus(rate, 300)).unwrap();
            let packets = packets(
                rate as usize,
                &source,
                false,
                STEREO_MICROFRAMES,
                rate as usize / 5,
                2,
            );
            assert_eq!(packets.len(), usize::from(STEREO_MICROFRAMES));
            assert!(packets.iter().all(|packet| matches!(packet.len(), 40 | 48)));
            let data: Vec<_> = packets.into_iter().flatten().collect();
            let pcm = decode_capture(&data);
            assert_eq!(pcm.len(), rate as usize * 9 / 10);
            let result = l6max_host::audio_analysis::compare(&source, &pcm).unwrap();
            assert_eq!(result.offset_frames, rate as usize / 5);
            assert!(result.residual_db < -110.);
        }
    }
}
