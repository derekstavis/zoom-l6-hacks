// L6 MAIN 1.20 usb bindings.

#[allow(unused_imports)]
use super::*;

firmware_symbols! {
    /// Wrapper that starts the USB device stack.
    pub usb_start_wrapper at 0x8007_5244;
    /// Gate that enables the USB PHY.
    pub usb_phy_gate at 0x8007_4548;
}

firmware_functions! {
    /// Initializes the USB device stack before it accepts requests.
    pub unsafe fn usb_start_initializer() -> i32, at 0x8004_2698;
    /// Pushes one mixer block into the USB capture ring.
    pub unsafe fn usb_capture_from_mixer(input: *const f32, frames: usize) at 0x8003_c7a0;
    /// Pulls from the USB playback ring into four mixer lanes per frame.
    pub unsafe fn usb_playback_to_mixer(output: *mut f32, frames: usize) at 0x8003_c688;
}

firmware_variables! {
    /// The frequencies UAC2 clock source 0x28 allows.
    pub mut usb_audio_clock_rates: UsbClockRates, at 0x8010_129c;
    /// Current frequency of UAC2 clock source 0x28.
    pub mut usb_audio_clock_current_hz: u32, at 0x800e_265c;
    /// USB application stream rate.
    pub mut usb_audio_rate_hz: u32, at 0x8084_d474;
}

firmware_variables! {
    /// The stock list `usb_audio_clock_rates` points at.
    pub usb_audio_stock_rates: [u32; 1], at 0x8012_2108;
}

#[cfg(target_pointer_width = "32")]
impl UsbClockRates {
    /// Whether this is the stock list, `usb_audio_stock_rates`.
    pub fn is_stock(self) -> bool {
        self.count == 1 && self.rates.get() == usb_audio_stock_rates.as_ptr().cast()
    }
}

firmware_symbols! {
    // Hook sites: call instructions and points inside functions.
    /// The point in `usb_start_initializer` before the USB stack first
    /// serves requests.
    pub usb_start_stack_setup at 0x8004_269e;
}
