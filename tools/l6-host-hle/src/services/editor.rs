//! The L6 Editor session on USB MIDI cable 2: identity, the global setting
//! dump and parameter changes, as the editor MIDI protocol page describes
//! them, and the factory session's queries, as QEMU answers them. Replies
//! leave through `usb_midi_queue_send`, as the device's do.
use super::Call;
use crate::Error;
use crate::machine::State;
use crate::memory::Guest;
use crate::mixer::Parameter;
use firmware_api::l6max;

/// The session state the editor and factory sessions share.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Session {
    #[default]
    Idle,
    /// Identity answered; the global dump starts the editor session, `67 0B`
    /// the factory session.
    Identified,
    Editor,
    Factory,
}

impl Session {
    /// The value of `midi_sysex_session_state`.
    fn value(self) -> u8 {
        match self {
            Session::Idle => 0,
            Session::Identified => 1,
            Session::Editor => 2,
            Session::Factory => 3,
        }
    }
}

/// Enter `session`, as the firmware's session state and factory flag show
/// it.
pub fn set_session(guest: &mut Guest, state: &mut State, session: Session) -> Result<(), Error> {
    state.editor = session;
    // Where the L6 keeps them is not declared.
    if state.model == l6fw::Model::L6 {
        return Ok(());
    }
    guest.write(l6max::midi_sysex_session_state, &[session.value()])?;
    guest.set_u32(
        l6max::factory_connected,
        u32::from(session == Session::Factory),
    )
}

fn enter(call: &mut Call, session: Session) -> Result<(), Error> {
    let (mut guest, state) = call.parts();
    set_session(&mut guest, state, session)
}

const ZOOM: u8 = 0x52;
/// Envelope functions.
const RESPONDENCE: u8 = 0x00;
const GLOBAL_DUMP: u8 = 0x2a;
const GLOBAL_DUMP_REQUEST: u8 = 0x2b;
const PARAMETER_CHANGE: u8 = 0x31;
const PATCH_DATA: u8 = 0x45;
const PATCH_DATA_REQUEST: u8 = 0x46;
const RECORDER: u8 = 0x67;
/// Factory session messages, as recorder kinds: the connection request and
/// its answer, a query and the answer that ends the session.
const FACTORY_CONNECT: u8 = 0x0b;
const FACTORY_CONNECTED: u8 = 0x0c;
const FACTORY_QUERY: u8 = 0x0f;
const FACTORY_REFUSED: u8 = 0x0e;
/// Factory queries: read input `nn` (answered with `01 nn 01 vv`), a query
/// answered with `05 nn`, one with no answer, and one that ends the session.
const QUERY_INPUT: u8 = 0x00;
const QUERY_INPUT_VALUE: u8 = 0x01;
const QUERY_SILENT: u8 = 0x01;
const QUERY_ECHO: u8 = 0x04;
const QUERY_ECHO_REPLY: u8 = 0x05;
const QUERY_REFUSED: u8 = 0x13;
/// An input past `FACTORY_INPUTS`.
const INPUT_NONE: u8 = 0x7f;
/// The factory metadata request (`10 nn`) and its answer (`11 nn` and four
/// bytes).
const METADATA_REQUEST: u8 = 0x10;
const METADATA: u8 = 0x11;
/// Recorder message kinds: the SD card information and its request.
const SD_INFO: u8 = 0x00;
const SD_INFO_REQUEST: u8 = 0x01;
/// Patch data kinds: a pad's file count, one file's name, the assigned
/// file and whether the pad plays.
const FILE_COUNT: u8 = 0x00;
const FILE_NAME: u8 = 0x01;
const ASSIGNED_FILE: u8 = 0x02;
const PAD_STATE: u8 = 0x03;
/// The host's application version, four 14-bit numbers.
const APPLICATION_VERSION: u8 = 0x05;
/// The pad confirmation dialog.
const PAD_DIALOG: u8 = 0x06;
/// Parameter change types this model applies.
const MIXER_CONTROL_VIA_MIDI: u8 = 0x03;
const PAD_ASSIGN_FILE: u8 = 0x05;
/// The L6 Editor plays a pad: `31 08 pad 01`.
const PAD_PLAY: u8 = 0x08;
/// usbAudioIFMode: 1 for Stereo Mix, 0 for Multi Track.
const USB_AUDIO_IF_MODE: u8 = 0x18;
const KEEP_ALIVE: u8 = 0x0b;
const ERROR: u8 = 0x10;
const VERSION_ACCEPTED: u8 = 0x11;
const DIALOG_ANSWER: u8 = 0x12;
/// The acknowledgment code of a failure, which an error message follows.
const FAILURE: u8 = 0x40;
/// Error codes: an all-zero application version; a pad assignment that
/// awaits its dialog's answer.
const ERROR_VERSION_ZERO: u8 = 0x05;
const ERROR_PAD_DIALOG: u8 = 0x06;
/// What the recorder writes each second: fourteen tracks of 32-bit samples.
/// Matches the remaining time the device reported for one card in QEMU.
const RECORDED_BYTES_PER_FRAME: u64 = 14 * 4;
const MIDI_CHANNEL: u8 = 0x0d;
/// The L6max model byte in the identity reply.
const MODEL_L6MAX: u8 = 0x0d;
/// The identity reply's version field: ASCII "0110" for MAIN 1.10.
const VERSION: [u8; 4] = *b"0110";
/// The global dump's payload, between the length and `F7`.
const DUMP_PAYLOAD: usize = 174;

