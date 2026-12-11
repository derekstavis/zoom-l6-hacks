//! Sending MIDI into a recording and checking the MIDI files a recorder take
//! leaves on the card.
use super::*;
use crate::scenario::{MidiSendPort, RecordedMidiEvent};
use l6ctl::midi::MidiSession;

/// Ports opened by `midi-send`, kept for the rest of the case.
#[derive(Default)]
pub(super) struct Ports {
    din: Option<MidiSession>,
    usb: Option<MidiSession>,
}

impl Ports {
    /// Release both sessions, as a guest restart requires.
    pub(super) fn release(&mut self) {
        for mut session in [self.din.take(), self.usb.take()].into_iter().flatten() {
            session.release();
        }
    }
}

impl Drop for Ports {
    fn drop(&mut self) {
        self.release();
    }
}

/// A parsed single-track Standard MIDI File.
#[derive(Debug, PartialEq)]
pub(super) struct MidiFile {
    pub division: u16,
    pub track_name: Option<String>,
    pub tempo: Option<u32>,
    /// Channel messages with their absolute tick.
    pub events: Vec<(u64, Vec<u8>)>,
    /// Text events, such as the recorder's dropped-message note.
    pub texts: Vec<String>,
    pub end: u64,
}

fn variable_length(data: &[u8], at: &mut usize) -> Result<u64, String> {
    let mut value = 0u64;
    for _ in 0..4 {
        let byte = *data.get(*at).ok_or("truncated variable-length value")?;
        *at += 1;
        value = (value << 7) | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("variable-length value longer than four bytes".into())
}

/// Parses a format 0 file with one track, requiring exact chunk lengths and
/// an End of Track as the last event.
pub(super) fn parse_midi_file(data: &[u8]) -> Result<MidiFile, String> {
    let header = data.get(..14).ok_or("file shorter than its header chunk")?;
    if &header[..8] != b"MThd\0\0\0\x06" {
        return Err("missing MThd header of length 6".into());
    }
    let format = u16::from_be_bytes([header[8], header[9]]);
    let tracks = u16::from_be_bytes([header[10], header[11]]);
    let division = u16::from_be_bytes([header[12], header[13]]);
    if format != 0 || tracks != 1 {
        return Err(format!(
            "expected format 0 with one track, got format {format} with {tracks}"
        ));
    }
    if division == 0 || division & 0x8000 != 0 {
        return Err(format!(
            "expected ticks per quarter note, got division {division:#06x}"
        ));
    }
    let chunk = data.get(14..22).ok_or("missing MTrk chunk")?;
    if &chunk[..4] != b"MTrk" {
        return Err("missing MTrk chunk".into());
    }
    let length = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
    if data.len() != 22 + length {
        return Err(format!(
            "MTrk length {length} does not match the {} bytes after it",
            data.len() - 22
        ));
    }
    let track = &data[22..];
    let mut file = MidiFile {
        division,
        track_name: None,
        tempo: None,
        events: Vec::new(),
        texts: Vec::new(),
        end: 0,
    };
    let mut at = 0;
    let mut tick = 0u64;
    let mut ended = false;
    while at < track.len() {
        if ended {
            return Err("data after End of Track".into());
        }
        tick += variable_length(track, &mut at)?;
        let status = *track.get(at).ok_or("truncated event")?;
        at += 1;
        match status {
            0xff => {
                let kind = *track.get(at).ok_or("truncated meta event")?;
                at += 1;
                let length = variable_length(track, &mut at)? as usize;
                let body = track.get(at..at + length).ok_or("truncated meta event")?;
                at += length;
                match kind {
                    0x01 => file.texts.push(String::from_utf8_lossy(body).into_owned()),
                    0x03 => file.track_name = Some(String::from_utf8_lossy(body).into_owned()),
                    0x51 if length == 3 => {
                        file.tempo = Some(u32::from_be_bytes([0, body[0], body[1], body[2]]))
                    }
                    0x2f if length == 0 => {
                        ended = true;
                        file.end = tick;
                    }
                    _ => {}
                }
            }
            0x80..=0xef => {
                let size = if (0xc0..=0xdf).contains(&status) {
                    1
                } else {
                    2
                };
                let body = track
                    .get(at..at + size)
                    .ok_or("truncated channel message")?;
                if body.iter().any(|byte| *byte > 0x7f) {
                    return Err(format!("status byte inside channel message at tick {tick}"));
                }
                at += size;
                let mut message = vec![status];
                message.extend_from_slice(body);
                file.events.push((tick, message));
            }
            other => return Err(format!("unexpected status {other:#04x} at tick {tick}")),
        }
    }
    if !ended {
        return Err("missing End of Track".into());
    }
    Ok(file)
}

/// Milliseconds of `tick` for a file whose tick is one sample at
/// `division * 2` Hz (120 BPM, 500,000 µs per quarter note).
fn tick_ms(file: &MidiFile, tick: u64) -> f64 {
    tick as f64 * 1000.0 / (f64::from(file.division) * 2.0)
}

/// Compares a parsed file with the scenario's expectations.
pub(super) fn check_midi_file(
    file: &MidiFile,
    track_name: Option<&str>,
    events: &[RecordedMidiEvent],
    duration_samples: Option<u64>,
) -> Result<Value, String> {
    if file.tempo != Some(500_000) {
        return Err(format!("expected tempo 500000, got {:?}", file.tempo));
    }
    if let Some(name) = track_name
        && file.track_name.as_deref() != Some(name)
    {
        return Err(format!(
            "expected track name {name:?}, got {:?}",
            file.track_name
        ));
    }
    let recorded = file
        .events
        .iter()
        .map(|(_, bytes)| bytes.clone())
        .collect::<Vec<_>>();
    let matches = recorded.len() == events.len()
        && recorded.iter().zip(events).all(|(bytes, event)| {
            if event.prefix {
                bytes.starts_with(&event.bytes)
            } else {
                *bytes == event.bytes
            }
        });
    if !matches {
        let expected = events
            .iter()
            .map(|event| {
                let bytes = event.bytes.iter().map(|byte| format!("{byte:02x}"));
                let mut text = bytes.collect::<Vec<_>>().join(", ");
                if event.prefix {
                    text.push_str(", ..");
                }
                format!("[{text}]")
            })
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "expected messages [{expected}], recorded {recorded:02x?}"
        ));
    }
    for ((tick, bytes), event) in file.events.iter().zip(events) {
        let ms = tick_ms(file, *tick);
        if event.min_ms.is_some_and(|min| ms < f64::from(min))
            || event.max_ms.is_some_and(|max| ms > f64::from(max))
        {
            return Err(format!(
                "message {bytes:02x?} at {ms:.1} ms is outside {:?}..={:?} ms",
                event.min_ms, event.max_ms
            ));
        }
    }
    if let Some(samples) = duration_samples {
        // The recorder's stop is queued while audio keeps streaming, so allow
        // a quarter second either way.
        let tolerance = u64::from(file.division) / 2;
        if file.end.abs_diff(samples) > tolerance {
            return Err(format!(
                "End of Track at {} samples, the take has {samples}",
                file.end
            ));
        }
    }
    Ok(json!({
        "division": file.division,
        "track_name": file.track_name,
        "events": file.events.iter().map(|(tick, bytes)| json!({
            "ms": (tick_ms(file, *tick) * 10.0).round() / 10.0,
            "bytes": bytes,
        })).collect::<Vec<_>>(),
        "texts": file.texts,
        "end_ms": (tick_ms(file, file.end) * 10.0).round() / 10.0,
    }))
}

