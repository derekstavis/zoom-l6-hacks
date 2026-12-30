use core::sync::atomic::{AtomicPtr, AtomicU8, Ordering};
use crate::rust::config::{Config, ConfigValue, Status};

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

// A window record, extended with fields that belong only to this patch
// and are accessed on the UI task.
#[repr(C)]
struct Dialog {
    window: Window,
    labels: [TextId; 3],
    choice: u32,
    rate: SampleRate,
}

const YES: u32 = 0;
const NO: u32 = 1;
const WINDOW_LIVE: u32 = 0x106;

static BUTTONS: [Callback<WindowInput>; 8] = [
    Callback::new(ignore_input),
    Callback::new(ignore_input),
    Callback::new(ignore_input),
    Callback::new(ignore_input),
    Callback::new(back),
    Callback::new(toggle),
    Callback::new(toggle),
    Callback::new(accept),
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
        gui_confirmation_draw(ConfirmationCommand::CLEAR, 0, 0);
        gui_confirmation_draw(ConfirmationCommand::DRAW, 0, (*dialog).choice);
        gui_confirmation_draw(ConfirmationCommand::PUBLISH, 0, 0);
    }
}

unsafe extern "C" fn enter() -> u32 {
    unsafe {
        let dialog = DIALOG.load(Ordering::Relaxed);
        (*dialog).window.flags = WINDOW_LIVE;
        draw(dialog);
    }
    0
}

unsafe extern "C" fn leave() -> u32 {
    unsafe { gui_confirmation_draw(ConfirmationCommand::CLEAR, 0, 0) };
    0
}

unsafe fn close_dialog(dialog: *const Dialog) {
    unsafe {
        if current_window.read() == dialog.cast() {
            gui_push_window((*dialog).window.previous.get());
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
                    gui_busy_overlay_show(BusyOverlay::Hourglass);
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
            && current_window.read() == dialog.cast_const().cast()
            && !matches!(rec_mode.read(), RecMode::RECORDING | RecMode::PLAYING)
        {
            // The same UI event posted by a long press of the Power button.
            // It goes through stock shutdown, not through update or reset.
            if panel_ui_event_queue_send(UiRoute::SYSTEM, 0, UiEventId::POWER_OFF, 0, 0) == 0 {
                return;
            }
        }
        close_dialog(dialog);
        if !saved || mode == SAVE_AND_POWER_OFF {
            gui_notification_show(NotificationId(NOTICE_ERROR));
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
            if labels.contains(&TextId(0)) {
                gui_notification_show(NotificationId(NOTICE_ERROR));
                return 0;
            }
            dialog = pvPortMalloc(core::mem::size_of::<Dialog>()).cast();
            if dialog.is_null() {
                gui_notification_show(NotificationId(NOTICE_ERROR));
                return 0;
            }
            dialog.write(Dialog {
                window: Window {
                    flags: 0,
                    child: Ptr::NULL,
                    previous: Ptr::NULL,
                    enter: Callback::new(enter),
                    leave: Callback::new(leave),
                    input: Callback::new(ignore_input),
                    buttons: Ptr::new(&BUTTONS),
                },
                labels,
                choice: NO,
                rate,
            });
            DIALOG.store(dialog, Ordering::Relaxed);
        }
        (*dialog).choice = NO;
        (*dialog).rate = rate;
        if gui_push_window(dialog.cast_const().cast()) != 0 {
            gui_notification_show(NotificationId(NOTICE_ERROR));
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

// Replace only the renderer's title-table load. Other windows still run the
// stock instruction and use the original title and handlers.
#[function_offset_hook(
    gui_confirmation_draw,
    at = gui_confirmation_title_load,
    displaced_len = 4,
    guard_sha256 = "51c2d8697b8e6808c52df8214792e110a41e669fbec2289dc6f60280bb86890d"
)]
unsafe fn draw_restart_title(frame: &mut OffsetHookFrame) {
    if let Some(dialog) = unsafe { foreground_dialog() } {
        frame.r1 = unsafe { (*dialog).labels[0].0 };
        return hook_done();
    }
    hook_continue()
}

// Keep the stock highlight, layout and draw calls, but supply our own text
// for its Execute and Cancel widgets after the renderer sets their polarity.
#[function_offset_hook(
    gui_confirmation_draw,
    at = gui_confirmation_choices_set,
    displaced_len = 4,
    guard_sha256 = "7ce2740b9fb5d563f86edaef3daf7a2f178a4e8bb4b64ee6a851eed86ff55e29"
)]
unsafe fn draw_restart_choices() {
    unsafe {
        if let Some(dialog) = foreground_dialog() {
            gui_set_widget_resource(WidgetId::MENU_ROWS[0], (*dialog).labels[1]);
            gui_set_widget_resource(WidgetId::MENU_ROWS[1], (*dialog).labels[2]);
        }
    }
    hook_continue()
}

unsafe fn foreground_dialog() -> Option<*const Dialog> {
    let dialog = DIALOG.load(Ordering::Relaxed);
    (!dialog.is_null() && unsafe { current_window.read() } == dialog.cast_const().cast())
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
