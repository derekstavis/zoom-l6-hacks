//! Models of the L6 firmware functions whose behavior differs from the
//! L6max's, by `patches/api/firmware/l6` name.
use super::{Call, Service};
use crate::Error;
use crate::l6_mixer;
use firmware_api::l6;

/// A semaphore's queue allocation, without item storage.
const SEMAPHORE_BYTES: u32 = 80;

/// `rec_start_callback`: a recording's start renews the card semaphore.
fn rec_start_callback(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    let (mut guest, state) = call.parts();
    renew_card_semaphore(&mut guest, state)?;
    Ok(Some(0))
}

/// Delete the card semaphore and create a new one, as a recording or
/// playback start does on the L6: QEMU's allocator trace shows one free and
/// one queue allocation of the same size each time.
pub fn renew_card_semaphore(
    guest: &mut crate::memory::Guest,
    state: &mut crate::machine::State,
) -> Result<(), Error> {
    state.heap.free(guest, state.card_semaphore)?;
    let caller = l6::queue_create_alloc_return;
    state.card_semaphore =
        state
            .heap
            .malloc(guest, SEMAPHORE_BYTES, crate::heap::Owner::Stock { caller })?;
    if state.card_semaphore == 0 {
        return Err(Error::Heap("the card semaphore's allocation failed".into()));
    }
    Ok(())
}

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "midi_in" => midi_in,
        "rec_start_callback" => rec_start_callback,
        "midi_channel" => channel,
        "midi_send_mapped_cc" => send_mapped_cc,
        "midi_send" => send,
        "mixer_channel_index" => channel_index,
        "mixer_get_eq_gain" => eq_gain,
        "mixer_get_eq_frequency" => eq_frequency,
        "mixer_get_aux" => aux,
        "mixer_get_efx" => efx,
        "mixer_get_pan" => pan,
        "mixer_get_level" => level,
        "vTaskStartScheduler" => |_, _| Ok(None),
        _ => return None,
    })
}

fn channel(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    Ok(Some(u32::from(l6_mixer::midi_channel(&call.guest())?)))
}

/// The handler's message: its length word, then its bytes.
const MESSAGE_BYTES: u32 = 4;

/// The inbound handler: a Control Change on the configured channel sets
/// what its controller is mapped to. Nothing is announced back.
fn midi_in(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let mut guest = call.guest();
    let bytes = guest.bytes(args[0] + MESSAGE_BYTES, 3)?.to_vec();
    if bytes[0] != 0xb0 | l6_mixer::midi_channel(&guest)? {
        return Ok(None);
    }
    let map = l6_mixer::cc_map(&guest)?;
    if let Some(entry) = map.iter().position(|cc| *cc == bytes[1]) {
        l6_mixer::apply(&mut guest, entry, bytes[2] & 0x7f)?;
        call.state().l6.edited = true;
    }
    Ok(None)
}

/// `midi_send_mapped_cc(channel, group, value)`: Control Change for CC map
/// entry `group * 6 + channel` on the configured MIDI channel, to the MIDI
/// OUT jack and the Mixer Control cable.
fn send_mapped_cc(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (channel, group, value) = (args[0] as usize, args[1] as usize, args[2] as u8);
    let entry = group * l6::MIXER_CHANNELS + channel;
    let guest = call.guest();
    let Some(&cc) = l6_mixer::cc_map(&guest)?.get(entry) else {
        return Ok(None);
    };
    if channel >= l6::MIXER_CHANNELS || cc > 0x7f {
        return Ok(None);
    }
    let message = [0xb0 | l6_mixer::midi_channel(&guest)?, cc, value & 0x7f];
    call.with_bytes(&message, |call, data| {
        call.site("din_midi_queue_send", &[data, 3, l6::MIDI_ROUTE_MIXER])?;
        call.site("midi_send", &[data, 3, l6::MIDI_CABLE_MIXER])
    })?;
    Ok(None)
}

/// `midi_send(data, length, cable)`: to the host on USB MIDI cable `cable`.
fn send(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (data, length, cable) = (args[0], args[1], args[2]);
    call.site("usb_midi_endpoint_send", &[cable, data, length])?;
    Ok(None)
}

/// Each channel strip's mixer record, or `MIXER_RECORDS` for none.
fn channel_index(_: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    Ok(Some(
        l6::MIXER_CHANNEL_RECORDS
            .get(args[0] as usize)
            .copied()
            .unwrap_or(l6::MIXER_RECORDS),
    ))
}

/// Group `group` of record `record`, or 0x100 for no record.
fn value(call: &mut Call, record: u32, group: usize) -> Result<Option<u32>, Error> {
    if record >= l6::MIXER_RECORDS {
        return Ok(Some(0x100));
    }
    Ok(Some(u32::from(l6_mixer::get(
        &call.guest(),
        record,
        group,
    )?)))
}

/// Bands 0, 1 and 2 are HIGH, MID and LOW.
fn eq_gain(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    match args[1] {
        0 => value(call, args[0], 0),
        1 => value(call, args[0], 2),
        2 => value(call, args[0], 3),
        _ => Ok(Some(0x100)),
    }
}

/// Band 1, MID, has the FREQ control.
fn eq_frequency(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    match args[1] {
        1 => value(call, args[0], 1),
        _ => Ok(Some(0x100)),
    }
}

fn aux(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    match args[1] {
        0 => value(call, args[0], 4),
        1 => value(call, args[0], 5),
        _ => Ok(Some(0x100)),
    }
}

fn efx(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    match args[1] {
        0 => value(call, args[0], 6),
        _ => Ok(Some(0x100)),
    }
}

fn pan(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    value(call, args[0], 7)
}

fn level(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    value(call, args[0], 8)
}
