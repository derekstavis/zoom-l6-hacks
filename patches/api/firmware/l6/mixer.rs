// L6 MAIN 1.20 mixer bindings.

#[allow(unused_imports)]
use super::*;

firmware_functions! {
    pub unsafe fn mixer_get_eq_frequency(channel: u32, band: u32) -> u32, at 0x8000_6020;
    pub unsafe fn mixer_get_eq_gain(channel: u32, band: u32) -> u32, at 0x8000_6038;
    pub unsafe fn mixer_get_aux(channel: u32, bus: u32) -> u32, at 0x8000_6178;
    pub unsafe fn mixer_get_efx(channel: u32, bus: u32) -> u32, at 0x8000_5ff0;
    pub unsafe fn mixer_get_pan(channel: u32) -> u32, at 0x8000_60b8;
    pub unsafe fn mixer_get_level(channel: u32) -> u32, at 0x8000_5fd0;
    pub unsafe fn mixer_channel_index(channel: u32) -> u32, at 0x8004_1ff0;
}

firmware_symbols! {
    /// Mixer EQ setter; DIN class-2 groups 0, 2 and 3 reach it.
    pub mixer_set_eq at 0x8003_f958;
    /// Mixer setter DIN class-2 group 1 reaches.
    pub mixer_din_setter_1 at 0x8003_f890;
    /// Mixer setter DIN class-2 groups 4 and 5 reach.
    pub mixer_din_setter_4 at 0x8003_edb0;
    /// Mixer setter DIN class-2 group 6 reaches.
    pub mixer_din_setter_6 at 0x8003_f618;
    /// Mixer setter DIN class-2 group 7 reaches.
    pub mixer_din_setter_7 at 0x8003_f060;
    /// Mixer setter DIN class-2 group 8 reaches.
    pub mixer_din_setter_8 at 0x8003_efa8;
    /// Another mixer setter the DIN dispatch monitor counts.
    pub mixer_setter at 0x8003_ece0;
}

firmware_variables! {
    /// Mixer state, in `mixer_live_block`.
    pub mixer_state: [u8; 0x7e], at 0x8032_ddca;
    /// Further mixer state, in `mixer_live_block`.
    pub mixer_state_tail: [u8; 6], at 0x8032_de9a;
}

firmware_functions! {
    /// Selects a stock audio PLL preset and runs the audio clock setup.
    pub unsafe fn native_audio_clock_select(hz: u32, mode: u32) at 0x8001_abe0;
}

/// The six channels' settings the encoders edit, in the CC map's group order:
/// HIGH, FREQ, MID, LOW, AUX1, AUX2, EFX, PAN and LEVEL. MUTE is group 9.
pub const MIXER_CHANNELS: usize = 6;
pub const MIXER_GROUPS: usize = 9;
pub const MIXER_MUTE_GROUP: u32 = 9;
/// Each group's value in the default mixer, as a sync request reports it.
pub const MIXER_GROUP_DEFAULTS: [u8; MIXER_GROUPS] = [64, 64, 64, 64, 0, 0, 0, 64, 0];
/// Encoder acceleration: in one burst of detents, the first moves the value
/// by 1 and each further detent by about 6. QEMU shows 4 to 8, as the
/// detents' timing varies.
pub const MIXER_ENCODER_FIRST_STEP: u8 = 1;
pub const MIXER_ENCODER_FAST_STEP: u8 = 6;
/// Records `mixer_channel_index` maps channels to; the getters take one.
pub const MIXER_RECORDS: u32 = 10;

firmware_variables! {
    /// The settings payload as the firmware keeps it in RAM, laid out as in
    /// a settings bank: `midi_configured_channel` and `midi_cc_map` are its
    /// global fields, and `mixer_live_block` its live mixer. Its length is
    /// not declared; this names its start.
    pub settings_image: [u8; 0], at 0x8032_d1b0;
    /// The live mixer: mixer block 4 of `settings_image`.
    pub mixer_live_block: MixerBlock, at 0x8032_ddc8;
}

/// A mixer record. Channels 3 to 6 have a pair, of which the first holds
/// the strip's values; MUTE is set in both.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixerRecord {
    pub mute: u8,
    pub reserved_1: u8,
    pub high: u8,
    pub high_frequency: u8,
    pub mid: u8,
    pub mid_frequency: u8,
    pub low: u8,
    pub low_frequency: u8,
    pub pan: u8,
    pub efx: u8,
    pub reserved_a: u8,
    pub efx_copy: u8,
    pub aux1: u8,
    pub aux2: u8,
    pub reserved_e: [u8; 2],
    pub aux1_copy: u8,
    pub aux2_copy: u8,
    /// The CH3 and CH4 MONO and USB 1-2 and 3-4 buttons, in a strip's
    /// first record.
    pub button: u8,
    pub reserved_13: [u8; 2],
}

