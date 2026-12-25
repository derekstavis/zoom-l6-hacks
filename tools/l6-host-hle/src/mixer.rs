//! The stock mixer: its settings, kept in guest memory where the firmware
//! keeps them, and how the panel shows and changes them. Every behavior is
//! the one `firmware_api::l6max`'s mixer facts describe.
use crate::Error;
use crate::memory::Guest;
use firmware_api::l6max::{
    self, MIXER_CHANNEL_INDEX, MIXER_CHANNELS, MIXER_EFX_FACTORY_POSITION, MIXER_EFX_POSITIONS,
    MIXER_ENCODER_FAST_STEP, MIXER_ENCODER_FIRST_STEP, MIXER_GLOBAL_BASE, MIXER_GLOBALS,
    MIXER_RING_CENTER_LEFT, MIXER_RING_CENTER_RIGHT, MIXER_RING_FROM_LEFT, MIXER_RING_SEGMENTS,
    MIXER_RING_STEPS, MIXER_SETTINGS, MIXER_STRIP_LEN, MIXER_TOGGLE_OFFSET, MIXER_TOGGLE_SLOTS,
    MIXER_TOGGLE_THRESHOLD, MixerGlobal, MixerSetting,
};

/// One of the 94 values the mixer announces and accepts as Control Change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parameter {
    /// A setting of a physical channel, 0-7.
    Channel(MixerSetting, usize),
    Global(MixerGlobal),
}

impl Parameter {
    pub fn from_identifier(identifier: u8) -> Option<Self> {
        if identifier < MIXER_GLOBAL_BASE {
            let setting = MIXER_SETTINGS[usize::from(identifier / 8)];
            return Some(Self::Channel(setting, usize::from(identifier % 8)));
        }
        MIXER_GLOBALS
            .get(usize::from(identifier - MIXER_GLOBAL_BASE))
            .map(|global| Self::Global(*global))
    }

    pub fn identifier(self) -> u8 {
        match self {
            Self::Channel(setting, channel) => setting.identifier_base() + channel as u8,
            Self::Global(global) => {
                MIXER_GLOBAL_BASE + MIXER_GLOBALS.iter().position(|g| *g == global).unwrap() as u8
            }
        }
    }

    /// Every parameter, in identifier order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..l6max::MIXER_PARAMETER_COUNT as u8).filter_map(Self::from_identifier)
    }

    /// The controller the CC map assigns.
    pub fn controller(self) -> u8 {
        match self {
            Self::Channel(setting, channel) => setting.default_controller(channel),
            Self::Global(global) => global.default_controller(),
        }
    }

    pub fn from_controller(controller: u8) -> Option<Self> {
        Self::all().find(|parameter| parameter.controller() == controller)
    }

    /// Whether the value is on/off rather than 0-127.
    fn toggle(self) -> bool {
        !matches!(
            self,
            Self::Channel(setting, _) if setting != MixerSetting::Mute
        ) && self != Self::Global(MixerGlobal::EfxType)
    }
}

fn strip(index: u32) -> u32 {
    l6max::mixer_strips + index * MIXER_STRIP_LEN
}

/// A strip setting's value, as its getter reports it for mixer strip `index`.
pub fn get(guest: &Guest, setting: MixerSetting, index: u32) -> Result<u8, Error> {
    if index >= l6max::MIXER_STRIP_COUNT {
        return Ok(0);
    }
    match setting {
        MixerSetting::Level => guest.u8(l6max::mixer_channel_levels + index),
        _ => guest.u8(strip(index) + setting.strip_offsets()[0]),
    }
}

/// A global setting as its getter reports it: on/off, or the stored EFX
/// type.
pub fn get_global(guest: &Guest, global: MixerGlobal) -> Result<u8, Error> {
    match global {
        MixerGlobal::EfxType => guest.u8(l6max::mixer_efx_type),
        MixerGlobal::Compressor => guest.u8(l6max::mixer_compressor),
        _ => guest.u8(strip(toggle_slot(global)) + MIXER_TOGGLE_OFFSET),
    }
}

fn toggle_slot(global: MixerGlobal) -> u32 {
    MIXER_TOGGLE_SLOTS[MIXER_GLOBALS.iter().position(|g| *g == global).unwrap()]
}

/// The strip index `mixer_get_channel_flag` takes for a toggle, if it is one.
pub fn toggle_at_slot(slot: u32) -> Option<MixerGlobal> {
    let position = MIXER_TOGGLE_SLOTS.iter().position(|s| *s == slot)?;
    Some(MIXER_GLOBALS[position])
}

/// The value a parameter reports, in getter terms.
pub fn value(guest: &Guest, parameter: Parameter) -> Result<u8, Error> {
    match parameter {
        Parameter::Channel(setting, channel) => get(guest, setting, MIXER_CHANNEL_INDEX[channel]),
        Parameter::Global(global) => get_global(guest, global),
    }
}

