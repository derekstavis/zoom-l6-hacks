#![no_std]
#![no_main]
#![allow(unexpected_cfgs)]

#[path = "../../api/patchrt.rs"]
#[macro_use]
pub mod patch_api;
#[path = "../../rate-44k1hz/src/clock.rs"]
mod clock;
#[path = "../../api/l6max/mod.rs"]
mod firmware_bindings;
#[path = "../../rate-44k1hz/src/media.rs"]
mod media;

use core::sync::atomic::{AtomicPtr, AtomicU8, Ordering};
use firmware_bindings::*;
use patch_api::{
    OffsetHookFrame,
    config::{Config, ConfigValue, Status},
    function_entry_hook, function_offset_hook,
};

const NATIVE_HZ: u32 = 44_100;
const STOCK_HZ: u32 = 48_000;
#[derive(Clone, Copy, PartialEq, Eq, ConfigValue)]
#[repr(u32)]
enum SampleRate {
    Hz44100 = NATIVE_HZ,
    Hz48000 = STOCK_HZ,
}

config_keys! {
    namespace "rate-select";
    RATE: SampleRate = { id: 1, schema: 1, default: SampleRate::Hz48000 };
}
const UNSELECTED: u8 = 0;
const ACTIVE_44K1: u8 = 1;
const ACTIVE_STOCK: u8 = 2;
const NOTICE_ERROR: u32 = 0x14;
const SAVE_IDLE: u8 = 0;
const SAVE_FOR_LATER: u8 = 1;
const SAVE_AND_POWER_OFF: u8 = 2;

#[unsafe(link_section = ".data.rate_select")]
static ACTIVE: AtomicU8 = AtomicU8::new(UNSELECTED);
#[unsafe(link_section = ".data.rate_select")]
static SAVE_PENDING: AtomicU8 = AtomicU8::new(SAVE_IDLE);
#[unsafe(link_section = ".data.rate_dialog")]
static DIALOG: AtomicPtr<Dialog> = AtomicPtr::new(core::ptr::null_mut());

type WindowCallback = unsafe extern "C" fn() -> u32;
type InputCallback = unsafe extern "C" fn(u32, u32, u32) -> u32;

// The first 28 bytes are the MAIN 1.10 window record. The remaining fields
// belong only to this patch and are accessed on the UI task.
#[repr(C)]
struct Dialog {
    flags: u32,
    child: u32,
    previous: u32,
    enter: WindowCallback,
    leave: WindowCallback,
    event: InputCallback,
    buttons: &'static [InputCallback; 8],
    labels: [u32; 3],
    choice: u32,
    rate: SampleRate,
}

const _: () = assert!(core::mem::offset_of!(Dialog, labels) == 28);
const YES: u32 = 0;
const NO: u32 = 1;
const WINDOW_LIVE: u32 = 0x106;

static BUTTONS: [InputCallback; 8] = [
    ignore_input,
    ignore_input,
    ignore_input,
    ignore_input,
    back,
    toggle,
    toggle,
    accept,
];

fn service() -> Option<Config> {
    unsafe { Config::connect() }.ok()
}

fn select_rate(stock: u32) -> u32 {
    if ACTIVE.load(Ordering::Relaxed) == UNSELECTED {
        let rate = service().and_then(|config| RATE.read(&config).ok());
        let profile = if rate == Some(SampleRate::Hz44100) {
            ACTIVE_44K1
        } else {
            ACTIVE_STOCK
        };
        let _ = ACTIVE.compare_exchange(UNSELECTED, profile, Ordering::Relaxed, Ordering::Relaxed);
    }
    if uses_native_44k1() { NATIVE_HZ } else { stock }
}

fn uses_native_44k1() -> bool {
    ACTIVE.load(Ordering::Relaxed) == ACTIVE_44K1
}

menu_items! {
    TEXT => "Restart to apply?" => info;
    TEXT => "Yes" => info;
    TEXT => "No" => info;
    SYSTEM => "Sample Rate" => submenu, requires 0x30;
    SUBMENU => "44.1kHz" => action(select_44k1), requires 0x30;
    SUBMENU => "48kHz" => action(select_48k), requires 0x30;
}

