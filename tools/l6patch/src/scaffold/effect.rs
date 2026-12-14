//! Starting effect. Replace the silent wet output with the intended DSP.

pub const EFFECT_STATE_BYTES: usize = 0;

/// # Safety
/// The router must provide the stock effect workspace.
pub unsafe fn initialize_effect(_state: *mut u8) {}

/// # Safety
/// The router must provide the initialized workspace for this effect.
pub unsafe fn process_sample(_state: *mut u8, _left: f32, _right: f32) -> (f32, f32) {
    (0.0, 0.0)
}
