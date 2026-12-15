//! Offline audio preparation and measurements; no control socket is required.
use l6ctl::audio_analysis;
use serde_json::{Value, json};
use std::fs;

#[derive(clap::Subcommand)]
pub enum Command {
    Prepare {
        source: String,
        directory: String,
        channel: u32,
    },
    Inspect {
        source: String,
    },
    Compare {
        source: String,
        captured: String,
    },
    Tone {
        captured: String,
        hz: f64,
        rate: f64,
    },
}

fn capture(path: &str) -> Result<Vec<[f64; 2]>, String> {
    let bytes = fs::read(path).map_err(|error| format!("cannot read capture {path}: {error}"))?;
    if bytes.is_empty() || bytes.len() % 8 != 0 {
        return Err("capture must contain complete stereo S32LE frames".into());
    }
    Ok(audio_analysis::decode_capture(&bytes))
}

pub fn execute(command: Command) -> Result<Value, String> {
    match command {
        Command::Prepare {
            source,
            directory,
            channel,
        } => {
            if !(1..=8).contains(&channel) {
                return Err("audio channel must be 1..8".into());
            }
            let directory = std::path::Path::new(&directory);
            l6ctl::audio_input::prepare(directory, channel, std::path::Path::new(&source))
                .map_err(|error| error.to_string())?;
            Ok(
                json!({"channel": channel, "prepared_path": l6ctl::audio_input::channel_path(directory, channel)}),
            )
        }
        Command::Inspect { source } => {
            let bytes = fs::read(&source)
                .map_err(|error| format!("cannot read source {source}: {error}"))?;
            l6ctl::validate_complete_wav(&bytes)?;
            let frames = audio_analysis::decode_wav(&bytes)?;
            Ok(json!({"complete":true,"bytes":bytes.len(),"frames":frames.len()}))
        }
        Command::Compare { source, captured } => {
            let bytes = fs::read(&source)
                .map_err(|error| format!("cannot read source {source}: {error}"))?;
            let frames = audio_analysis::decode_wav(&bytes)?;
            let comparison = audio_analysis::compare(&frames, &capture(&captured)?)?;
            serde_json::to_value(comparison).map_err(|error| error.to_string())
        }
        Command::Tone { captured, hz, rate } => {
            if !hz.is_finite() || !rate.is_finite() || hz <= 0.0 || rate <= 0.0 || hz > rate / 2.0 {
                return Err("frequency and rate must be finite and positive; frequency must not exceed Nyquist".into());
            }
            let frames = capture(&captured)?;
            Ok(
                json!({"frequency_hz":hz,"sample_rate_hz":rate,"frames":frames.len(),"levels_dbfs":audio_analysis::tone_levels_db(&frames, hz, rate)}),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[String]) -> Result<Value, String> {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(subcommand)]
            command: Command,
        }
        let cli =
            Cli::try_parse_from(std::iter::once("audio").chain(args.iter().map(String::as_str)))
                .map_err(|error| error.to_string())?;
        execute(cli.command)
    }

    #[test]
    fn compares_files_and_reports_tone_levels() {
        let path = std::env::temp_dir().join(format!("l6ctl-audio-test-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        let source = path.join("source.wav");
        let raw = path.join("capture.s32le");
        let samples: Vec<i16> = (0..480)
            .map(|i| ((std::f64::consts::TAU * i as f64 / 48.0).sin() * 12000.0) as i16)
            .collect();
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(48000u32.to_le_bytes());
        wav.extend(96000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(((samples.len() * 2) as u32).to_le_bytes());
        let mut captured = Vec::new();
        for sample in samples {
            wav.extend(sample.to_le_bytes());
            let value = (i32::from(sample) << 16).to_le_bytes();
            captured.extend(value);
            captured.extend(value);
        }
        let riff_len = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&riff_len.to_le_bytes());
        fs::write(&source, wav).unwrap();
        fs::write(&raw, captured).unwrap();
        let inspected = run(&["inspect".into(), source.to_str().unwrap().into()]).unwrap();
        assert_eq!(
            (
                inspected["complete"].as_bool(),
                inspected["frames"].as_u64()
            ),
            (Some(true), Some(480))
        );
        let prepared = run(&[
            "prepare".into(),
            source.to_str().unwrap().into(),
            path.to_str().unwrap().into(),
            "2".into(),
        ])
        .unwrap();
        assert_eq!(prepared["channel"], 2);
        let bytes = fs::read(path.join("channel-2.f32")).unwrap();
        assert_eq!(bytes.len(), 480 * 8);

        let source = source.to_str().unwrap().to_owned();
        let raw = raw.to_str().unwrap().to_owned();
        let result = run(&["compare".into(), source, raw.clone()]).unwrap();
        assert_eq!(result["offset_frames"], 0);
        assert!(result["residual_db"].as_f64().unwrap() < -100.0);
        let tone = run(&["tone".into(), raw, "1000".into(), "48000".into()]).unwrap();
        assert_eq!(tone["frames"], 480);
        assert!(tone["levels_dbfs"][0].as_f64().unwrap() > -10.0);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn validates_arguments_before_opening_capture() {
        assert!(run(&[]).unwrap_err().contains("Usage:"));
        assert!(
            run(&[
                "tone".into(),
                "missing".into(),
                "NaN".into(),
                "48000".into()
            ])
            .unwrap_err()
            .contains("finite")
        );
        assert!(
            run(&[
                "tone".into(),
                "missing".into(),
                "25000".into(),
                "48000".into()
            ])
            .unwrap_err()
            .contains("Nyquist")
        );
    }
}
