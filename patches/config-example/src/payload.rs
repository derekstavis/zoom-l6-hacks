#![allow(unexpected_cfgs)]

use crate::rust::prelude::*;
use crate::rust::config::Config;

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
        unsafe { gui_notification_show(NotificationId(0x14)) };
    }
    0
}

unsafe extern "C" fn read_preference() -> u32 {
    let enabled = unsafe { Config::connect() }.and_then(|config| ENABLED.read(&config));
    unsafe { gui_notification_show(NotificationId(if enabled == Ok(true) { 0x0f } else { 0x14 })) };
    0
}