/// Store a parameter's value, given in getter terms.
pub fn set(guest: &mut Guest, parameter: Parameter, value: u8) -> Result<(), Error> {
    match parameter {
        Parameter::Channel(MixerSetting::Level, channel) => guest.write(
            l6max::mixer_channel_levels + MIXER_CHANNEL_INDEX[channel],
            &[value],
        ),
        Parameter::Channel(setting, channel) => {
            let index = MIXER_CHANNEL_INDEX[channel];
            let strips = if setting == MixerSetting::Mute && channel >= 4 {
                vec![index, index + 1]
            } else {
                vec![index]
            };
            for strip_index in strips {
                for offset in setting.strip_offsets() {
                    guest.write(strip(strip_index) + offset, &[value])?;
                }
            }
            Ok(())
        }
        Parameter::Global(MixerGlobal::EfxType) => {
            let stored =
                (value % MIXER_EFX_POSITIONS + MIXER_EFX_POSITIONS - 1) % MIXER_EFX_POSITIONS;
            guest.write(l6max::mixer_efx_type, &[stored])
        }
        Parameter::Global(MixerGlobal::Compressor) => {
            guest.write(l6max::mixer_compressor, &[value])
        }
        Parameter::Global(global) => {
            guest.write(strip(toggle_slot(global)) + MIXER_TOGGLE_OFFSET, &[value])
        }
    }
}

/// What a received Control Change value sets: toggles switch at 64, EFX TYPE
/// picks one of its six positions.
pub fn from_control_value(parameter: Parameter, value: u8) -> u8 {
    if parameter == Parameter::Global(MixerGlobal::EfxType) {
        return ((2 * u32::from(value) + 1) * u32::from(MIXER_EFX_POSITIONS) / 256) as u8;
    }
    if parameter.toggle() {
        return u8::from(value >= MIXER_TOGGLE_THRESHOLD);
    }
    value
}

/// Set every value as a fresh device has it.
pub fn lay_out(guest: &mut Guest) -> Result<(), Error> {
    for parameter in Parameter::all() {
        let value = match parameter {
            Parameter::Channel(setting, channel) => setting.factory_value(channel),
            Parameter::Global(MixerGlobal::EfxType) => MIXER_EFX_FACTORY_POSITION,
            Parameter::Global(_) => 0,
        };
        set(guest, parameter, value)?;
    }
    Ok(())
}

/// The values one burst of `detents` encoder detents passes through, from
/// `value`, clamped to 0-127: the first detent moves by 1, each further one
/// by 6. Negative detents turn down.
pub fn turn(value: u8, detents: i32) -> Vec<u8> {
    let mut current = i32::from(value);
    let mut values = Vec::new();
    for detent in 0..detents.unsigned_abs() {
        let step = i32::from(if detent == 0 {
            MIXER_ENCODER_FIRST_STEP
        } else {
            MIXER_ENCODER_FAST_STEP
        });
        let next = (current + step * detents.signum()).clamp(0, 127);
        if next == current {
            break;
        }
        current = next;
        values.push(current as u8);
    }
    values
}

/// A ring's nine segments: the brightness step each shows, 0 for dark and
/// 1-5 for 1/16 up to full brightness.
pub type Ring = [u8; MIXER_RING_SEGMENTS];

/// The stock ring pattern that shows `setting`, and the pattern position
/// for `value`: pattern 0 fills from the left through positions 0-44,
/// pattern 1 from the center through 0-40, 20 being the center.
pub fn ring_position(setting: MixerSetting, value: u8) -> (u32, u32) {
    if !setting.centered() {
        let position = MIXER_RING_FROM_LEFT
            .iter()
            .rposition(|start| value >= *start)
            .unwrap_or(0);
        return (RING_FROM_LEFT, position as u32);
    }
    let away = |table: &[u8], reached: &dyn Fn(u8) -> bool| {
        table
            .iter()
            .rposition(|start| reached(*start))
            .map_or(0, |index| index + 1) as u32
    };
    let position = if value > 64 {
        RING_CENTER + away(&MIXER_RING_CENTER_RIGHT, &|start| value >= start)
    } else {
        RING_CENTER - away(&MIXER_RING_CENTER_LEFT, &|start| value <= start)
    };
    (RING_CENTERED, position)
}

pub const RING_FROM_LEFT: u32 = 0;
pub const RING_CENTERED: u32 = 1;
const RING_CENTER: u32 = 20;

/// The segments a stock ring pattern lights at `position`.
pub fn pattern_ring(pattern: u32, position: u32) -> Ring {
    let mut ring = [0u8; MIXER_RING_SEGMENTS];
    let steps = MIXER_RING_STEPS as i32;
    let brightness = |filled: i32, from: i32| {
        if filled >= steps {
            steps as u8
        } else if filled >= from {
            (filled + 1 - from) as u8
        } else {
            0
        }
    };
    if pattern == RING_FROM_LEFT {
        for (segment, lit) in ring.iter_mut().enumerate() {
            *lit = brightness(position as i32 - segment as i32 * steps, 0);
        }
        return ring;
    }
    let center = MIXER_RING_SEGMENTS / 2;
    ring[center] = steps as u8;
    let (away, direction) = if position >= RING_CENTER {
        ((position - RING_CENTER) as i32, 1)
    } else {
        ((RING_CENTER - position) as i32, -1)
    };
    for step in 0..center as i32 {
        let segment = center as i32 + direction * (step + 1);
        ring[segment as usize] = brightness(away - step * steps, 1);
    }
    ring
}

