// L6max MAIN 1.10 USB bindings.

firmware_functions! {
    /// Initializes the USB device stack before it accepts requests.
    pub unsafe fn usb_start_initializer() -> i32, at 0x8005_6e28;
    /// Pushes one mixer block into the USB capture ring.
    pub unsafe fn usb_capture_from_mixer(input: *const f32, frames: usize) at 0x8005_0538;
    /// Pulls from the USB playback ring into four mixer lanes per frame.
    pub unsafe fn usb_playback_to_mixer(output: *mut f32, frames: usize) at 0x8005_0420;
}

firmware_variables! {
    /// Number of allowed frequencies and the pointer to their list.
    pub mut usb_audio_clock_rates: [u32; 2], at 0x8020_acd8;
    /// Current frequency of UAC2 clock source 0x28.
    pub mut usb_audio_clock_current_hz: u32, at 0x8020_0220;
    /// USB application stream rate.
    pub mut usb_audio_rate_hz: u32, at 0x8020_ac84;
}

firmware_symbols! {
    /// Original rate list for UAC2 clock source 0x28.
    pub usb_audio_stock_rates at 0x8020_ace8;
}
