// L6 MAIN 1.10 usb bindings.

firmware_symbols! {
    /// Wrapper that starts the USB device stack.
    pub usb_start_wrapper at 0x8007_3b84;
    /// Gate that enables the USB PHY.
    pub usb_phy_gate at 0x8007_2e88;
}

firmware_functions! {
    /// Initializes the USB device stack before it accepts requests.
    pub unsafe fn usb_start_initializer() -> i32, at 0x8004_1190;
    /// Pushes one mixer block into the USB capture ring.
    pub unsafe fn usb_capture_from_mixer(input: *const f32, frames: usize) at 0x8003_b280;
    /// Pulls from the USB playback ring into four mixer lanes per frame.
    pub unsafe fn usb_playback_to_mixer(output: *mut f32, frames: usize) at 0x8003_b168;
}

firmware_variables! {
    /// Number of allowed frequencies and the pointer to their list.
    pub mut usb_audio_clock_rates: [u32; 2], at 0x8021_429c;
    /// Current frequency of UAC2 clock source 0x28.
    pub mut usb_audio_clock_current_hz: u32, at 0x801f_565c;
    /// USB application stream rate.
    pub mut usb_audio_rate_hz: u32, at 0x8095_fff4;
}

firmware_symbols! {
    /// Original rate list for UAC2 clock source 0x28.
    pub usb_audio_stock_rates at 0x8023_5108;
}
