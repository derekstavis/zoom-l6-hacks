//! The device side of the USB link the host engine drives: the cable,
//! enumeration from the descriptors in `firmware-api`, the MIDI endpoints,
//! USB File Transfer's card reader, and the audio interface's requests,
//! which the machine answers. Requests and replies use the framing of the
//! host's `usb` module.
use crate::usb_storage::Storage;
use firmware_api::l6max::{
    USB_AUDIO_INTERFACE_CONFIGURATION, USB_AUDIO_INTERFACE_PRODUCT_ID, USB_CONFIGURATION,
    USB_DEVICE_DESCRIPTOR, USB_MIDI_IN_ENDPOINT, USB_MIDI_OUT_ENDPOINT,
    USB_STORAGE_CONFIGURATION_HEADER, USB_STORAGE_IN_ENDPOINT, USB_STORAGE_INTERFACE,
    USB_STORAGE_OUT_ENDPOINT, USB_STORAGE_PRODUCT_ID,
};
use std::io::{self, Read};
use std::path::Path;

pub const MAGIC: u32 = 0x4c36_5553;
const REPLY: u32 = 0x8000_0000;
const MAX: usize = 16 * 1024;

pub const CONNECT: u32 = 1;
pub const SETUP: u32 = 2;
pub const IN: u32 = 3;
pub const OUT: u32 = 4;
/// A timed isochronous burst: see `usb_audio`.
pub const TIMED_ISO: u32 = 6;

/// The UAC2 clock source and its sampling frequency control.
const CLOCK_ENTITY: u8 = 0x28;
const SAMPLING_FREQUENCY: u8 = 1;
const CUR: u8 = 1;
const RANGE: u8 = 2;

/// An endpoint the device does not implement: the host probes it to learn
/// whether the controller runs.
const PROBE_ENDPOINT: u32 = 0x8f;

pub struct Request {
    pub kind: u32,
    pub sequence: u32,
    pub endpoint: u32,
    pub length: u32,
    pub data: Vec<u8>,
}

impl Request {
    pub fn read(stream: &mut impl Read) -> io::Result<Self> {
        let mut header = [0u8; 20];
        stream.read_exact(&mut header)?;
        let word = |i: usize| u32::from_le_bytes(header[i * 4..i * 4 + 4].try_into().unwrap());
        if word(0) != MAGIC {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "not a USB request",
            ));
        }
        let (kind, length) = (word(1), word(4));
        let carries_data = kind == SETUP || kind == OUT || kind > OUT;
        let mut data = Vec::new();
        if carries_data {
            if length as usize > 512 * 1024 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "USB request too long",
                ));
            }
            data = vec![0; length as usize];
            stream.read_exact(&mut data)?;
        }
        Ok(Self {
            kind,
            sequence: word(2),
            endpoint: word(3),
            length,
            data,
        })
    }
}

pub fn reply(sequence: u32, result: Result<Vec<u8>, i32>) -> Vec<u8> {
    let (status, data) = match result {
        Ok(data) => (0, data),
        Err(errno) => (-errno, Vec::new()),
    };
    let mut bytes = Vec::with_capacity(20 + data.len());
    for word in [MAGIC, REPLY, sequence, status as u32, data.len() as u32] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.extend_from_slice(&data);
    bytes
}

/// What the device does with one transaction.
pub enum Transfer {
    /// Answer at once.
    Reply(Result<Vec<u8>, i32>),
    /// MIDI event packets from the host on the MIDI OUT endpoint.
    MidiOut(Vec<u8>),
    /// The host reads at most this many bytes of MIDI event packets.
    MidiIn(usize),
    /// The host selected a streaming interface's alternate setting.
    SetInterface {
        interface: u8,
        alternate: u8,
    },
    /// The host set the configuration: streaming interfaces return to
    /// alternate 0.
    Configured,
    /// The clock's rates or current rate: the machine's answer is the data
    /// stage, at most this long (`stage`).
    ClockRange(usize),
    ClockCurrent(usize),
    /// The host selects the clock's rate.
    ClockSelect(u32),
    /// A timed isochronous burst.
    Burst,
}

