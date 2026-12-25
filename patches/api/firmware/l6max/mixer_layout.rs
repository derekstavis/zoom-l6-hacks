// The stock L6max MAIN 1.10 mixer as the panel, MIDI and a debugger observe
// it: where each setting is stored, its value on a fresh device, the
// controller the default CC map gives it, and how the channel rings and
// encoders behave. l6-host-hle runs its mixer from these facts. They were
// measured on the emulated device; see the mixer MIDI protocol page.

/// A per-channel mixer setting, in parameter-identifier order: a setting's
/// identifier for channel `n` (0-7) is its group base plus `n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixerSetting {
    High,
    Freq,
    Mid,
    Low,
    SubMix,
    Aux1,
    Aux2,
    Efx,
    Pan,
    Level,
    Mute,
}

/// The settings the panel's encoders edit, numbered as the stock encoder
/// dispatcher numbers its modes (`mixer_apply_channel_parameter`'s `mode`).
pub const MIXER_ENCODER_MODES: [MixerSetting; 10] = [
    MixerSetting::High,
    MixerSetting::Freq,
    MixerSetting::Mid,
    MixerSetting::Low,
    MixerSetting::Aux1,
    MixerSetting::Aux2,
    MixerSetting::Efx,
    MixerSetting::SubMix,
    MixerSetting::Pan,
    MixerSetting::Level,
];

/// Every per-channel setting, in identifier order.
pub const MIXER_SETTINGS: [MixerSetting; 11] = [
    MixerSetting::High,
    MixerSetting::Freq,
    MixerSetting::Mid,
    MixerSetting::Low,
    MixerSetting::SubMix,
    MixerSetting::Aux1,
    MixerSetting::Aux2,
    MixerSetting::Efx,
    MixerSetting::Pan,
    MixerSetting::Level,
    MixerSetting::Mute,
];

/// A global button-type setting, after the per-channel identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixerGlobal {
    Ch5MonoX2,
    Ch6MonoX2,
    Usb12,
    Usb34,
    EfxType,
    Compressor,
}

/// Every global setting, in identifier order from `MIXER_GLOBAL_BASE`.
pub const MIXER_GLOBALS: [MixerGlobal; 6] = [
    MixerGlobal::Ch5MonoX2,
    MixerGlobal::Ch6MonoX2,
    MixerGlobal::Usb12,
    MixerGlobal::Usb34,
    MixerGlobal::EfxType,
    MixerGlobal::Compressor,
];
pub const MIXER_GLOBAL_BASE: u8 = 0x58;
/// Identifiers `0x00`-`0x5d`.
pub const MIXER_PARAMETER_COUNT: usize = 94;

/// Physical channels with an encoder.
pub const MIXER_CHANNELS: usize = 8;

/// The mixer numbers its strips 0-11: channels 1-4 have one each, the
/// stereo channels 5-8 two, left then right. `mixer_channel_index` maps a
/// physical channel to its first strip; getters and setters take that index.
pub const MIXER_CHANNEL_INDEX: [u32; MIXER_CHANNELS] = [0, 1, 2, 3, 4, 6, 8, 10];
pub const MIXER_STRIP_COUNT: u32 = 12;
/// Strip `n` starts at `mixer_strips + n * MIXER_STRIP_LEN`. A stereo
/// channel's right strip mirrors only MUTE.
pub const MIXER_STRIP_LEN: u32 = 0x18;
/// LEVEL is not in the strip: strip `n`'s level is the byte at
/// `mixer_channel_levels + n`.
/// A global toggle lives in the strip its getter slot names, at this offset:
/// CH 5 and CH 6 MONO x2 in strips 4 and 6, USB 1/2 and USB 3/4 in 8 and 10.
pub const MIXER_TOGGLE_OFFSET: u32 = 0x15;
pub const MIXER_TOGGLE_SLOTS: [u32; 4] = [4, 6, 8, 10];

impl MixerSetting {
    /// First parameter identifier of the setting's eight channels.
    pub const fn identifier_base(self) -> u8 {
        match self {
            Self::High => 0x00,
            Self::Freq => 0x08,
            Self::Mid => 0x10,
            Self::Low => 0x18,
            Self::SubMix => 0x20,
            Self::Aux1 => 0x28,
            Self::Aux2 => 0x30,
            Self::Efx => 0x38,
            Self::Pan => 0x40,
            Self::Level => 0x48,
            Self::Mute => 0x50,
        }
    }

