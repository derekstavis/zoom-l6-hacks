//! The L6's mixer where the firmware keeps it: the live block of the
//! settings image in RAM, which the stock getters read, host tools sample
//! and Mixer Control CCs set. The panel's own state lives beside it.
use crate::Error;
use crate::memory::Guest;
use firmware_api::l6;

pub const CHANNELS: usize = l6::MIXER_CHANNELS;
pub const GROUPS: usize = l6::MIXER_GROUPS;
/// Entries of the CC map: ten six-channel groups and six buttons.
pub const CC_ENTRIES: usize = l6::MIDI_CC_ENTRIES;
/// The latched buttons the mixer keeps: CH3 and CH4 MONO, USB 1-2 and 3-4,
/// and COMP, in `L6_BUTTON_PINS` order after the mutes.
pub const BUTTONS: usize = 5;
/// Each button's CC map entry.
pub const BUTTON_ENTRIES: [usize; BUTTONS] = [
    l6::MIDI_CC_CH3_MONO,
    l6::MIDI_CC_CH4_MONO,
    l6::MIDI_CC_USB_1_2,
    l6::MIDI_CC_USB_3_4,
    l6::MIDI_CC_COMP,
];
/// The group the encoders edit from startup.
pub const LEVEL: usize = 8;

/// The panel's state outside the mixer block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panel {
    /// The group the encoders edit.
    pub mode: usize,
    pub phantom: bool,
    /// The mixer changed since the device last looked.
    pub edited: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            mode: LEVEL,
            phantom: false,
            edited: false,
        }
    }
}

/// The live mixer's values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mixer {
    /// Each channel strip's group values, in CC map group order.
    pub values: [[u8; GROUPS]; CHANNELS],
    pub mutes: [bool; CHANNELS],
    pub buttons: [bool; BUTTONS],
    pub efx_type: u8,
}

fn block() -> u32 {
    l6::settings_image + l6::MIXER_LIVE_BLOCK
}

/// Where record `record` begins.
fn record(record: u32) -> u32 {
    block() + record * l6::MIXER_RECORD_SIZE
}

/// Where record `record` keeps `group`, and its second copy if any.
fn group_addresses(record_index: u32, group: usize) -> (u32, Option<u32>) {
    if group == LEVEL {
        return (block() + l6::MIXER_TAIL_LEVELS + record_index, None);
    }
    let (offset, copy) = l6::MIXER_RECORD_GROUPS[group];
    let base = record(record_index);
    (base + offset, copy.map(|copy| base + copy))
}

/// Where button `button` is kept.
fn button_address(button: usize) -> u32 {
    match button {
        // The MONO and USB buttons are the last four strips'.
        0..4 => record(l6::MIXER_CHANNEL_RECORDS[2 + button]) + l6::MIXER_RECORD_BUTTON,
        _ => block() + l6::MIXER_TAIL_COMP,
    }
}

/// The records channel strip `channel` has: one, or a pair.
fn records(channel: usize) -> &'static [u32] {
    const PAIRS: [[u32; 2]; CHANNELS] = [[0, 0], [1, 1], [2, 3], [4, 5], [6, 7], [8, 9]];
    let pair = &PAIRS[channel];
    if pair[0] == pair[1] { &pair[..1] } else { pair }
}

/// Group `group` of record `record_index`, as the getters read it.
pub fn get(guest: &Guest, record_index: u32, group: usize) -> Result<u8, Error> {
    guest.u8(group_addresses(record_index, group).0)
}

impl Mixer {
    pub fn read(guest: &Guest) -> Result<Self, Error> {
        let mut values = [[0; GROUPS]; CHANNELS];
        let mut mutes = [false; CHANNELS];
        for channel in 0..CHANNELS {
            let first = l6::MIXER_CHANNEL_RECORDS[channel];
            for (group, value) in values[channel].iter_mut().enumerate() {
                *value = get(guest, first, group)?;
            }
            mutes[channel] = guest.u8(record(first) + l6::MIXER_RECORD_MUTE)? != 0;
        }
        let mut buttons = [false; BUTTONS];
        for (button, on) in buttons.iter_mut().enumerate() {
            *on = guest.u8(button_address(button))? != 0;
        }
        Ok(Self {
            values,
            mutes,
            buttons,
            efx_type: guest.u8(block() + l6::MIXER_TAIL_EFX_TYPE)? % l6::MIXER_EFX_TYPES,
        })
    }

    pub fn write(&self, guest: &mut Guest) -> Result<(), Error> {
        for channel in 0..CHANNELS {
            for group in 0..GROUPS {
                set_value(guest, channel, group, self.values[channel][group])?;
            }
            set_mute(guest, channel, self.mutes[channel])?;
        }
        for button in 0..BUTTONS {
            set_button(guest, button, self.buttons[button])?;
        }
        set_efx_type(guest, self.efx_type)
    }
}

pub fn set_value(guest: &mut Guest, channel: usize, group: usize, value: u8) -> Result<(), Error> {
    let (address, copy) = group_addresses(l6::MIXER_CHANNEL_RECORDS[channel], group);
    guest.write(address, &[value])?;
    if let Some(copy) = copy {
        guest.write(copy, &[value])?;
    }
    Ok(())
}

pub fn set_mute(guest: &mut Guest, channel: usize, muted: bool) -> Result<(), Error> {
    for &record_index in records(channel) {
        guest.write(
            record(record_index) + l6::MIXER_RECORD_MUTE,
            &[u8::from(muted)],
        )?;
    }
    Ok(())
}

pub fn set_button(guest: &mut Guest, button: usize, on: bool) -> Result<(), Error> {
    guest.write(button_address(button), &[u8::from(on)])
}

pub fn set_efx_type(guest: &mut Guest, efx_type: u8) -> Result<(), Error> {
    guest.write(block() + l6::MIXER_TAIL_EFX_TYPE, &[efx_type])
}

/// The configured MIDI channel.
pub fn midi_channel(guest: &Guest) -> Result<u8, Error> {
    Ok(guest.u8(l6::midi_configured_channel)? & 0x0f)
}

/// The `midi_cc_number` setting.
pub fn cc_map(guest: &Guest) -> Result<[u8; CC_ENTRIES], Error> {
    Ok(guest
        .bytes(l6::midi_cc_map, CC_ENTRIES)?
        .try_into()
        .expect("CC_ENTRIES bytes"))
}

/// The CC value announcing effect type `efx_type`.
pub fn efx_value(efx_type: u8) -> u8 {
    ((u32::from(efx_type) * 128 + 2) / 5) as u8
}

/// Set CC map entry `entry` from a received value, as the inbound handler
/// does.
pub fn apply(guest: &mut Guest, entry: usize, value: u8) -> Result<(), Error> {
    let on = value >= 64;
    match entry {
        entry if entry < GROUPS * CHANNELS => {
            set_value(guest, entry % CHANNELS, entry / CHANNELS, value)
        }
        entry if entry < (GROUPS + 1) * CHANNELS => set_mute(guest, entry % CHANNELS, on),
        l6::MIDI_CC_EFX_TYPE => set_efx_type(
            guest,
            (u32::from(value) * u32::from(l6::MIXER_EFX_TYPES) / 128) as u8,
        ),
        entry => match BUTTON_ENTRIES.iter().position(|button| *button == entry) {
            Some(button) => set_button(guest, button, on),
            None => Ok(()),
        },
    }
}