#[derive(Default)]
pub struct Device {
    /// The L6, whose descriptors differ; its other USB modes are not
    /// modelled.
    l6: bool,
    connected: bool,
    configuration: u8,
    /// The control transfer's data stage, read by the next EP0 IN.
    control_in: Option<Vec<u8>>,
    /// In USB File Transfer, the card reader.
    storage: Option<Storage>,
    /// The audio interface in its Stereo Mix mode.
    stereo_mix: bool,
    /// A SET CUR of the clock's rate waits for its data stage.
    clock_select: bool,
}

impl Device {
    pub fn new(model: l6fw::Model) -> Self {
        Self {
            l6: model == l6fw::Model::L6,
            ..Self::default()
        }
    }

    /// USB File Transfer exposes `card` as a card reader, or no longer.
    pub fn set_storage(&mut self, card: Option<&Path>) {
        if self.storage.as_ref().map(Storage::card) != card {
            self.storage = card.map(Storage::new);
        }
    }

    /// The audio interface's mode: a change restarts the device, which the
    /// host enumerates again.
    pub fn set_stereo_mix(&mut self, stereo_mix: bool) {
        if self.stereo_mix != stereo_mix {
            self.stereo_mix = stereo_mix;
            self.configuration = 0;
            self.control_in = None;
            self.clock_select = false;
        }
    }

    /// The data stage of a control transfer the machine answered.
    pub fn stage(&mut self, data: Vec<u8>, length: usize) {
        self.control_in = Some(data.into_iter().take(length).collect());
    }

    /// One transaction. `running` says whether firmware has started its USB
    /// controller.
    pub fn transfer(&mut self, request: &Request, running: bool) -> Transfer {
        use Transfer::Reply;
        if request.kind == CONNECT {
            self.connected = request.endpoint != 0;
            self.configuration = 0;
            self.control_in = None;
            return Reply(Ok(Vec::new()));
        }
        if !self.connected || !running {
            return Reply(Err(libc::ENODEV));
        }
        match (request.kind, request.endpoint) {
            (SETUP, 0) => match self.setup(&request.data) {
                Ok(Some(transfer)) => transfer,
                Ok(None) => Reply(Ok(Vec::new())),
                Err(errno) => Reply(Err(errno)),
            },
            (IN, 0x80) => match self.control_in.take() {
                Some(data) => Reply(Ok(data)),
                None => Reply(Err(libc::EAGAIN)),
            },
            (OUT, 0) if std::mem::take(&mut self.clock_select) => match request.data[..] {
                [a, b, c, d] => Transfer::ClockSelect(u32::from_le_bytes([a, b, c, d])),
                _ => Reply(Err(libc::EPIPE)),
            },
            (OUT, 0) => Reply(Ok(Vec::new())),
            (TIMED_ISO, _) if self.configuration != 0 => Transfer::Burst,
            (IN, PROBE_ENDPOINT) => Reply(Err(libc::EAGAIN)),
            (OUT, endpoint) if endpoint == u32::from(USB_MIDI_OUT_ENDPOINT) => {
                if self.configuration == 0 {
                    Reply(Err(libc::EAGAIN))
                } else {
                    Transfer::MidiOut(request.data.clone())
                }
            }
            (IN, endpoint) if endpoint == u32::from(USB_MIDI_IN_ENDPOINT) => {
                if self.configuration == 0 {
                    Reply(Err(libc::EAGAIN))
                } else {
                    Transfer::MidiIn((request.length as usize).min(MAX) / 4 * 4)
                }
            }
            (OUT, endpoint) if endpoint == u32::from(USB_STORAGE_OUT_ENDPOINT) => {
                match self.storage.as_mut() {
                    Some(storage) if self.configuration != 0 => {
                        Reply(storage.out(&request.data).map(|()| Vec::new()))
                    }
                    _ => Reply(Err(libc::EAGAIN)),
                }
            }
            (IN, endpoint) if endpoint == u32::from(USB_STORAGE_IN_ENDPOINT) => {
                let most = (request.length as usize).min(MAX);
                match self
                    .storage
                    .as_mut()
                    .and_then(|storage| storage.input(most))
                {
                    Some(data) if self.configuration != 0 => Reply(Ok(data)),
                    _ => Reply(Err(libc::EAGAIN)),
                }
            }
            // Audio streaming and the other endpoints are not modelled.
            _ => Reply(Err(libc::EOPNOTSUPP)),
        }
    }