/// A mixer block: the records, then each record's LEVEL, the COMP button
/// and the effect type.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixerBlock {
    pub records: [MixerRecord; MIXER_RECORDS as usize],
    pub levels: [u8; MIXER_RECORDS as usize],
    pub reserved_dc: [u8; 2],
    pub compressor: u8,
    pub reserved_df: u8,
    pub efx_type: u8,
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<MixerRecord>() == MIXER_RECORD_SIZE as usize);
    assert!(offset_of!(MixerRecord, mute) == MIXER_RECORD_MUTE as usize);
    assert!(offset_of!(MixerRecord, button) == MIXER_RECORD_BUTTON as usize);
    assert!(offset_of!(MixerBlock, levels) == MIXER_TAIL_LEVELS as usize);
    assert!(offset_of!(MixerBlock, compressor) == MIXER_TAIL_COMP as usize);
    assert!(offset_of!(MixerBlock, efx_type) == MIXER_TAIL_EFX_TYPE as usize);
    assert!(0x8032_d1b0 + MIXER_LIVE_BLOCK == 0x8032_ddc8);
    // The groups HIGH to PAN where `MIXER_RECORD_GROUPS` says.
    let fields = [
        (offset_of!(MixerRecord, high), usize::MAX),
        (offset_of!(MixerRecord, mid_frequency), usize::MAX),
        (offset_of!(MixerRecord, mid), usize::MAX),
        (offset_of!(MixerRecord, low), usize::MAX),
        (
            offset_of!(MixerRecord, aux1),
            offset_of!(MixerRecord, aux1_copy),
        ),
        (
            offset_of!(MixerRecord, aux2),
            offset_of!(MixerRecord, aux2_copy),
        ),
        (
            offset_of!(MixerRecord, efx),
            offset_of!(MixerRecord, efx_copy),
        ),
        (offset_of!(MixerRecord, pan), usize::MAX),
    ];
    let mut group = 0;
    while group < fields.len() {
        let (first, copy) = MIXER_RECORD_GROUPS[group];
        assert!(first as usize == fields[group].0);
        match copy {
            Some(copy) => assert!(copy as usize == fields[group].1),
            None => assert!(fields[group].1 == usize::MAX),
        }
        group += 1;
    }
};

// The live mixer, as QEMU shows it after Mixer Control CCs for each value.

/// Offset of the live mixer block in `settings_image`: mixer block 4.
/// `mixer_state` and `mixer_state_tail` lie in it.
pub const MIXER_LIVE_BLOCK: u32 = 0xc18;
pub const MIXER_RECORD_SIZE: u32 = 0x15;
/// Each channel strip's record: channels 3 to 6 have a pair, of which the
/// first holds the strip's values. `mixer_channel_index` maps to these.
pub const MIXER_CHANNEL_RECORDS: [u32; MIXER_CHANNELS] = [0, 1, 2, 4, 6, 8];
/// A record's MUTE byte, set in both records of a pair.
pub const MIXER_RECORD_MUTE: u32 = 0;
/// Where a record keeps groups HIGH to PAN, and a second copy some keep:
/// the HIGH, MID and LOW gains at 2, 4 and 6 with the bands' frequencies
/// after each, AUX1 and AUX2 at 0xc and 0xd and again at 0x10 and 0x11,
/// EFX at 9 and 0xb, PAN at 8. LEVEL is in the block's tail.
pub const MIXER_RECORD_GROUPS: [(u32, Option<u32>); MIXER_GROUPS - 1] = [
    (2, None),
    (5, None),
    (4, None),
    (6, None),
    (0xc, Some(0x10)),
    (0xd, Some(0x11)),
    (9, Some(0xb)),
    (8, None),
];
/// The CH3 and CH4 MONO and USB 1-2 and 3-4 buttons, each in its strip's
/// first record.
pub const MIXER_RECORD_BUTTON: u32 = 0x12;
/// The block's tail: each record's LEVEL from here, then the COMP button
/// and the effect type.
pub const MIXER_TAIL_LEVELS: u32 = 0xd2;
pub const MIXER_TAIL_COMP: u32 = 0xde;
pub const MIXER_TAIL_EFX_TYPE: u32 = 0xe0;

/// Entries of the `midi_cc_number` setting, `midi_cc_map`: ten six-channel
/// groups and six buttons.
pub const MIDI_CC_ENTRIES: usize = 66;
/// Entries of the `midi_cc_number` setting past the ten six-channel groups:
/// the CH3 and CH4 MONO, USB 1-2 and 3-4, EFX TYPE and COMP buttons.
pub const MIDI_CC_CH3_MONO: usize = 60;
pub const MIDI_CC_CH4_MONO: usize = 61;
pub const MIDI_CC_USB_1_2: usize = 62;
pub const MIDI_CC_USB_3_4: usize = 63;
pub const MIDI_CC_EFX_TYPE: usize = 64;
pub const MIDI_CC_COMP: usize = 65;
const _: () = assert!(MIDI_CC_COMP == MIDI_CC_ENTRIES - 1);
/// A button's CC value on and off.
pub const MIDI_CC_ON: u8 = 0x7f;
pub const MIDI_CC_OFF: u8 = 0;

/// The effects EFX TYPE cycles through: Hall, Room, Spring, Delay and Echo.
/// Type `t` is announced as CC value `(t * 128 + 2) / 5`: 0, 26, 51, 77, 102.
pub const MIXER_EFX_TYPES: u8 = 5;

/// A scene saved or recalled is announced as Program Change, the scene's
/// index the program. Observed in QEMU.
pub const SCENE_PROGRAM_CHANGE: u8 = 0xc0;