/// One complete SysEx message from the host.
pub fn receive(call: &mut Call, bytes: &[u8]) -> Result<(), Error> {
    if bytes.first() != Some(&0xf0) || bytes.last() != Some(&0xf7) {
        return Ok(());
    }
    let session = call.state().editor;
    if session == Session::Factory {
        call.state().factory_message_ms = call.state().now_ms;
    }
    if is_identity_request(bytes) {
        if session == Session::Idle {
            enter(call, Session::Identified)?;
        }
        let mut reply = vec![
            0xf0,
            0x7e,
            0x00,
            0x06,
            0x02,
            ZOOM,
            0x72,
            0x00,
            MODEL_L6MAX,
            0x00,
        ];
        reply.extend_from_slice(&VERSION);
        reply.push(0xf7);
        return send(call, &reply);
    }
    if bytes.get(1) != Some(&ZOOM) || bytes.len() < 6 {
        if session == Session::Identified {
            enter(call, Session::Idle)?;
        }
        return Ok(());
    }
    let function = bytes[4];
    let data = &bytes[5..bytes.len() - 1];
    match (session, function) {
        (Session::Identified | Session::Editor, GLOBAL_DUMP_REQUEST) => {
            enter(call, Session::Editor)?;
            let dump = global_dump(call)?;
            send(call, &dump)
        }
        (Session::Editor, PARAMETER_CHANGE) => parameter_change(call, data),
        (Session::Editor, PATCH_DATA_REQUEST) => patch_data(call, data),
        (Session::Editor, PATCH_DATA) if data.first() == Some(&APPLICATION_VERSION) => {
            if data[1..].iter().all(|byte| *byte == 0) {
                respond(call, FAILURE)?;
                send(
                    call,
                    &[
                        0xf0,
                        ZOOM,
                        0,
                        0,
                        PARAMETER_CHANGE,
                        ERROR,
                        ERROR_VERSION_ZERO,
                        0xf7,
                    ],
                )
            } else {
                respond(call, VERSION_ACCEPTED)
            }
        }
        (Session::Editor, RECORDER) if data == [SD_INFO_REQUEST] => {
            let info = sd_info(call)?;
            send(call, &info)
        }
        (Session::Editor, _) => Err(unsupported(
            call,
            format!("editor function {function:#04x}"),
        )),
        (Session::Identified, RECORDER) if data == [FACTORY_CONNECT] => {
            enter(call, Session::Factory)?;
            call.state().factory_message_ms = call.state().now_ms;
            send(call, &[0xf0, ZOOM, 0, 0, RECORDER, FACTORY_CONNECTED, 0xf7])
        }
        (Session::Factory, RECORDER) if data.first() == Some(&FACTORY_QUERY) => {
            factory_query(call, &data[1..])
        }
        (Session::Factory, METADATA_REQUEST) if data.len() == 1 => {
            let item = data[0];
            let value = crate::firmware_info::factory_metadata(&call.state().persistent.nor, item)
                .ok_or_else(|| unsupported(call, format!("factory metadata item {item}")))?;
            let mut reply = vec![0xf0, ZOOM, 0, 0, METADATA, item];
            reply.extend_from_slice(&value);
            reply.push(0xf7);
            send(call, &reply)
        }
        (Session::Factory, _) => Err(unsupported(
            call,
            format!("factory function {function:#04x}"),
        )),
        // Outside a session the device discards editor commands.
        _ => Ok(()),
    }
}

