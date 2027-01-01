// L6MAX MAIN 1.10 mixer bindings.

#[allow(unused_imports)]
use super::*;

firmware_functions! {
    pub unsafe fn mixer_get_aux(channel: u32, bus: u32) -> u32, at 0x8000_b080;
    pub unsafe fn mixer_get_level(channel: u32) -> u32, at 0x8000_b0b0;
    pub unsafe fn mixer_get_mute(channel: u32) -> u32, at 0x8000_b0c0;
    pub unsafe fn mixer_get_efx(channel: u32, bus: u32) -> u32, at 0x8000_b0f0;
    /// Returns an EFX parameter by effect type and parameter index.
    pub unsafe fn mixer_get_efx_param(effect_type: EfxType, index: u32) -> u32, at 0x8000_b240;
    pub unsafe fn mixer_get_eq_frequency(channel: u32, band: u32) -> u32, at 0x8000_b120;
    pub unsafe fn mixer_get_eq_gain(channel: u32, band: u32) -> u32, at 0x8000_b140;
    pub unsafe fn mixer_get_pan(channel: u32) -> u32, at 0x8000_b1d0;
    pub unsafe fn mixer_get_channel_flag(slot: u32) -> u32, at 0x8000_b190;
    pub unsafe fn mixer_get_compressor() -> u32, at 0x8000_b1c0;
    pub unsafe fn mixer_get_efx_type(bus: u32) -> EfxType, at 0x8000_b270;
    pub unsafe fn mixer_get_submix(channel: u32) -> u32, at 0x8000_b2a0;
    /// `fn(mapped_channel: u32, value: u8)`; integer arguments use the C ABI word registers.
    pub unsafe fn mixer_set_mute(channel: u32, value: u32) at 0x8000_bb90;
    /// Writes the slot flag and its mirrored UI state (supported slots: 4-7, 8-11).
    pub unsafe fn mixer_set_channel_flag(slot: u32, value: u32) at 0x8000_bc50;
    /// Writes the selected effect type for a bus; observed selector calls use bus 0.
    pub unsafe fn mixer_set_efx_type(bus: u32, effect_type: EfxType) at 0x8000_bd78;
    /// Applies the requested effect type and its stored parameter values.
    /// Returns zero when the type is already selected and no refresh is forced.
    pub unsafe fn mixer_apply_effect_type(effect_type: EfxType, force_refresh: u32) -> u32, at 0x8005_4340;
    /// Applies the currently stored mixer effect type and refreshes its controls.
    pub unsafe fn mixer_apply_effect_type_from_mixer(force_refresh: u32) at 0x8008_8dd8;
    pub unsafe fn mixer_apply_channel_parameter(channel: u32, mode: u32, absolute: u32, delta: i32, value: u32) at 0x8005_3b28;
    pub unsafe fn mixer_channel_index(channel: u32) -> u32, at 0x8005_64b0;
}

firmware_variables! {
    /// Each strip's LEVEL, 0-127.
    pub mixer_channel_levels: [u8; MIXER_STRIP_COUNT as usize], at 0x8046_00a4;
    /// The `EfxType` `mixer_get_efx_type` reports, a byte; see
    /// `MIXER_EFX_POSITIONS`.
    pub mixer_efx_type: u8, at 0x8046_00b2;
    /// The EFX types' parameters: two for each of types 0 to 4 (Hall, Room,
    /// Spring, Delay, Echo), as the settings bank stores them.
    pub mixer_efx_params: [i16; 10], at 0x8046_00b4;
    /// Delay's TIME in ms: `mixer_efx_params` entry 6, named for scenarios
    /// that check it.
    pub mixer_efx_delay_time: i16, at 0x8046_00c0;
    /// 0 off, 1 on.
    pub mixer_compressor: u8, at 0x8046_00b0;
    /// The mixer's settings strips; see `MIXER_CHANNEL_INDEX`.
    pub mixer_strips: [MixerStrip; MIXER_STRIP_COUNT as usize], at 0x8045_ff84;
    /// Channel 1's EQ high gain, `mixer_strips[0].high`, named for scenarios
    /// that check it; 64 is neutral.
    pub mixer_first_channel_eq_high: u8, at 0x8045_ff86;
    /// The EQ gain each 0-127 value sets, in dB: -15 to +15. Read from the
    /// MAIN 1.10 image.
    pub mixer_eq_gain_db: [f32; 128], at 0x800a_5138;
    /// The mid band's frequency each 0-127 value sets, in Hz: 100 to 8000.
    /// Read from the MAIN 1.10 image.
    pub mixer_eq_mid_frequency_hz: [f32; 128], at 0x800a_5738;
}

