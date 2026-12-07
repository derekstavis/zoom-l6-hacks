// L6max MAIN 1.10 USB bindings.

firmware_functions! {
    /// Initializes the USB device stack before it accepts requests.
    pub unsafe fn usb_start_initializer() -> i32, at 0x8005_6e28;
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
