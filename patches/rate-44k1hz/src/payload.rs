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

#[cfg(not(sd_l6))]
#[macro_use]
mod l6max_hooks;

#[cfg(patch_feature = "selectable-native")]
include!("selectable.rs");

const NATIVE_HZ: u32 = 44_100;

#[cfg(not(patch_feature = "selectable-native"))]
const fn select_rate(_: u32) -> u32 {
    NATIVE_HZ
}

#[cfg(not(patch_feature = "selectable-native"))]
const fn uses_native_44k1() -> bool {
    true
}

#[cfg(all(not(sd_l6), not(patch_feature = "selectable-native")))]
mod l6max_hook_catalog {
    l6max_native_rate_hooks! {}
}
