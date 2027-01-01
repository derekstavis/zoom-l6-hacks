// L6max MAIN 1.10 configuration and settings bindings.

#[allow(unused_imports)]
use super::*;

firmware_functions! {
    /// Copies live mixer/global values into the settings image and queues a NOR save.
    pub unsafe fn cfg_request_save() at 0x8000_c168;
    /// Initializes the settings task and loads the live settings.
    pub unsafe fn cfg_runtime_init() at 0x8000_b5b0;
    /// Selects the active settings slot and loads the stock payload.
    pub unsafe fn cfg_bank_load(payload: *mut u8) -> i32, at 0x8003_5c98;
    /// Rotates the selected settings slot using the supplied stock payload.
    pub unsafe fn cfg_write_bank(payload: *const u8) at 0x8003_6070;
    /// Sets the setup-required flag. Factory reset sets it to one before saving.
    pub unsafe fn cfg_set_setup_required(required: u8) at 0x8000_ba90;
    /// UI task handler for the periodic settings autosave event. It saves
    /// only when a live setting changed since the last save.
    pub unsafe fn cfg_autosave() at 0x8000_c2c8;
}

firmware_variables! {
    pub mut cfg_active_bank: ActiveBank, at 0x8020_a640;
    /// Live display brightness preference, saved as the settings field
    /// `display_brightness`.
    pub cfg_display_brightness: DisplayBrightness, at 0x8046_0281;
}

/// The settings bank the stock loader selected.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveBank {
    pub slot: SettingsSlot,
    /// The slot's generation marker.
    pub marker: u32,
}

/// A settings slot in NOR.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SettingsSlot(pub u32);

impl SettingsSlot {
    pub const NONE: Self = Self(0);
    pub const A: Self = Self(1);
    pub const B: Self = Self(2);
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DisplayBrightness(pub u8);

impl DisplayBrightness {
    pub const DARK: Self = Self(0);
    pub const MEDIUM: Self = Self(1);
    pub const BRIGHT: Self = Self(2);
}

/// Offset into `cfg_bank_load` where patches hook its read of the active
/// bank's payload: `nor_read(r0 offset, r1 buffer, r2 length)`, with the
/// result in r0. A nonzero result has the caller load defaults.
pub const CFG_BANK_LOAD_PAYLOAD_READ: u32 = 0x104;

/// The UI task posts the autosave event this often, from the end of
/// startup. Measured in MAIN 1.10 under QEMU.
pub const CFG_AUTOSAVE_PERIOD_MS: u64 = 10_000;

firmware_symbols! {
    // Hook sites: call instructions and points inside functions.
    /// The `cfg_bank_load` instruction that reads a settings bank from NOR.
    pub cfg_bank_load_nor_read at 0x8003_5d9c;
}