/// A factory query, `67 0F` and its arguments.
fn factory_query(call: &mut Call, args: &[u8]) -> Result<(), Error> {
    let (Some(&query), Some(&item)) = (args.first(), args.get(1)) else {
        return Err(unsupported(call, format!("factory query {args:02x?}")));
    };
    let reply = |tail: &[u8]| {
        let mut reply = vec![0xf0, ZOOM, 0, 0, RECORDER, FACTORY_QUERY];
        reply.extend_from_slice(tail);
        reply.push(0xf7);
        reply
    };
    match query {
        QUERY_INPUT => {
            let value = l6max::FACTORY_INPUTS
                .get(usize::from(item))
                .copied()
                .unwrap_or(INPUT_NONE);
            send(call, &reply(&[QUERY_INPUT_VALUE, item, 1, value]))
        }
        QUERY_ECHO => send(call, &reply(&[QUERY_ECHO_REPLY, item])),
        QUERY_SILENT => Ok(()),
        QUERY_REFUSED => {
            send(call, &[0xf0, ZOOM, 0, 0, RECORDER, FACTORY_REFUSED, 0xf7])?;
            enter(call, Session::Idle)
        }
        _ => Err(unsupported(call, format!("factory query {query:#04x}"))),
    }
}

fn is_identity_request(bytes: &[u8]) -> bool {
    bytes.len() == 6 && bytes[1] == 0x7e && bytes[3] == 0x06 && bytes[4] == 0x01
}

fn parameter_change(call: &mut Call, data: &[u8]) -> Result<(), Error> {
    let Some((&kind, args)) = data.split_first() else {
        return Ok(());
    };
    let value = args.first().copied();
    match (kind, value) {
        (MIXER_CONTROL_VIA_MIDI, Some(value @ 0..=1)) => {
            call.state().midi.mixer_via_midi = value == 1;
            respond(call, 0x00)
        }
        (MIDI_CHANNEL, Some(value @ 0..=15)) => {
            call.state().midi.channel = value;
            respond(call, 0x00)
        }
        (KEEP_ALIVE, _) => respond(call, KEEP_ALIVE),
        (USB_AUDIO_IF_MODE, Some(value @ 0..=1)) => {
            let now = call.state().now_ms;
            if let Some(reply) = call.state().usb_audio.set_mode(value == 1, now) {
                call.state().usb_replies.push(reply);
            }
            respond(call, 0x00)
        }
        (PAD_ASSIGN_FILE, Some(pad @ 0..=3)) => assign_pad(call, usize::from(pad), &args[1..]),
        (PAD_PLAY, Some(pad @ 0..=3)) if call.model() == l6fw::Model::L6 => {
            if args.get(1) == Some(&1) {
                call.state().editor_pad_plays.push(usize::from(pad));
            }
            respond(call, 0x00)
        }
        // Answer 1 or 2 continues the pending assignment.
        (DIALOG_ANSWER, Some(ERROR_PAD_DIALOG)) if matches!(args.get(1), Some(1 | 2)) => {
            let pending = call.state().editor_pad_pending.take();
            respond(call, DIALOG_ANSWER)?;
            send(call, &[0xf0, ZOOM, 0, 0, PATCH_DATA, PAD_DIALOG, 1, 0xf7])?;
            if let Some((pad, path)) = pending {
                set_pad_path(call, pad, &path)?;
                call.state().pad_assignment = Some((pad, Some(path)));
            }
            Ok(())
        }
        // Out of range: the firmware drops the message.
        (MIXER_CONTROL_VIA_MIDI | MIDI_CHANNEL, _) => Ok(()),
        _ => Err(unsupported(
            call,
            format!("editor parameter change {kind:#04x}"),
        )),
    }
}