/// Sample frames in a recorded WAV's data chunk.
fn wav_frames(bytes: &[u8]) -> Result<u64, String> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err("not a RIFF WAVE file".into());
    }
    let mut at = 12;
    let mut block_align = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = at + 8;
        if id == b"fmt " {
            let align = bytes
                .get(body + 12..body + 14)
                .ok_or("truncated fmt chunk")?;
            block_align = Some(u16::from_le_bytes([align[0], align[1]]));
        } else if id == b"data" {
            let align = block_align
                .filter(|align| *align > 0)
                .ok_or("data before fmt")?;
            return Ok(size as u64 / u64::from(align));
        }
        at = body + size + (size & 1);
    }
    Err("no data chunk".into())
}

impl State {
    pub(super) fn run_midi_send(
        &mut self,
        session: &Session,
        port: MidiSendPort,
        bytes: &[u8],
        guest_timeout_ms: u32,
        wall_timeout_s: u64,
    ) -> Result<Value, Box<dyn std::error::Error>> {
        let started = Instant::now();
        let deadline = started + Duration::from_secs(wall_timeout_s);
        let control = session.control();
        let endpoint = match port {
            MidiSendPort::Din => {
                if self.midi_recorder.din.is_none() {
                    control.connect_din()?;
                    let endpoint = l6max_host::host_midi::endpoint_name(
                        &l6max_host::host_midi::din_port_name_for_model_with_namespace(
                            session.model(),
                            midi_namespace().as_deref(),
                        ),
                    );
                    let din = loop {
                        match MidiSession::connect_native(&endpoint) {
                            Ok(din) => break din,
                            Err(error)
                                if error.contains("missing native MIDI")
                                    && Instant::now() < deadline =>
                            {
                                session.poll()?;
                                thread::sleep(Duration::from_millis(25));
                            }
                            Err(error) => return Err(error.into()),
                        }
                    };
                    self.midi_recorder.din = Some(din);
                }
                "din"
            }
            MidiSendPort::Usb => {
                if self.midi_recorder.usb.is_none() {
                    // The guest has one USB MIDI host: take it over from an
                    // earlier step's retained session, as `direct-midi-connect`
                    // does, but never in the middle of that step's transaction.
                    if self.midi_round_trip.is_some() || self.midi_sync.is_some() {
                        return Err("cannot send USB MIDI during a MIDI transaction".into());
                    }
                    if self.direct_midi {
                        if let Some(mut previous) = self.native_midi.take() {
                            previous.release();
                        }
                        self.direct_midi = false;
                    }
                    self.release_retained_host_midi();
                    let budget =
                        control.usb_panel_budget(deadline, guest_now(session), guest_timeout_ms)?;
                    let usb = control.direct_midi_before(0, &budget)?;
                    budget.check()?;
                    self.midi_recorder.usb = Some(usb);
                }
                "direct-usb-cable-0"
            }
        };
        let target = match port {
            MidiSendPort::Din => self.midi_recorder.din.as_mut(),
            MidiSendPort::Usb => self.midi_recorder.usb.as_mut(),
        }
        .ok_or("MIDI port unavailable")?;
        target.send_bytes(bytes).map_err(std::io::Error::other)?;
        Ok(json!({"port": endpoint, "bytes": bytes, "guest_ms": guest_now(session)}))
    }

