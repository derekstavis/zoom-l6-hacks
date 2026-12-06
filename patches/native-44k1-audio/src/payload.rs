#![no_std]
#![no_main]
#![allow(unexpected_cfgs)]

#[path = "../../api/patchrt.rs"]
#[macro_use]
pub mod patch_api;

#[cfg(sd_l6)]
#[path = "../../api/l6/mod.rs"]
mod firmware_bindings;
#[cfg(not(sd_l6))]
#[path = "../../api/l6max/mod.rs"]
mod firmware_bindings;

use firmware_bindings::*;
use patch_api::{function_entry_hook, function_offset_hook};

const NATIVE_HZ: u32 = 44_100;
static RATES: [u32; 1] = [NATIVE_HZ];

mod hook_catalog {
    macro_rules! sites {
        ($usb_guard:literal) => {
            define_function_hooks! {
                firmware_bindings;
                native_audio_clock_select {
                    displaced_len: 6,
                    guard_sha256: "0daca8cc1e99ac4b3769cbbf03b65d8a76c4ba6990d85226bafc0e1e3cd70540",
                    continuation: Linear,
                    dynamic_dispatch: false,
                };
                usb_start_initializer {
                    displaced_len: 6,
                    guard_sha256: $usb_guard,
                    continuation: RelocatedBl,
                    dynamic_dispatch: false,
                };
            }
        };
    }
    #[cfg(sd_l6)]
    sites!("c491f9d0d5ade2131f039d6b654db2b0a00b4382a4f357bb9c7c0c09f1633d0a");
    #[cfg(not(sd_l6))]
    sites!("ac5f9f404c185b63455840b694d263e74180288446f5119ac30114ee3b233e26");
}

#[function_entry_hook(native_audio_clock_select)]
unsafe fn select_native_audio_clock(hz: u32, mode: u32) {
    // Keep the stock initialization sequence, its PLL lock wait, and clock
    // routing. The stock 44.1 preset scales the root by exactly 147/160,
    // leaving the integer SAI divider ratios unchanged.
    let _ = hz;
    hook_continue(NATIVE_HZ, mode)
}

#[cfg_attr(
    sd_l6,
    function_offset_hook(
        usb_start_initializer,
        at = 6,
        displaced_len = 4,
        guard_sha256 = "a89ed90db0c23f45d06864d4c8ea2ae9e9371126ff31894029007c87c409f59f"
    )
)]
#[cfg_attr(
    not(sd_l6),
    function_offset_hook(
        usb_start_initializer,
        at = 6,
        displaced_len = 4,
        guard_sha256 = "c391ae5541cd5095c33e5c181a27bfea8c3d1bb17b111d7bc611f3117fd3acb4"
    )
)]
unsafe fn initialize_native_usb_clock() {
    // Replace the same registry as the host-selectable patch. Do not
    // overwrite an already modified registry or advertise both rates.
    unsafe {
        if usb_audio_clock_rates.read() == [1, usb_audio_stock_rates.address() as u32] {
            usb_audio_clock_rates.write([1, RATES.as_ptr() as u32]);
        }
        usb_audio_clock_current_hz.write(NATIVE_HZ);
        usb_audio_rate_hz.write(NATIVE_HZ);
    }
    hook_continue()
}
