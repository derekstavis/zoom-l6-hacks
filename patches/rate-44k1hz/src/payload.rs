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

mod clock;
mod media;

const NATIVE_HZ: u32 = 44_100;

const fn select_rate(_: u32) -> u32 {
    NATIVE_HZ
}

const fn uses_native_44k1() -> bool {
    true
}

#[cfg(not(sd_l6))]
#[macro_use]
mod l6max_hooks;
#[cfg(not(sd_l6))]
mod l6max_hook_catalog {
    l6max_native_rate_hooks! {}
}