/// A pad's file list or state: `45 kk` data for a `46 kk` request.
fn patch_data(call: &mut Call, data: &[u8]) -> Result<(), Error> {
    let (Some(&kind), Some(&pad)) = (data.first(), data.get(1)) else {
        return Ok(());
    };
    if pad > 3 {
        return Ok(());
    }
    let files = call
        .state()
        .files
        .card
        .as_ref()
        .map(|card| card.wavs_in(&crate::sound_assign::folder(usize::from(pad))))
        .unwrap_or_default();
    let mut reply = vec![0xf0, ZOOM, 0, 0, PATCH_DATA, kind, pad];
    match kind {
        FILE_COUNT => reply.extend(high_first(files.len())),
        FILE_NAME => {
            let number = usize::from(*data.get(2).unwrap_or(&0)) << 7
                | usize::from(*data.get(3).unwrap_or(&0));
            reply.extend(file_entry(
                files.get(number).map(|name| (number, name.as_str())),
            ));
        }
        ASSIGNED_FILE => {
            let assigned = pad_path(call, usize::from(pad))?;
            let entry = assigned.as_deref().and_then(|path| {
                let name = path.rsplit('\\').next()?;
                let folder = crate::sound_assign::folder(usize::from(pad));
                path.eq_ignore_ascii_case(&format!("{folder}\\{name}"))
                    .then(|| {
                        files
                            .iter()
                            .position(|file| file.eq_ignore_ascii_case(name))
                    })
                    .flatten()
                    .map(|number| (number, files[number].as_str()))
            });
            reply.extend(file_entry(entry));
        }
        // The MIDI task reports whether the pad plays.
        PAD_STATE => {
            let playing = call.state().pads_playing[usize::from(pad)];
            reply.push(u8::from(playing));
        }
        _ => {
            return Err(unsupported(
                call,
                format!("editor patch data request {kind:#04x}"),
            ));
        }
    }
    reply.push(0xf7);
    send(call, &reply)
}

/// `31 05`: assign file `number` of the pad's folder, named in the message.
/// The device acknowledges it, raises its confirmation dialog and reports
/// the pad stopped; the dialog's answer assigns the file.
fn assign_pad(call: &mut Call, pad: usize, args: &[u8]) -> Result<(), Error> {
    let files = call
        .state()
        .files
        .card
        .as_ref()
        .map(|card| card.wavs_in(&crate::sound_assign::folder(pad)))
        .unwrap_or_default();
    let number = usize::from(*args.first().unwrap_or(&0x7f)) << 7
        | usize::from(*args.get(1).unwrap_or(&0x7f));
    let named = args.get(4..).map(unpack).and_then(|bytes| {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16(&units).ok()
    });
    let Some(name) = files
        .get(number)
        .filter(|name| named.as_deref() == Some(name.as_str()))
    else {
        return Err(unsupported(
            call,
            "an Editor pad assignment the card does not match".into(),
        ));
    };
    let path = format!("{}\\{name}", crate::sound_assign::folder(pad));
    call.state().editor_pad_pending = Some((pad, path));
    respond(call, PAD_ASSIGN_FILE)?;
    send(call, &[0xf0, ZOOM, 0, 0, PATCH_DATA, PAD_DIALOG, 1, 0xf7])?;
    send(
        call,
        &[0xf0, ZOOM, 0, 0, PATCH_DATA, PAD_STATE, pad as u8, 0, 0xf7],
    )
}