    /// A SETUP packet: its data stage is staged here, or the machine answers
    /// it.
    fn setup(&mut self, setup: &[u8]) -> Result<Option<Transfer>, i32> {
        let [
            request_type,
            request,
            value_low,
            value_high,
            index_low,
            index_high,
            length_low,
            length_high,
        ] = *setup
        else {
            return Err(libc::EINVAL);
        };
        let length = usize::from(u16::from_le_bytes([length_low, length_high]));
        self.clock_select = false;
        let clock = index_high == CLOCK_ENTITY && value_high == SAMPLING_FREQUENCY;
        let mut transfer = None;
        let data = match (request_type, request) {
            // GET_DESCRIPTOR
            (0x80, 6) => match value_high {
                1 if self.l6 => firmware_api::l6::USB_DEVICE_DESCRIPTOR.to_vec(),
                2 if value_low == 0 && self.l6 => firmware_api::l6::USB_CONFIGURATION.concat(),
                1 if self.storage.is_some() => {
                    let mut device = USB_DEVICE_DESCRIPTOR;
                    device[10..12].copy_from_slice(&USB_STORAGE_PRODUCT_ID.to_le_bytes());
                    device.to_vec()
                }
                1 if self.stereo_mix => {
                    let mut device = USB_DEVICE_DESCRIPTOR;
                    device[10..12].copy_from_slice(&USB_AUDIO_INTERFACE_PRODUCT_ID.to_le_bytes());
                    device.to_vec()
                }
                1 => USB_DEVICE_DESCRIPTOR.to_vec(),
                2 if value_low == 0 && self.storage.is_some() => {
                    let mut configuration = USB_STORAGE_CONFIGURATION_HEADER.to_vec();
                    configuration.extend(USB_CONFIGURATION[1..].concat());
                    configuration.extend(USB_STORAGE_INTERFACE.concat());
                    configuration
                }
                2 if value_low == 0 && self.stereo_mix => {
                    USB_AUDIO_INTERFACE_CONFIGURATION.concat()
                }
                2 if value_low == 0 => USB_CONFIGURATION.concat(),
                _ => return Err(libc::EPIPE),
            },
            // SET_CONFIGURATION
            (0x00, 9) => {
                self.configuration = value_low;
                transfer = Some(Transfer::Configured);
                Vec::new()
            }
            // GET_CONFIGURATION
            (0x80, 8) => vec![self.configuration],
            // SET_INTERFACE
            (0x01, 11) => {
                transfer = Some(Transfer::SetInterface {
                    interface: index_low,
                    alternate: value_low,
                });
                Vec::new()
            }
            // The clock's rate: the data stage follows.
            (0x21, CUR) if clock && index_low == 0 && length == 4 => {
                self.clock_select = true;
                Vec::new()
            }
            (0xa1, CUR) if clock && index_low == 0 => {
                return Ok(Some(Transfer::ClockCurrent(length)));
            }
            (0xa1, RANGE) if clock && index_low == 0 => {
                return Ok(Some(Transfer::ClockRange(length)));
            }
            // The other class requests carry no state the HLE models.
            (0x21, _) | (0x22, _) => Vec::new(),
            _ => return Err(libc::EPIPE),
        };
        self.control_in = Some(data.into_iter().take(length).collect());
        Ok(transfer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(kind: u32, endpoint: u32, length: u32, data: &[u8]) -> Request {
        Request {
            kind,
            sequence: 1,
            endpoint,
            length,
            data: data.to_vec(),
        }
    }

    fn reply_of(transfer: Transfer) -> Result<Vec<u8>, i32> {
        match transfer {
            Transfer::Reply(result) => result,
            Transfer::Configured | Transfer::SetInterface { .. } => Ok(Vec::new()),
            _ => panic!("expected a reply"),
        }
    }

    #[test]
    fn enumerates_as_the_host_expects() {
        let mut device = Device::default();
        let setup = |device: &mut Device, bytes: [u8; 8]| {
            reply_of(device.transfer(&request(SETUP, 0, 8, &bytes), true)).unwrap();
            reply_of(device.transfer(&request(IN, 0x80, MAX as u32, &[]), true))
        };
        assert_eq!(
            reply_of(device.transfer(&request(IN, PROBE_ENDPOINT, 0, &[]), true)),
            Err(libc::ENODEV)
        );
        device.transfer(&request(CONNECT, 1, 0, &[]), true);
        assert_eq!(
            reply_of(device.transfer(&request(IN, PROBE_ENDPOINT, 0, &[]), false)),
            Err(libc::ENODEV)
        );
        let descriptor = setup(&mut device, [0x80, 6, 0, 1, 0, 0, 18, 0]).unwrap();
        assert_eq!(descriptor, USB_DEVICE_DESCRIPTOR);
        let config = setup(&mut device, [0x80, 6, 0, 2, 0, 0, 0xff, 0x3f]).unwrap();
        assert_eq!(
            usize::from(u16::from_le_bytes([config[2], config[3]])),
            config.len()
        );
        let parsed = l6max_host::usb::Configuration::parse(&config).unwrap();
        let midi = parsed.midi.expect("a MIDI streaming interface");
        // The host keeps endpoint numbers and adds the direction bit to IN.
        assert_eq!(
            (midi.input | 0x80, midi.output),
            (USB_MIDI_IN_ENDPOINT, USB_MIDI_OUT_ENDPOINT)
        );
        assert!(matches!(
            device.transfer(&request(IN, 0x84, 64, &[]), true),
            Transfer::Reply(Err(libc::EAGAIN))
        ));
        setup(&mut device, [0, 9, parsed.value, 0, 0, 0, 0, 0]).unwrap();
        assert!(matches!(
            device.transfer(&request(IN, 0x84, 64, &[]), true),
            Transfer::MidiIn(64)
        ));
    }

    #[test]
    fn file_transfer_adds_the_card_reader() {
        let mut device = Device::default();
        device.set_storage(Some(Path::new("card.img")));
        device.transfer(&request(CONNECT, 1, 0, &[]), true);
        let setup = |device: &mut Device, bytes: [u8; 8]| {
            reply_of(device.transfer(&request(SETUP, 0, 8, &bytes), true)).unwrap();
            reply_of(device.transfer(&request(IN, 0x80, MAX as u32, &[]), true)).unwrap()
        };
        let descriptor = setup(&mut device, [0x80, 6, 0, 1, 0, 0, 18, 0]);
        assert_eq!(
            u16::from_le_bytes([descriptor[10], descriptor[11]]),
            USB_STORAGE_PRODUCT_ID
        );
        let config = setup(&mut device, [0x80, 6, 0, 2, 0, 0, 0xff, 0x3f]);
        assert_eq!(
            usize::from(u16::from_le_bytes([config[2], config[3]])),
            config.len()
        );
        let parsed = l6max_host::usb::Configuration::parse(&config).unwrap();
        let storage = parsed.storage.expect("a mass storage interface");
        assert_eq!(
            (storage.input | 0x80, storage.output),
            (USB_STORAGE_IN_ENDPOINT, USB_STORAGE_OUT_ENDPOINT)
        );
        assert!(parsed.midi.is_some());
    }
}

/// Assembles the host's USB MIDI event packets into complete messages per
/// cable: a SysEx message spans several packets.
#[derive(Default)]
pub struct MidiAssembler {
    sysex: [Vec<u8>; 16],
}

impl MidiAssembler {
    /// The complete messages in `packets`, with their cables.
    pub fn push(&mut self, packets: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let mut messages = Vec::new();
        for packet in packets.chunks_exact(4) {
            let cable = packet[0] >> 4;
            let pending = &mut self.sysex[usize::from(cable)];
            let data = match packet[0] & 0x0f {
                // SysEx starts or continues; ends with one, two or three bytes.
                0x4 => {
                    pending.extend_from_slice(&packet[1..4]);
                    continue;
                }
                0x5 | 0x6 | 0x7 if !pending.is_empty() || packet[1] == 0xf0 => {
                    let length = usize::from(packet[0] & 0x0f) - 4;
                    pending.extend_from_slice(&packet[1..1 + length]);
                    messages.push((cable, std::mem::take(pending)));
                    continue;
                }
                0x5 | 0xf => &packet[1..2],
                0x2 | 0xc | 0xd => &packet[1..3],
                0x3 | 0x8..=0xe => &packet[1..4],
                _ => continue,
            };
            messages.push((cable, data.to_vec()));
        }
        messages
    }
}
