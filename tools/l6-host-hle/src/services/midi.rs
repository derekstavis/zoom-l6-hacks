//! MIDI: the inbound handler that applies mixer Control Change, the mixer's
//! announcements, and the queues to the USB host and the MIDI OUT jack, as
//! the stock routing behaves (see the mixer MIDI protocol page).
use super::{Call, Service};
use crate::Error;
use crate::mixer::{self, Parameter};
use std::collections::VecDeque;

/// USB MIDI cables: the MIDI I/O port, Mixer Control and the editor port.
pub const CABLE_IO: u32 = firmware_api::l6max::USB_MIDI_CABLE_IO as u32;
pub const CABLE_MIXER: u32 = firmware_api::l6max::USB_MIDI_CABLE_MIXER as u32;
pub const CABLE_EDITOR: u32 = firmware_api::l6max::USB_MIDI_CABLE_EDITOR as u32;

/// `din_midi_queue_send`'s route for host data from USB cable 0.
pub const ROUTE_HOST: u32 = 0;

/// The stock MIDI message: a length word, then the bytes.
pub const MESSAGE_BYTES: u32 = 4;

pub struct Midi {
    /// The configured MIDI channel, 0-15.
    pub channel: u8,
    /// The Mixer Control via MIDI setting.
    pub mixer_via_midi: bool,
    /// USB MIDI event packets for the host, in send order.
    pub usb_in: VecDeque<[u8; 4]>,
    /// Bytes for the MIDI OUT jack.
    pub din_out: Vec<u8>,
    encoders: [l6max_host::usb_midi::Encoder; 3],
}

impl Default for Midi {
    fn default() -> Self {
        Self {
            channel: 0,
            // The emulated device's state has it on: Control Change on the
            // MIDI IN jack reaches din-mixer-control's hook.
            mixer_via_midi: true,
            usb_in: VecDeque::new(),
            din_out: Vec::new(),
            encoders: Default::default(),
        }
    }
}

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "midi_channel" => channel,
        "mixer_control_via_midi" => mixer_control_via_midi,
        "midi_in" | "apply_mixer_cc" => apply_mixer_cc,
        "midi_send_cc" => send_cc,
        "usb_midi_queue_send" => usb_queue_send,
        "usb_midi_endpoint_send" => usb_endpoint_send,
        "din_midi_queue_send" => din_queue_send,
        _ => return None,
    })
}

fn channel(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    Ok(Some(u32::from(call.state().midi.channel)))
}

fn mixer_control_via_midi(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    Ok(Some(u32::from(call.state().midi.mixer_via_midi)))
}

/// The inbound handler: a Control Change on the configured channel sets the
/// mixer parameter its controller is mapped to. Nothing is announced back.
fn apply_mixer_cc(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let message = args[0];
    let bytes = call.guest().bytes(message + MESSAGE_BYTES, 3)?.to_vec();
    let channel = call.state().midi.channel;
    if bytes[0] != 0xb0 | channel {
        return Ok(Some(0));
    }
    if let Some(parameter) = Parameter::from_controller(bytes[1]) {
        let value = mixer::from_control_value(parameter, bytes[2] & 0x7f);
        if parameter == Parameter::Global(firmware_api::l6max::MixerGlobal::EfxType) {
            // The stored type for the selected position.
            let positions = firmware_api::l6max::MIXER_EFX_POSITIONS;
            let stored = (value + positions - 1) % positions;
            call.site("mixer_set_efx_type", &[0, u32::from(stored)])?;
            return Ok(Some(0));
        }
        mixer::set(&mut call.guest(), parameter, value)?;
        super::mixer::refresh_rings(call)?;
    }
    Ok(Some(0))
}

