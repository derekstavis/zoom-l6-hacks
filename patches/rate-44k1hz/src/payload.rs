#![allow(unexpected_cfgs)]

use crate::rust::prelude::*;
#[cfg(patch_feature = "usb-host")]
mod usb_host;

#[cfg(not(patch_feature = "usb-host"))]
mod clock;
#[cfg(not(patch_feature = "usb-host"))]
mod media;

#[cfg(patch_feature = "selectable-native")]
include!("selectable.rs");

#[cfg(not(patch_feature = "usb-host"))]
const NATIVE_HZ: u32 = 44_100;

#[cfg(not(any(patch_feature = "selectable-native", patch_feature = "usb-host")))]
const fn select_rate(_: u32) -> u32 {
    NATIVE_HZ
}

#[cfg(not(any(patch_feature = "selectable-native", patch_feature = "usb-host")))]
const fn uses_native_44k1() -> bool {
    true
}