/// `67 00`: the card's state, the recording time left as hours (hundreds,
/// then the rest), minutes and seconds, then the bytes in use and the
/// capacity, each a 64-bit count in ten seven-bit groups, lowest first.
fn sd_info(call: &mut Call) -> Result<Vec<u8>, Error> {
    let mut reply = vec![0xf0, ZOOM, 0, 0, RECORDER, SD_INFO];
    let usage = match &call.state().card_image {
        Some(image) => sd_image::fat32_usage(image)
            .map_err(|error| Error::Image(format!("{}: {error}", image.display())))?,
        None => None,
    };
    match usage {
        Some(usage) => {
            let capacity = usage.clusters * usage.cluster_bytes;
            let free = usage.free * usage.cluster_bytes;
            let rate = u64::from(call.state().file_rate.max(1));
            let seconds = free / (rate * RECORDED_BYTES_PER_FRAME);
            let hours = seconds / 3600;
            reply.push(1);
            reply.extend(
                [hours / 100, hours % 100, seconds / 60 % 60, seconds % 60]
                    .map(|part| part.min(0x7f) as u8),
            );
            reply.extend(seven_bit_groups(capacity - free));
            reply.extend(seven_bit_groups(capacity));
        }
        None => reply.extend([0; 25]),
    }
    reply.push(0xf7);
    Ok(reply)
}

fn seven_bit_groups(value: u64) -> [u8; 10] {
    std::array::from_fn(|index| (value >> (7 * index)) as u8 & 0x7f)
}

/// A 14-bit count or number, high seven bits first.
fn high_first(value: usize) -> [u8; 2] {
    [((value >> 7) & 0x7f) as u8, (value & 0x7f) as u8]
}

/// A file's number (high first), its packed name's length (low first) and
/// the packed UTF-16 name; `7F 7F 00 00` for none.
fn file_entry(entry: Option<(usize, &str)>) -> Vec<u8> {
    let Some((number, name)) = entry else {
        return vec![0x7f, 0x7f, 0, 0];
    };
    let bytes: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let packed = pack(&bytes);
    let mut entry = high_first(number).to_vec();
    entry.extend([(packed.len() & 0x7f) as u8, (packed.len() >> 7) as u8]);
    entry.extend(packed);
    entry
}

/// Eight-bit data in seven-bit groups: each group's high bits, bit `i` for
/// byte `i`, then its seven bytes' low bits.
fn pack(bytes: &[u8]) -> Vec<u8> {
    let mut packed = Vec::new();
    for group in bytes.chunks(7) {
        packed.push(
            group
                .iter()
                .enumerate()
                .fold(0, |high, (i, byte)| high | (byte >> 7) << i),
        );
        packed.extend(group.iter().map(|byte| byte & 0x7f));
    }
    packed
}

/// The inverse of `pack`.
fn unpack(packed: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for group in packed.chunks(8) {
        let Some((&high, low)) = group.split_first() else {
            continue;
        };
        bytes.extend(
            low.iter()
                .enumerate()
                .map(|(i, byte)| byte | (high >> i & 1) << 7),
        );
    }
    bytes
}

/// Pad `pad`'s assigned path, as `sound_assign` gives it.
fn pad_path(call: &mut Call, pad: usize) -> Result<Option<String>, Error> {
    if call.model() == l6fw::Model::L6 {
        return Ok(call.state().l6_pad_paths[pad].clone());
    }
    crate::sound_assign::assigned(&call.guest(), pad)
}

fn set_pad_path(call: &mut Call, pad: usize, path: &str) -> Result<(), Error> {
    if call.model() == l6fw::Model::L6 {
        call.state().l6_pad_paths[pad] = Some(path.to_owned());
        return Ok(());
    }
    crate::sound_assign::assign(&mut call.guest(), pad, Some(path))
}

/// `F0 52 00 00 00 cc F7`.
fn respond(call: &mut Call, code: u8) -> Result<(), Error> {
    send(call, &[0xf0, ZOOM, 0, 0, RESPONDENCE, code, 0xf7])
}