    pub(super) fn run_expect_recorded_midi(
        &mut self,
        session: &Session,
        options: &Options,
        request: RecordedMidiRequest,
        guest_timeout_ms: u32,
        wall_timeout_s: u64,
    ) -> Result<Value, Box<dyn std::error::Error>> {
        const GUEST_TIMEOUT_MS: u32 = 20_000;
        const POLL_INTERVAL_MS: u64 = 100;
        let card = options
            .sd_image
            .as_ref()
            .ok_or("expect-recorded-midi requires an SD card")?;
        let start = guest_now(session);
        let deadline = Instant::now() + Duration::from_secs(wall_timeout_s);
        let guest_limit = guest_timeout_ms.min(GUEST_TIMEOUT_MS);
        loop {
            session.poll()?;
            let status = (|| -> Result<Value, String> {
                let mut volume = sd_image::open(card).map_err(|e| e.to_string())?;
                let project = volume
                    .entries("RECORDER")
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .filter(|entry| entry.directory && !entry.name.starts_with('.'))
                    .map(|entry| entry.name)
                    .max()
                    .ok_or("the card has no recorder project")?;
                let names = volume
                    .entries(&format!("RECORDER/{project}"))
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .map(|entry| entry.name)
                    .collect::<Vec<_>>();
                let found = names
                    .iter()
                    .find(|name| name.eq_ignore_ascii_case(&request.file));
                if !request.present {
                    return match found {
                        Some(name) => Err(format!("RECORDER/{project}/{name} exists")),
                        None => Ok(
                            json!({"project": project, "file": request.file, "present": false, "files": names}),
                        ),
                    };
                }
                let name = found.ok_or_else(|| {
                    format!("RECORDER/{project} has no {}: {names:?}", request.file)
                })?;
                let bytes = volume
                    .read(&format!("RECORDER/{project}/{name}"))
                    .map_err(|e| e.to_string())?;
                let file = parse_midi_file(&bytes).map_err(|error| format!("{name}: {error}"))?;
                let duration = match &request.duration_of {
                    Some(wav) => Some(
                        wav_frames(
                            &volume
                                .read(&format!("RECORDER/{project}/{wav}"))
                                .map_err(|e| e.to_string())?,
                        )
                        .map_err(|error| format!("{wav}: {error}"))?,
                    ),
                    None => None,
                };
                let mut evidence = check_midi_file(
                    &file,
                    request.track_name.as_deref(),
                    &request.events,
                    duration,
                )
                .map_err(|error| format!("{name}: {error}"))?;
                evidence["project"] = json!(project);
                evidence["file"] = json!(name);
                evidence["take_samples"] = json!(duration);
                Ok(evidence)
            })();
            match status {
                Ok(evidence) => break Ok(evidence),
                Err(error)
                    if Instant::now() >= deadline
                        || guest_now(session).wrapping_sub(start) >= guest_limit =>
                {
                    break Err(format!("recorded MIDI check failed: {error}").into());
                }
                Err(_) => thread::sleep(Duration::from_millis(POLL_INTERVAL_MS)),
            }
        }
    }
}