    /// Offsets in a strip that hold the value; a send stores it twice. Empty
    /// for LEVEL, which `mixer_channel_levels` holds.
    pub const fn strip_offsets(self) -> &'static [u32] {
        match self {
            Self::Mute => &[0],
            Self::High => &[2],
            Self::Mid => &[4],
            Self::Freq => &[5],
            Self::Low => &[6],
            Self::Pan => &[8],
            Self::SubMix => &[9, 11],
            Self::Efx => &[12, 14],
            Self::Aux1 => &[15, 19],
            Self::Aux2 => &[16, 20],
            Self::Level => &[],
        }
    }

    /// The value on a fresh device: EQ and PAN centered, sends and levels
    /// down, except channel 1's LEVEL and EFX send.
    pub const fn factory_value(self, channel: usize) -> u8 {
        match (self, channel) {
            (Self::High | Self::Freq | Self::Mid | Self::Low | Self::Pan, _) => 64,
            (Self::Level, 0) => 30,
            (Self::Efx, 0) => 64,
            _ => 0,
        }
    }

    /// The controller the default CC map assigns on channel `n` (0-7).
    pub const fn default_controller(self, channel: usize) -> u8 {
        match self {
            Self::Mute => [93, 94, 95, 102, 103, 104, 105, 106][channel],
            _ => {
                let base = [1, 11, 21, 33, 41, 49, 57, 65, 73, 81];
                base[self.identifier_base() as usize / 8] + channel as u8
            }
        }
    }

    /// How the channel rings show the setting: EQ gains and PAN from the
    /// center, the rest from the left.
    pub const fn centered(self) -> bool {
        matches!(self, Self::High | Self::Mid | Self::Low | Self::Pan)
    }

    /// The mode LED that lights while the setting is selected; MUTE has its
    /// own button per channel instead.
    pub const fn mode_led(self) -> Option<usize> {
        match self {
            Self::High => Some(17),
            Self::Freq => Some(18),
            Self::Mid => Some(19),
            Self::Low => Some(20),
            Self::Aux1 => Some(21),
            Self::Aux2 => Some(22),
            Self::Efx => Some(23),
            Self::SubMix => Some(24),
            Self::Pan => Some(25),
            Self::Level => Some(26),
            Self::Mute => None,
        }
    }
}

impl MixerGlobal {
    /// The controller the default CC map assigns.
    pub const fn default_controller(self) -> u8 {
        match self {
            Self::Ch5MonoX2 => 109,
            Self::Ch6MonoX2 => 110,
            Self::Usb12 => 113,
            Self::Usb34 => 114,
            Self::EfxType => 117,
            Self::Compressor => 119,
        }
    }
}

/// Channel `n`'s MUTE LED is LED `n`.
pub const MIXER_MUTE_LED: usize = 0;
/// Lit whenever the mixer runs.
pub const MIXER_RUNNING_LED: usize = 35;
/// The lamps of the INPUT 1 and 2 Hi-Z, INPUT 1 and 3 48V and channel 5-8
/// mode buttons, in that order, as indices like `MIXER_RUNNING_LED`'s.
/// Each press toggles its lamp; all are off at boot. With both the channel
/// 7 and 8 modes on, QEMU shows their two lamps blinking together, which
/// is not characterized yet.
pub const FRONT_END_LEDS: [usize; 8] = [8, 9, 11, 12, 13, 14, 15, 16];
/// The COMPRESSOR button's lamp, off at boot.
pub const COMPRESSOR_LED: usize = 10;

/// The EFX TYPE control has six positions, `(2 * value + 1) * 6 / 256`: the
/// 0-127 range in six equal parts, each starting at a rounded boundary. The mixer
/// stores position `p` as type `(p + 5) % 6` in `mixer_efx_type`, which
/// `mixer_get_efx_type` reports.
pub const MIXER_EFX_POSITIONS: u8 = 6;
/// Factory position of EFX TYPE.
pub const MIXER_EFX_FACTORY_POSITION: u8 = 2;

/// A received MUTE or global toggle Control Change switches on at this value.
pub const MIXER_TOGGLE_THRESHOLD: u8 = 64;
/// A MUTE button press announces these values.
pub const MIXER_MUTE_ON_VALUE: u8 = 127;
pub const MIXER_MUTE_OFF_VALUE: u8 = 0;

/// Encoder acceleration: in one burst of detents, the first moves the value
/// by 1 and each further detent by 6.
pub const MIXER_ENCODER_FIRST_STEP: u8 = 1;
pub const MIXER_ENCODER_FAST_STEP: u8 = 6;
/// A detent within this many milliseconds of the channel's previous one
/// continues its burst. The emulated panel delivers a burst's detents
/// together; the window is the HLE's choice, not a measured value.
pub const MIXER_ENCODER_BURST_MS: u64 = 100;

/// A ring has nine segments; a segment's brightness grows in five steps, as
/// 1/16, 1/8, 1/4, 1/2 and all of full brightness.
pub const MIXER_RING_SEGMENTS: usize = 9;
pub const MIXER_RING_STEPS: usize = 5;

/// A setting shown from the left uses ring pattern 0, whose 45 positions
/// light segments below `p / 5` fully and segment `p / 5` at brightness step
/// `p % 5`: the value at which each position begins.
pub const MIXER_RING_FROM_LEFT: [u8; 45] = [
    0, 1, 5, 8, 11, 13, 16, 19, 22, 25, 28, 31, 34, 37, 39, 42, 45, 48, 51, 54, 57, 60, 63, 65, 68,
    71, 74, 77, 80, 83, 86, 89, 91, 94, 97, 100, 103, 106, 109, 112, 115, 117, 120, 123, 127,
];

/// A centered setting uses ring pattern 1: the middle segment always lit,
/// position 20 at 64. Above 64 it fills rightward through positions 21-40,
/// each beginning at the value listed; below 64 leftward through 19-0, each
/// beginning at or below the value listed.
pub const MIXER_RING_CENTER_RIGHT: [u8; 20] = [
    65, 69, 72, 75, 78, 81, 85, 88, 91, 94, 97, 101, 104, 107, 110, 113, 116, 120, 123, 127,
];
pub const MIXER_RING_CENTER_LEFT: [u8; 20] = [
    63, 61, 58, 54, 51, 48, 44, 41, 38, 34, 31, 28, 24, 21, 18, 14, 11, 8, 4, 0,
];
