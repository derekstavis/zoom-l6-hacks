//! Compare a stereo render with captured upstream output. Setting the effect's
//! reference environment variable also checks every sample against a fresh run.
use std::io::{BufWriter, Write};
use std::process::{Command, Stdio};

pub fn check_stereo_render(
    reference_env: &str,
    reference_args: &[&str],
    window_frames: usize,
    hashes: &[u64],
    input: fn(usize) -> [f32; 2],
    mut process: impl FnMut(usize, f32, f32) -> (f32, f32),
) {
    let frames = window_frames * hashes.len();
    let reference = std::env::var_os(reference_env).map(|path| {
        let mut child = Command::new(&path)
            .arg("--stereo")
            .args(reference_args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap_or_else(|err| panic!("failed to start {path:?}: {err}"));
        let mut stdin = BufWriter::new(child.stdin.take().unwrap());
        // Drain stdout while sending input so neither pipe can block the other.
        let writer = std::thread::spawn(move || {
            for sample in (0..frames).flat_map(input) {
                stdin.write_all(&sample.to_le_bytes()).unwrap();
            }
            stdin.flush().unwrap();
        });
        let output = child.wait_with_output().unwrap();
        writer.join().unwrap();
        assert!(
            output.status.success(),
            "{path:?} exited with {}",
            output.status
        );
        assert_eq!(output.stdout.len(), frames * 8, "reference byte count");
        output.stdout
    });
    for (window, &expected) in hashes.iter().enumerate() {
        // FNV-1a over interleaved little-endian float bytes for each window.
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for frame in window * window_frames..(window + 1) * window_frames {
            let [left, right] = input(frame);
            let (left, right) = process(frame, left, right);
            for (channel, sample) in [left, right].into_iter().enumerate() {
                let bytes = sample.to_le_bytes();
                if let Some(reference) = &reference {
                    let offset = frame * 8 + channel * 4;
                    assert_eq!(
                        bytes,
                        reference[offset..offset + 4],
                        "frame {frame}, channel {channel}"
                    );
                }
                for byte in bytes {
                    hash = (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        assert_eq!(hash, expected, "window {window} ({reference_env})");
    }
}