/// How a channel's ring shows a value of `setting`.
pub fn ring(setting: MixerSetting, value: u8) -> Ring {
    let (pattern, position) = ring_position(setting, value);
    pattern_ring(pattern, position)
}

/// The panel's mixer controls: which blue-button setting the encoders edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub mode: MixerSetting,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            mode: MixerSetting::Level,
        }
    }
}

/// The blue mode button a control name selects.
pub fn mode_control(control: &str) -> Option<MixerSetting> {
    Some(match control {
        "mode-eq-high" => MixerSetting::High,
        "mode-freq" => MixerSetting::Freq,
        "mode-mid" => MixerSetting::Mid,
        "mode-low" => MixerSetting::Low,
        "mode-aux1" => MixerSetting::Aux1,
        "mode-aux2" => MixerSetting::Aux2,
        "mode-efx" => MixerSetting::Efx,
        "mode-sub-mix" => MixerSetting::SubMix,
        "mode-pan" => MixerSetting::Pan,
        "mode-level" => MixerSetting::Level,
        _ => return None,
    })
}

/// The channel whose MUTE button a control name is.
pub fn mute_control(control: &str) -> Option<usize> {
    let channel = control.strip_prefix("ch")?.strip_suffix("-mute")?;
    let channel: usize = channel.parse().ok()?;
    (1..=MIXER_CHANNELS).contains(&channel).then(|| channel - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(ring: Ring) -> u16 {
        ring.iter()
            .enumerate()
            .filter(|(_, b)| **b > 0)
            .fold(0, |mask, (segment, _)| mask | 1 << segment)
    }

    #[test]
    fn rings_match_the_measured_panel() {
        let level = MixerSetting::Level;
        assert_eq!(ring(level, 0), [1, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(ring(level, 4), [2, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(ring(level, 12), [5, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(ring(level, 13), [5, 1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(mask(ring(level, 30)), 0x7);
        assert_eq!(mask(ring(level, 31)), 0x7);
        assert_eq!(mask(ring(level, 100)), 0xff);
        assert_eq!(mask(ring(level, 127)), 0x1ff);
        assert_eq!(ring(level, 127), [5; 9]);
        let pan = MixerSetting::Pan;
        assert_eq!(ring(pan, 64), [0, 0, 0, 0, 5, 0, 0, 0, 0]);
        assert_eq!(ring(pan, 65), [0, 0, 0, 0, 5, 1, 0, 0, 0]);
        assert_eq!(ring(pan, 63), [0, 0, 0, 1, 5, 0, 0, 0, 0]);
        assert_eq!(ring(pan, 0), [5, 5, 5, 5, 5, 0, 0, 0, 0]);
        assert_eq!(ring(pan, 1), [4, 5, 5, 5, 5, 0, 0, 0, 0]);
        assert_eq!(ring(pan, 127), [0, 0, 0, 0, 5, 5, 5, 5, 5]);
        assert_eq!(mask(ring(MixerSetting::High, 70)), 0x30);
    }

    #[test]
    fn encoder_bursts_accelerate() {
        assert_eq!(turn(30, 1), [31]);
        assert_eq!(turn(64, 4), [65, 71, 77, 83]);
        assert_eq!(turn(64, -2), [63, 57]);
        assert_eq!(turn(125, 3), [126, 127]);
        assert_eq!(turn(0, -1), Vec::<u8>::new());
    }

    #[test]
    fn identifiers_and_controllers_round_trip() {
        assert_eq!(Parameter::all().count(), 94);
        for parameter in Parameter::all() {
            assert_eq!(
                Parameter::from_identifier(parameter.identifier()),
                Some(parameter)
            );
            assert_eq!(
                Parameter::from_controller(parameter.controller()),
                Some(parameter)
            );
        }
        assert_eq!(
            Parameter::from_controller(81),
            Some(Parameter::Channel(MixerSetting::Level, 0))
        );
        assert_eq!(
            Parameter::from_controller(106),
            Some(Parameter::Channel(MixerSetting::Mute, 7))
        );
    }

    #[test]
    fn efx_type_positions() {
        let efx = Parameter::Global(MixerGlobal::EfxType);
        assert_eq!(from_control_value(efx, 0), 0);
        assert_eq!(from_control_value(efx, 20), 0);
        assert_eq!(from_control_value(efx, 21), 1);
        assert_eq!(from_control_value(efx, 42), 1);
        assert_eq!(from_control_value(efx, 43), 2);
        assert_eq!(from_control_value(efx, 107), 5);
        assert_eq!(from_control_value(efx, 64), 3);
        assert_eq!(from_control_value(efx, 127), 5);
    }
}
