//! Effect selection and the audio path's effect stage. The EFX TYPE setting
//! selects a stock effect; selecting one clears the shared effect workspace,
//! and each audio block the stream wrapper publishes the selected effect's
//! callback, which the audio path then calls with the block's effect send.
//! The stock effects' own processing is not modelled.
use super::{Call, Service};
use crate::Error;
use firmware_api::l6max::{self, EfxType};

/// The effect the mixer has applied, if any, and what TAP has done.
#[derive(Default)]
pub struct Dsp {
    pub applied: Option<u32>,
    /// When the current run of taps happened, the last few.
    pub taps: Vec<u64>,
    /// The lamp pattern of EFX TYPE's first position.
    pub pattern: TapPattern,
}

/// The lamp pattern TAP starts on EFX TYPE's first position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TapPattern {
    /// Not started: the lamp is dark.
    #[default]
    Rest,
    /// Started at this ms; once it has run it holds the lamp lit.
    Running(u64),
    /// Stopped by a tap: the lamp stays lit.
    Stopped,
}

impl TapPattern {
    /// Whether the TAP lamp is lit at `now`, on EFX TYPE's first position.
    pub fn lit(self, now: u64) -> bool {
        let start = match self {
            TapPattern::Rest => return false,
            TapPattern::Stopped => return true,
            TapPattern::Running(start) => start + l6max::TAP_PATTERN_START_MS,
        };
        let Some(mut elapsed) = now.checked_sub(start) else {
            return false;
        };
        for (period, lit, count) in l6max::TAP_PATTERN {
            if elapsed < period * count {
                return elapsed % period < lit;
            }
            elapsed -= period * count;
        }
        true
    }

    /// Whether the pattern has run and now holds the lamp lit.
    fn holding(self, now: u64) -> bool {
        let length: u64 = l6max::TAP_PATTERN
            .iter()
            .map(|(period, _, count)| period * count)
            .sum();
        matches!(self, TapPattern::Running(start) if now >= start + l6max::TAP_PATTERN_START_MS + length)
    }
}

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "mixer_set_efx_type" => set_efx_type,
        "mixer_apply_effect_type" => apply_effect_type,
        "mixer_apply_effect_type_from_mixer" => apply_effect_type_from_mixer,
        "dsp_effect_workspace_clear" => workspace_clear,
        "l6max_tap_press_handler" => tap_press,
        "dsp_stream_callback" => stream_callback,
        // The live mixer's own work and AINR's processing are not
        // modelled: the HLE mixes in Rust and keeps the planes as they are.
        "dsp_live_frame_mixer" => |_, _| Ok(None),
        "dsp_live_ainr_veneer" => |_, _| Ok(Some(0)),
        _ => return None,
    })
}

/// The stock callback for stored EFX type `effect_type`, as
/// `dsp_active_effect_callback` holds it (Thumb bit set), or 0 for an effect
/// the HLE does not model.
pub fn stock_callback(effect_type: EfxType) -> u32 {
    match effect_type {
        EfxType::ROOM => l6max::dsp_room_effect_callback_runtime | 1,
        EfxType::SPRING => l6max::dsp_spring_effect_callback_runtime | 1,
        _ => 0,
    }
}

/// The `mixer_efx_params` index of the TIME TAP sets on `effect_type`.
pub fn tap_time_param(effect_type: EfxType) -> Option<u32> {
    match effect_type {
        EfxType::DELAY => Some(l6max::MIXER_EFX_DELAY_TIME),
        EfxType::ECHO => Some(l6max::MIXER_EFX_ECHO_TIME),
        _ => None,
    }
}

/// `l6max_tap_press_handler()`: on Delay and Echo a tap sets TIME from the
/// run of taps; on EFX TYPE's first position it starts or stops the lamp
/// pattern.
fn tap_press(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    let now = call.state().now_ms;
    let effect_type = u32::from(call.guest().u8(l6max::mixer_efx_type)?);
    if effect_type == l6max::EfxType::FIRST_POSITION.0 {
        let dsp = &mut call.state().dsp;
        dsp.pattern = match dsp.pattern {
            TapPattern::Rest | TapPattern::Stopped => TapPattern::Running(now),
            running if running.holding(now) => TapPattern::Stopped,
            running => running,
        };
        return Ok(None);
    }
    let Some(index) = tap_time_param(EfxType(effect_type)) else {
        return Ok(None);
    };
    let taps = &mut call.state().dsp.taps;
    if taps
        .last()
        .is_some_and(|last| now - last > l6max::TAP_RESET_MS)
    {
        taps.clear();
    }
    taps.push(now);
    if taps.len() > l6max::TAP_INTERVALS + 1 {
        taps.remove(0);
    }
    if taps.len() < 2 {
        return Ok(None);
    }
    let mean = (taps[taps.len() - 1] - taps[0]) / (taps.len() as u64 - 1);
    let time = mean.min(l6max::TAP_TIME_MAX_MS) as u16;
    call.guest()
        .write(l6max::mixer_efx_params + 2 * index, &time.to_le_bytes())?;
    Ok(None)
}

/// `mixer_set_efx_type(bus, type)`: store the type and apply it.
fn set_efx_type(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (bus, effect_type) = (args[0], args[1]);
    if bus != 0 {
        return Ok(None);
    }
    call.guest()
        .write(l6max::mixer_efx_type, &[effect_type as u8])?;
    call.site("mixer_apply_effect_type", &[effect_type, 0])?;
    Ok(None)
}

/// `mixer_apply_effect_type(type, force_refresh)`: a new type, or a forced
/// refresh, clears the workspace and selects the type.
fn apply_effect_type(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (effect_type, force) = (args[0], args[1]);
    if force != 0 || call.state().dsp.applied != Some(effect_type) {
        call.site("dsp_effect_workspace_clear", &[])?;
        call.state().dsp.applied = Some(effect_type);
    }
    Ok(Some(0))
}

fn apply_effect_type_from_mixer(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let effect_type = u32::from(call.guest().u8(l6max::mixer_efx_type)?);
    call.site("mixer_apply_effect_type", &[effect_type, args[0]])?;
    Ok(None)
}

fn workspace_clear(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    call.guest().fill(
        l6max::dsp_effect_workspace,
        l6max::DSP_EFFECT_WORKSPACE_BYTES,
        0,
    )?;
    Ok(None)
}

/// Publish the applied effect's callback for the coming block.
fn stream_callback(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    let callback = call
        .state()
        .dsp
        .applied
        .map_or(0, |t| stock_callback(EfxType(t)));
    call.guest()
        .set_u32(l6max::dsp_active_effect_callback, callback)?;
    Ok(None)
}