/// Announce parameter `identifier` as Control Change on the Mixer Control
/// cable, through the CC map and the configured channel.
fn send_cc(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let Some(parameter) = Parameter::from_identifier(args[0] as u8) else {
        return Ok(Some(0));
    };
    let status = 0xb0 | call.state().midi.channel;
    let message = [status, parameter.controller(), args[1] as u8 & 0x7f];
    call.with_bytes(&message, |call, data| {
        call.site("usb_midi_queue_send", &[data, 3, CABLE_MIXER])
    })?;
    Ok(Some(0))
}

/// The cable queues drain to the endpoint at once, in order.
fn usb_queue_send(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (data, length, cable) = (args[0], args[1], args[2]);
    call.site("usb_midi_endpoint_send", &[cable, data, length])?;
    Ok(Some(0))
}

fn usb_endpoint_send(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (cable, data, length) = (args[0], args[1], args[2]);
    let bytes = call.guest().bytes(data, length as usize)?.to_vec();
    let midi = &mut call.state().midi;
    let Some(encoder) = midi.encoders.get_mut(cable as usize) else {
        return Ok(Some(0));
    };
    let packets = encoder.push(cable as u8, &bytes);
    for packet in packets.chunks_exact(4) {
        midi.usb_in.push_back(packet.try_into().unwrap());
    }
    Ok(Some(0))
}

fn din_queue_send(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (data, length) = (args[0], args[1]);
    let bytes = call.guest().bytes(data, length as usize)?.to_vec();
    // QEMU logs each byte the MIDI OUT jack's UART sends.
    let uart = match call.state().model {
        l6fw::Model::L6 => "LPUART2",
        l6fw::Model::L6max => "LPUART3",
    };
    for byte in &bytes {
        call.state()
            .trace
            .push(format!("l6 main {uart} (MIDI jacks) TX {byte:02x}\n"));
    }
    call.state().midi.din_out.extend_from_slice(&bytes);
    Ok(Some(0))
}

/// Assembles the MIDI IN jack's byte stream into messages, as the UART
/// receive task does: running status, real-time bytes on their own, SysEx
/// whole.
#[derive(Default)]
pub struct DinParser {
    running: u8,
    pending: Vec<u8>,
    sysex: bool,
}

impl DinParser {
    pub fn push(&mut self, byte: u8) -> Option<Vec<u8>> {
        if byte >= 0xf8 {
            return Some(vec![byte]);
        }
        if self.sysex {
            self.pending.push(byte);
            if byte == 0xf7 {
                self.sysex = false;
                return Some(std::mem::take(&mut self.pending));
            }
            return None;
        }
        if byte == 0xf0 {
            self.sysex = true;
            self.pending = vec![byte];
            return None;
        }
        if byte >= 0x80 {
            self.pending = vec![byte];
            self.running = if byte < 0xf0 { byte } else { 0 };
        } else if self.pending.is_empty() {
            if self.running == 0 {
                return None;
            }
            self.pending = vec![self.running, byte];
        } else {
            self.pending.push(byte);
        }
        let status = self.pending[0];
        let length = match status & 0xf0 {
            0xc0 | 0xd0 => 2,
            0xf0 => match status {
                0xf1 | 0xf3 => 2,
                0xf2 => 3,
                _ => 1,
            },
            _ => 3,
        };
        (self.pending.len() == length).then(|| std::mem::take(&mut self.pending))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn din_parser_expands_running_status_and_passes_clock() {
        let mut parser = DinParser::default();
        let messages = [128, 48, 0, 248, 176, 7, 99, 10, 64]
            .into_iter()
            .filter_map(|byte| parser.push(byte))
            .collect::<Vec<_>>();
        assert_eq!(
            messages,
            [
                vec![128, 48, 0],
                vec![248],
                vec![176, 7, 99],
                vec![176, 10, 64]
            ]
        );
        let sysex = [240, 126, 127, 6, 1, 247, 193, 12]
            .into_iter()
            .filter_map(|byte| parser.push(byte))
            .collect::<Vec<_>>();
        assert_eq!(sysex, [vec![240, 126, 127, 6, 1, 247], vec![193, 12]]);
    }
}