/// One of the mixer's settings strips. A send stores its value twice. LEVEL
/// is in `mixer_channel_levels` instead.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixerStrip {
    pub mute: u8,
    pub reserved_1: u8,
    pub high: u8,
    pub reserved_3: u8,
    pub mid: u8,
    pub freq: u8,
    pub low: u8,
    pub reserved_7: u8,
    pub pan: u8,
    pub sub_mix: u8,
    pub reserved_10: u8,
    pub sub_mix_copy: u8,
    pub efx: u8,
    pub reserved_13: u8,
    pub efx_copy: u8,
    pub aux1: u8,
    pub aux2: u8,
    pub reserved_17: [u8; 2],
    pub aux1_copy: u8,
    pub aux2_copy: u8,
    /// A global toggle, in the strips `MIXER_TOGGLE_SLOTS` names.
    pub toggle: u8,
    pub reserved_22: [u8; 2],
}

const _: () = {
    use core::mem::offset_of;
    assert!(core::mem::size_of::<MixerStrip>() == MIXER_STRIP_LEN as usize);
    assert!(offset_of!(MixerStrip, toggle) == MIXER_TOGGLE_OFFSET as usize);
    assert!(0x8045_ff84 + offset_of!(MixerStrip, high) == 0x8045_ff86);
    assert!(0x8046_00b4_u32 + 6 * 2 == 0x8046_00c0);
    // The strip's fields are where `MixerSetting::strip_offsets` says.
    let fields: [(MixerSetting, [usize; 2]); 10] = [
        (
            MixerSetting::Mute,
            [offset_of!(MixerStrip, mute), usize::MAX],
        ),
        (
            MixerSetting::High,
            [offset_of!(MixerStrip, high), usize::MAX],
        ),
        (MixerSetting::Mid, [offset_of!(MixerStrip, mid), usize::MAX]),
        (
            MixerSetting::Freq,
            [offset_of!(MixerStrip, freq), usize::MAX],
        ),
        (MixerSetting::Low, [offset_of!(MixerStrip, low), usize::MAX]),
        (MixerSetting::Pan, [offset_of!(MixerStrip, pan), usize::MAX]),
        (
            MixerSetting::SubMix,
            [
                offset_of!(MixerStrip, sub_mix),
                offset_of!(MixerStrip, sub_mix_copy),
            ],
        ),
        (
            MixerSetting::Efx,
            [
                offset_of!(MixerStrip, efx),
                offset_of!(MixerStrip, efx_copy),
            ],
        ),
        (
            MixerSetting::Aux1,
            [
                offset_of!(MixerStrip, aux1),
                offset_of!(MixerStrip, aux1_copy),
            ],
        ),
        (
            MixerSetting::Aux2,
            [
                offset_of!(MixerStrip, aux2),
                offset_of!(MixerStrip, aux2_copy),
            ],
        ),
    ];
    let mut index = 0;
    while index < fields.len() {
        let (setting, offsets) = fields[index];
        let declared = setting.strip_offsets();
        let mut field = 0;
        while field < declared.len() {
            assert!(declared[field] as usize == offsets[field]);
            field += 1;
        }
        index += 1;
    }
};

firmware_functions! {
    /// Selects a stock audio PLL preset and runs the audio clock setup.
    pub unsafe fn native_audio_clock_select(hz: u32, mode: u32) at 0x8002_1240;
}
