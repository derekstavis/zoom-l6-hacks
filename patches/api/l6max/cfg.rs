// L6max MAIN 1.10 configuration and settings bindings.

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
    /// UI task handler for the periodic settings autosave event.
    pub unsafe fn cfg_autosave() at 0x8000_c2c8;
}

firmware_variables! {
    /// Stock active slot (1 = A, 2 = B, 0 = none) and generation marker.
    pub mut cfg_active_bank: [u32; 2], at 0x8020_a640;
    /// Live display brightness preference (0 Dark, 1 Medium, 2 Bright).
    pub cfg_display_brightness: u8, at 0x8046_0281;
}