unsafe extern "C" fn ignore_input(_: u32, _: u32, _: u32) -> u32 {
    0
}

unsafe fn draw(dialog: *const Dialog) {
    unsafe {
        // Erase the old row polarity before redrawing the text and highlight.
        gui_confirmation_draw(17, 0, 0);
        gui_confirmation_draw(1, 0, (*dialog).choice);
        gui_confirmation_draw(0, 0, 0);
    }
}

unsafe extern "C" fn enter() -> u32 {
    unsafe {
        let dialog = DIALOG.load(Ordering::Relaxed);
        (*dialog).flags = WINDOW_LIVE;
        draw(dialog);
    }
    0
}

unsafe extern "C" fn leave() -> u32 {
    unsafe { gui_confirmation_draw(17, 0, 0) };
    0
}

unsafe fn close_dialog(dialog: *const Dialog) {
    unsafe {
        if current_window.read() == dialog as u32 {
            gui_push_window((*dialog).previous);
        }
    }
}

unsafe extern "C" fn back(state: u32, _: u32, _: u32) -> u32 {
    if state == 1 && SAVE_PENDING.load(Ordering::Relaxed) != SAVE_AND_POWER_OFF {
        unsafe { close_dialog(DIALOG.load(Ordering::Relaxed)) };
    }
    0
}

unsafe extern "C" fn toggle(state: u32, _: u32, _: u32) -> u32 {
    if state == 1 && SAVE_PENDING.load(Ordering::Relaxed) != SAVE_AND_POWER_OFF {
        unsafe {
            let dialog = DIALOG.load(Ordering::Relaxed);
            (*dialog).choice ^= 1;
            draw(dialog);
        }
    }
    0
}

unsafe extern "C" fn accept(state: u32, _: u32, _: u32) -> u32 {
    if state != 1 || SAVE_PENDING.load(Ordering::Relaxed) != SAVE_IDLE {
        return 0;
    }
    unsafe {
        let dialog = DIALOG.load(Ordering::Relaxed);
        let mode = if (*dialog).choice == YES {
            SAVE_AND_POWER_OFF
        } else {
            SAVE_FOR_LATER
        };
        if let Some(config) = service()
            && RATE.stage(&config, (*dialog).rate).is_ok()
        {
            if config.status() == Status::Ready {
                finish_save(mode, true);
                return 0;
            }
            if config.request_save().is_ok() {
                SAVE_PENDING.store(mode, Ordering::Relaxed);
                if mode == SAVE_FOR_LATER {
                    close_dialog(dialog);
                } else {
                    gui_busy_overlay_show(0);
                }
                return 0;
            }
        }
        finish_save(mode, false);
    }
    0
}

unsafe fn finish_save(mode: u8, saved: bool) {
    unsafe {
        let dialog = DIALOG.load(Ordering::Relaxed);
        if mode == SAVE_AND_POWER_OFF && SAVE_PENDING.load(Ordering::Relaxed) == SAVE_AND_POWER_OFF
        {
            gui_busy_overlay_hide();
        }
        SAVE_PENDING.store(SAVE_IDLE, Ordering::Relaxed);
        if saved
            && mode == SAVE_AND_POWER_OFF
            && current_window.read() == dialog as u32
            && !matches!(rec_mode.read(), 1 | 2)
        {
            // The same UI event posted by a long press of the Power button.
            // It goes through stock shutdown, not through update or reset.
            if panel_ui_event_queue_send(1, 0, 4, 0, 0) == 0 {
                return;
            }
        }
        close_dialog(dialog);
        if !saved || mode == SAVE_AND_POWER_OFF {
            gui_notification_show(NOTICE_ERROR);
        }
    }
}

