use super::{NATIVE_HZ, select_rate, uses_native_44k1};
use crate::rust::prelude::*;

static RATES: [u32; 1] = [NATIVE_HZ];

#[function_entry_hook(native_audio_clock_select)]
unsafe fn select_native_audio_clock(hz: u32, mode: u32) {
    // Keep the stock initialization sequence, its PLL lock wait, and clock
    // routing. The stock 44.1 preset scales the root by exactly 147/160,
    // leaving the integer SAI divider ratios unchanged.
    hook_continue(select_rate(hz), mode)
}

#[cfg_attr(
    sd_l6,
    function_offset_hook(
        usb_start_initializer,
        at = usb_start_stack_setup,
        displaced_len = 4,
        guard_sha256 = "38685404b3cde8dfd5352e2f326f718183a81bdc32afbc327f822ced486e2c61"
    )
)]
#[cfg_attr(
    not(sd_l6),
    function_offset_hook(
        usb_start_initializer,
        at = usb_start_stack_setup,
        displaced_len = 4,
        guard_sha256 = "c391ae5541cd5095c33e5c181a27bfea8c3d1bb17b111d7bc611f3117fd3acb4"
    )
)]
unsafe fn initialize_native_usb_clock() {
    if !uses_native_44k1() {
        return hook_continue();
    }
    // Replace the same registry as the host-selectable patch. Do not
    // overwrite an already modified registry or advertise both rates.
    unsafe {
        if usb_audio_clock_rates.read().is_stock() {
            usb_audio_clock_rates.write(UsbClockRates { count: 1, rates: Ptr::new(RATES.as_ptr()) });
        }
        usb_audio_clock_current_hz.write(NATIVE_HZ);
        usb_audio_rate_hz.write(NATIVE_HZ);
    }
    hook_continue()
}
