//! The mixer's getters and setters, the encoder path and the panel's rings.
use super::{Call, Service};
use crate::Error;
use crate::mixer::{self, Parameter};
use firmware_api::l6max::{
    MIXER_CHANNEL_INDEX, MIXER_CHANNELS, MIXER_ENCODER_BURST_MS, MIXER_ENCODER_FAST_STEP,
    MIXER_ENCODER_FIRST_STEP, MIXER_ENCODER_MODES, MixerGlobal, MixerSetting,
};

/// What the panel shows and remembers of the mixer.
#[derive(Clone, Debug)]
pub struct Panel {
    /// The setting the encoders edit.
    pub mode: MixerSetting,
    /// Each ring's stock pattern and position.
    pub rings: [(u32, u32); MIXER_CHANNELS],
    /// When each channel's last detent arrived, for acceleration.
    last_detent_ms: [Option<u64>; MIXER_CHANNELS],
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            mode: MixerSetting::Level,
            rings: [(0, 0); MIXER_CHANNELS],
            last_detent_ms: [None; MIXER_CHANNELS],
        }
    }
}

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "mixer_get_aux" => get_aux,
        "mixer_get_level" => |call, args| getter(call, MixerSetting::Level, args[0]),
        "mixer_get_mute" => |call, args| getter(call, MixerSetting::Mute, args[0]),
        "mixer_get_efx" => |call, args| getter(call, MixerSetting::Efx, args[0]),
        "mixer_get_pan" => |call, args| getter(call, MixerSetting::Pan, args[0]),
        "mixer_get_submix" => |call, args| getter(call, MixerSetting::SubMix, args[0]),
        "mixer_get_eq_gain" => get_eq_gain,
        "mixer_get_eq_frequency" => get_eq_frequency,
        "mixer_get_channel_flag" => get_channel_flag,
        "mixer_get_compressor" => |call, _| global(call, MixerGlobal::Compressor),
        "mixer_get_efx_type" => |call, _| global(call, MixerGlobal::EfxType),
        "mixer_channel_index" => channel_index,
        "mixer_apply_channel_parameter" => apply_channel_parameter,
        "l6max_panel_select_parameter_mode" => select_parameter_mode,
        "l6max_encoder_ring_pattern_apply" => ring_pattern_apply,
        _ => return None,
    })
}

fn getter(call: &mut Call, setting: MixerSetting, index: u32) -> Result<Option<u32>, Error> {
    Ok(Some(u32::from(mixer::get(&call.guest(), setting, index)?)))
}

fn global(call: &mut Call, global: MixerGlobal) -> Result<Option<u32>, Error> {
    Ok(Some(u32::from(mixer::get_global(&call.guest(), global)?)))
}

fn unsupported(call: &Call, what: String) -> Error {
    Error::Unsupported {
        service: what,
        payload: call.payload.to_owned(),
    }
}

fn get_aux(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    match args[1] {
        0 => getter(call, MixerSetting::Aux1, args[0]),
        1 => getter(call, MixerSetting::Aux2, args[0]),
        bus => Err(unsupported(call, format!("mixer_get_aux for bus {bus}"))),
    }
}

fn get_eq_gain(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    match args[1] {
        0 => getter(call, MixerSetting::High, args[0]),
        1 => getter(call, MixerSetting::Mid, args[0]),
        2 => getter(call, MixerSetting::Low, args[0]),
        band => Err(unsupported(
            call,
            format!("mixer_get_eq_gain for band {band}"),
        )),
    }
}

fn get_eq_frequency(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    match args[1] {
        1 => getter(call, MixerSetting::Freq, args[0]),
        band => Err(unsupported(
            call,
            format!("mixer_get_eq_frequency for band {band}"),
        )),
    }
}

fn get_channel_flag(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    match mixer::toggle_at_slot(args[0]) {
        Some(toggle) => global(call, toggle),
        None => Err(unsupported(
            call,
            format!("mixer_get_channel_flag for slot {}", args[0]),
        )),
    }
}

fn channel_index(_: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    Ok(Some(
        MIXER_CHANNEL_INDEX
            .get(args[0] as usize)
            .copied()
            .unwrap_or(u32::MAX),
    ))
}

/// One encoder detent: `delta` is +1 or -1. A detent that follows the
/// channel's previous one within a burst moves faster. The change is
/// announced and shown on the ring.
fn apply_channel_parameter(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (channel, mode, absolute, delta) = (args[0] as usize, args[1], args[2], args[3] as i32);
    let Some(&setting) = MIXER_ENCODER_MODES.get(mode as usize) else {
        return Err(unsupported(call, format!("encoder mode {mode}")));
    };
    if channel >= MIXER_CHANNELS || delta == 0 {
        return Ok(Some(0));
    }
    if absolute != 0 {
        return Err(unsupported(call, "an absolute encoder change".into()));
    }
    let now = call.state().now_ms;
    let last = call.state().panel.last_detent_ms[channel].replace(now);
    let step = if last.is_some_and(|last| now.saturating_sub(last) <= MIXER_ENCODER_BURST_MS) {
        MIXER_ENCODER_FAST_STEP
    } else {
        MIXER_ENCODER_FIRST_STEP
    };
    let parameter = Parameter::Channel(setting, channel);
    let value = mixer::value(&call.guest(), parameter)?;
    let next = (i32::from(value) + delta.signum() * i32::from(step)).clamp(0, 127) as u8;
    if next != value {
        mixer::set(&mut call.guest(), parameter, next)?;
        call.site(
            "midi_send_cc",
            &[u32::from(parameter.identifier()), u32::from(next)],
        )?;
        show_ring(call, channel)?;
    }
    Ok(Some(0))
}

/// Select the setting the encoders edit; every ring then shows it.
fn select_parameter_mode(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let Some(&setting) = MIXER_ENCODER_MODES.get(args[0] as usize) else {
        return Err(unsupported(call, format!("parameter mode {}", args[0])));
    };
    call.state().panel.mode = setting;
    call.guest()
        .write(firmware_api::l6max::panel_parameter_mode, &[args[0] as u8])?;
    refresh_rings(call)?;
    Ok(Some(0))
}

fn ring_pattern_apply(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (ring, pattern, position) = (args[0] as usize, args[1], args[2]);
    let limit = if pattern == mixer::RING_FROM_LEFT {
        44
    } else {
        40
    };
    if ring >= MIXER_CHANNELS || pattern > mixer::RING_CENTERED || position > limit {
        return Ok(Some(0));
    }
    call.state().panel.rings[ring] = (pattern, position);
    Ok(Some(0))
}

/// Show channel `channel`'s value of the selected setting on its ring.
pub fn show_ring(call: &mut Call, channel: usize) -> Result<(), Error> {
    let setting = call.state().panel.mode;
    let value = mixer::value(&call.guest(), Parameter::Channel(setting, channel))?;
    let (pattern, position) = mixer::ring_position(setting, value);
    call.site(
        "l6max_encoder_ring_pattern_apply",
        &[channel as u32, pattern, position],
    )?;
    Ok(())
}

pub fn refresh_rings(call: &mut Call) -> Result<(), Error> {
    for channel in 0..MIXER_CHANNELS {
        show_ring(call, channel)?;
    }
    Ok(())
}
