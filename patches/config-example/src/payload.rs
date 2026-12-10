#![cfg_attr(not(sd_composed), no_std)]
#![cfg_attr(not(sd_composed), no_main)]
#![allow(unexpected_cfgs)]

#[cfg(not(sd_composed))]
#[path = "../../api/rust/mod.rs"]
#[macro_use]
pub mod patch_api;
#[cfg(sd_composed)]
use crate::{firmware_bindings, patch_api};
#[cfg(not(sd_composed))]
#[path = "../../api/firmware/l6max/mod.rs"]
mod firmware_bindings;

use firmware_bindings::gui_notification_show;
use patch_api::config::Config;

config_keys! {
    namespace "config-example";
    ENABLED: bool = { id: 1, schema: 1, default: false };
}

menu_items! {
    SYSTEM => "Set SD preference" => action(set_preference);
    SYSTEM => "Read SD preference" => action(read_preference);
}

unsafe extern "C" fn set_preference() -> u32 {
    if unsafe { Config::connect() }
        .and_then(|config| {
            ENABLED
                .stage(&config, true)
                .and_then(|()| config.request_save())
        })
        .is_err()
    {
        unsafe { gui_notification_show(0x14) };
    }
    0
}

unsafe extern "C" fn read_preference() -> u32 {
    let enabled = unsafe { Config::connect() }.and_then(|config| ENABLED.read(&config));
    unsafe { gui_notification_show(if enabled == Ok(true) { 0x0f } else { 0x14 }) };
    0
}