fn open_dialog(rate: SampleRate) -> u32 {
    unsafe {
        if SAVE_PENDING.load(Ordering::Relaxed) != SAVE_IDLE {
            return 0;
        }
        let mut dialog = DIALOG.load(Ordering::Relaxed);
        if dialog.is_null() {
            let labels =
                [b"Restart to apply?".as_slice(), b"Yes", b"No"].map(|text| menu_text_id(text));
            if labels.contains(&0) {
                gui_notification_show(NOTICE_ERROR);
                return 0;
            }
            dialog = pvPortMalloc(core::mem::size_of::<Dialog>()).cast();
            if dialog.is_null() {
                gui_notification_show(NOTICE_ERROR);
                return 0;
            }
            dialog.write(Dialog {
                flags: 0,
                child: 0,
                previous: 0,
                enter,
                leave,
                event: ignore_input,
                buttons: &BUTTONS,
                labels,
                choice: NO,
                rate,
            });
            DIALOG.store(dialog, Ordering::Relaxed);
        }
        (*dialog).choice = NO;
        (*dialog).rate = rate;
        if gui_push_window(dialog as u32) != 0 {
            gui_notification_show(NOTICE_ERROR);
        }
    }
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn select_44k1() -> u32 {
    open_dialog(SampleRate::Hz44100)
}

unsafe extern "C" fn select_48k() -> u32 {
    open_dialog(SampleRate::Hz48000)
}

#[macro_use]
#[path = "../../rate-44k1hz/src/l6max_hooks.rs"]
mod l6max_hooks;

mod hooks {
    l6max_native_rate_hooks! {
        cfg_autosave {
            displaced_len: 4,
            guard_sha256: "786310059ff15d98b8baca34aa01d418624572826d4de8f02f892a475ad2eac0",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        gui_confirmation_draw {
            displaced_len: 4,
            guard_sha256: "d88b5c05c4bfbe559c824f2637a750b85bd65ba239167522cf718753c7f5f834",
            continuation: Linear,
            dynamic_dispatch: false,
        };
    }
}

// Replace only the renderer's title-table load. Other windows still run the
// stock instruction and use the original title and handlers.
#[function_offset_hook(
    gui_confirmation_draw,
    at = 0x118,
    displaced_len = 4,
    guard_sha256 = "51c2d8697b8e6808c52df8214792e110a41e669fbec2289dc6f60280bb86890d"
)]
unsafe fn draw_restart_title(frame: &mut OffsetHookFrame) {
    if let Some(dialog) = unsafe { foreground_dialog() } {
        frame.r1 = unsafe { (*dialog).labels[0] };
        return hook_done();
    }
    hook_continue()
}

// Keep the stock highlight, layout and draw calls, but supply our own text
// for its Execute and Cancel widgets after the renderer sets their polarity.
#[function_offset_hook(
    gui_confirmation_draw,
    at = 0x176,
    displaced_len = 4,
    guard_sha256 = "7ce2740b9fb5d563f86edaef3daf7a2f178a4e8bb4b64ee6a851eed86ff55e29"
)]
unsafe fn draw_restart_choices() {
    unsafe {
        if let Some(dialog) = foreground_dialog() {
            gui_set_widget_resource(8, (*dialog).labels[1]);
            gui_set_widget_resource(9, (*dialog).labels[2]);
        }
    }
    hook_continue()
}

unsafe fn foreground_dialog() -> Option<*const Dialog> {
    let dialog = DIALOG.load(Ordering::Relaxed);
    (!dialog.is_null() && unsafe { current_window.read() } == dialog as u32)
        .then_some(dialog.cast_const())
}

#[function_entry_hook(cfg_autosave)]
unsafe fn notify_rate_save() {
    let pending = SAVE_PENDING.load(Ordering::Relaxed);
    if pending != SAVE_IDLE {
        unsafe {
            match service().map(|config| config.status()) {
                Some(Status::Ready) => finish_save(pending, true),
                Some(Status::Dirty | Status::Queued) => (),
                Some(Status::Failed | Status::Unavailable) | None => finish_save(pending, false),
            }
        }
    }
    hook_continue()
}