/// The global setting dump, with the fresh values for settings the HLE does
/// not model.
fn global_dump(call: &mut Call) -> Result<Vec<u8>, Error> {
    let guest = call.guest();
    let modes = guest.bytes(l6max::sound_pad_modes, 4)?.to_vec();
    let levels = guest.bytes(l6max::sound_pad_levels, 4)?.to_vec();
    let midi = &call.state().midi;
    let (via_midi, channel) = (u8::from(midi.mixer_via_midi), midi.channel);
    let stereo_mix = u8::from(call.state().usb_audio.stereo_mix);
    let mut payload = Vec::with_capacity(DUMP_PAYLOAD);
    // batteryType, autoPowerOff, mixerControlViaMidi, recorderMode,
    // usbAudioIFMode, usbMixMinus, midiClockSyncSource.
    payload.extend_from_slice(&[0, 1, via_midi, 0, stereo_mix, 0, 0]);
    payload.extend_from_slice(&[0; 4]); // midiClockSyncEnable
    payload.extend_from_slice(&modes); // soundPadPlayMode
    payload.extend_from_slice(&levels); // soundPadLevel
    payload.extend_from_slice(&[0; 4]); // pads playing
    payload.extend_from_slice(&[0, 0, channel]); // sdCardReaderMode, midiOutMode, midiChannel
    for identifier in 0..l6max::MIXER_PARAMETER_COUNT as u8 {
        payload.push(Parameter::from_identifier(identifier).map_or(0, Parameter::controller));
    }
    payload.extend_from_slice(&[0x3c, 0x3e, 0x40, 0x41]); // pad notes
    payload.extend_from_slice(&[0; 4]); // notes not mapped
    for value in [40u16, 50, 50, 50, 90, 30, 505, 35, 505, 50] {
        payload.extend_from_slice(&[(value & 0x7f) as u8, (value >> 7) as u8]);
    }
    payload.extend_from_slice(&[1, 1]); // monitorPoint, subOutPoint
    payload.extend_from_slice(&[1; 16]); // AUX 1 and 2 pre/post
    payload.resize(DUMP_PAYLOAD, 0);
    let length = DUMP_PAYLOAD as u16;
    let mut dump = vec![
        0xf0,
        ZOOM,
        0,
        0,
        GLOBAL_DUMP,
        (length & 0x7f) as u8,
        (length >> 7) as u8,
    ];
    dump.extend_from_slice(&payload);
    dump.push(0xf7);
    Ok(dump)
}

fn send(call: &mut Call, bytes: &[u8]) -> Result<(), Error> {
    let length = bytes.len() as u32;
    let cable = u32::from(l6max::USB_MIDI_CABLE_EDITOR);
    call.with_bytes(bytes, |call, data| {
        call.site("usb_midi_queue_send", &[data, length, cable])
    })?;
    Ok(())
}

fn unsupported(call: &Call, what: String) -> Error {
    Error::Unsupported {
        service: what,
        payload: call.payload.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_entries_pack_their_names_as_the_device_does() {
        // QEMU's reply for TONE220.WAV, the first file of pad 1.
        let expected = "00001a000054004f004e00450000320032003000002e0057004100560000";
        let entry: String = file_entry(Some((0, "TONE220.WAV")))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(entry, expected);
        assert_eq!(file_entry(None), [0x7f, 0x7f, 0, 0]);
        let packed = &file_entry(Some((0, "TONE220.WAV")))[4..];
        let units: Vec<u16> = unpack(packed)
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "TONE220.WAV");
    }

    #[test]
    fn card_counts_use_seven_bit_groups() {
        // QEMU's SD information for a 4 GiB card: 131039 clusters of
        // 32 KiB, 57 in use.
        assert_eq!(
            seven_bit_groups(131_039 * 32_768),
            [0, 0, 0x3e, 0x7f, 0x0f, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            seven_bit_groups(57 * 32_768),
            [0, 0, 0x72, 0, 0, 0, 0, 0, 0, 0]
        );
    }
}