/// The fields of an `expect-recorded-midi` step.
pub(super) struct RecordedMidiRequest {
    pub file: String,
    pub present: bool,
    pub track_name: Option<String>,
    pub events: Vec<RecordedMidiEvent>,
    pub duration_of: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file as the recorder writes it, with 24,000 ticks per quarter note.
    fn sample(events: &[u8], end_delta: &[u8]) -> Vec<u8> {
        let mut track = vec![0, 0xff, 0x03, 7];
        track.extend_from_slice(b"MIDI IN");
        track.extend_from_slice(&[0, 0xff, 0x51, 3, 0x07, 0xa1, 0x20]);
        track.extend_from_slice(events);
        track.extend_from_slice(end_delta);
        track.extend_from_slice(&[0xff, 0x2f, 0]);
        let mut file = b"MThd\0\0\0\x06\0\0\0\x01".to_vec();
        file.extend_from_slice(&24_000u16.to_be_bytes());
        file.extend_from_slice(b"MTrk");
        file.extend_from_slice(&(track.len() as u32).to_be_bytes());
        file.extend_from_slice(&track);
        file
    }

    fn event(bytes: &[u8], min_ms: Option<u32>, max_ms: Option<u32>) -> RecordedMidiEvent {
        RecordedMidiEvent {
            bytes: bytes.to_vec(),
            prefix: false,
            min_ms,
            max_ms,
        }
    }

    #[test]
    fn parses_recorder_files_and_checks_timing() {
        // Note on at 48,000 samples (1 s), note off 24,000 later, end at 2 s.
        let data = sample(
            &[
                0x82, 0xf7, 0x00, 0x90, 60, 100, 0x81, 0xbb, 0x40, 0x80, 60, 0,
            ],
            &[0x81, 0xbb, 0x40],
        );
        let file = parse_midi_file(&data).unwrap();
        assert_eq!(file.track_name.as_deref(), Some("MIDI IN"));
        assert_eq!(
            file.events,
            vec![(48_000, vec![0x90, 60, 100]), (72_000, vec![0x80, 60, 0])]
        );
        assert_eq!(file.end, 96_000);
        let events = [
            event(&[0x90, 60, 100], Some(900), Some(1100)),
            event(&[0x80, 60, 0], Some(1400), None),
        ];
        check_midi_file(&file, Some("MIDI IN"), &events, Some(96_100)).unwrap();
        assert!(check_midi_file(&file, None, &events, Some(80_000)).is_err());
        let late = [event(&[0x90, 60, 100], None, Some(500)), events[1].clone()];
        assert!(check_midi_file(&file, None, &late, None).is_err());
        assert!(check_midi_file(&file, None, &events[..1], None).is_err());
        assert!(check_midi_file(&file, Some("Mixer"), &events, None).is_err());
        let prefix = |bytes: &[u8]| RecordedMidiEvent {
            prefix: true,
            ..event(bytes, None, None)
        };
        check_midi_file(&file, None, &[prefix(&[0x90, 60]), prefix(&[0x80])], None).unwrap();
        assert!(
            check_midi_file(&file, None, &[prefix(&[0x90, 61]), prefix(&[0x80])], None).is_err()
        );
    }

    #[test]
    fn rejects_malformed_files() {
        let good = sample(&[0, 0xc0, 5], &[0]);
        assert_eq!(
            parse_midi_file(&good).unwrap().events,
            vec![(0, vec![0xc0, 5])]
        );
        let mut wrong_length = good.clone();
        wrong_length[21] += 1;
        assert!(parse_midi_file(&wrong_length).is_err());
        let mut unterminated = good.clone();
        unterminated.truncate(unterminated.len() - 3);
        unterminated[21] -= 3;
        assert!(parse_midi_file(&unterminated).is_err());
        let running_status = sample(&[0, 0x90, 60, 100, 0, 62, 100], &[0]);
        assert!(parse_midi_file(&running_status).is_err());
        let mut format1 = good;
        format1[9] = 1;
        assert!(parse_midi_file(&format1).is_err());
    }

    #[test]
    fn counts_wav_frames() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        // PCM, 2 channels, 48 kHz, byte rate, block align 6, 24-bit.
        wav.extend_from_slice(&[1, 0, 2, 0, 0x80, 0xbb, 0, 0, 0, 0, 0, 0, 6, 0, 24, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&60u32.to_le_bytes());
        wav.extend_from_slice(&[0; 60]);
        assert_eq!(wav_frames(&wav).unwrap(), 10);
    }
}
