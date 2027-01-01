// L6MAX MAIN 1.10 gui bindings.

#[allow(unused_imports)]
use super::*;

firmware_functions! {
    pub unsafe fn gui_notification_is_active() -> u32, at 0x8000_6060;
    pub unsafe fn gui_notification_pop(reason: u32) -> u32, at 0x8000_6110;
    /// Advances the showing notification. Stock code registers it as a
    /// DisplayCycle2 callback.
    pub unsafe fn gui_notification_tick() at 0x8000_64c0;
    pub unsafe fn gui_notification_show(message: NotificationId) -> u32, at 0x8000_6660;
    pub unsafe fn gui_notification_draw() at 0x8000_68f8;
    /// Busy overlay. It animates from DisplayCycle2 and pauses
    /// notifications until hidden.
    pub unsafe fn gui_busy_overlay_show(mode: BusyOverlay) at 0x8000_68a1;
    pub unsafe fn gui_busy_overlay_hide() at 0x8000_6371;
    pub unsafe fn gui_notification_bind_text(message: NotificationId) -> u32, at 0x8000_69b0;
    pub unsafe fn gui_notification_request_redraw() -> u32, at 0x8000_65f8;
    pub unsafe fn gui_draw_background(background: BackgroundId) at 0x8000_5e70;
    pub unsafe fn gui_clear_background(background: BackgroundId) at 0x8000_5db0;
    pub unsafe fn gui_clear_layer_rect(layer: u32, x0: u32, y0: u32, x1: u32, y1: u32) at 0x8000_5f18;
    pub unsafe fn gui_publish(layer: u32) at 0x8000_5f50;
    pub unsafe fn gui_draw_text_widget(widget: WidgetId) at 0x8000_6ad8;
    /// Empties a text widget's box on its layer.
    pub unsafe fn gui_clear_text_widget(widget: WidgetId) at 0x8000_5fc8;
    pub unsafe fn gui_current_language() -> u32, at 0x8000_afd0;
    pub unsafe fn gui_measure_text_widget(language: u32, widget: WidgetId, out: u32) -> u32, at 0x8000_6d50;
    pub unsafe fn gui_set_localized_widget_text(language: u32, widget: WidgetId, text: TextId) -> u32, at 0x8000_6fa8;
    pub unsafe fn gui_set_widget_polarity(widget: WidgetId, polarity: u32) -> u32, at 0x8000_7080;
    /// Sets the text resource the widget shows.
    pub unsafe fn gui_set_widget_resource(widget: WidgetId, resource: TextId) -> u32, at 0x8000_7090;
    pub unsafe fn gui_set_widget_x(widget: WidgetId, x: u32) -> u32, at 0x8000_70a0;
    pub unsafe fn gui_set_widget_y(widget: WidgetId, y: u32) -> u32, at 0x8000_70b0;
    pub unsafe fn gui_set_widget_width(widget: WidgetId, width: u32) -> u32, at 0x8000_70c0;
    /// Copies the NUL-terminated UTF-16 `text` into the widget's text.
    pub unsafe fn gui_set_widget_text(widget: WidgetId, text: *const u16) -> u32, at 0x8000_70d8;
    pub unsafe fn gui_draw_text_layout(language: u32, widget: WidgetId, offset: u32, scroll: u32) -> u32, at 0x8006_1ab0;
    /// Valid slots are `0..GUI_DISPLAY_CALLBACK_COUNT`; firmware does not check the bound.
    pub unsafe fn gui_display_callback_register(slot: u32, callback: DisplayCallback) at 0x8002_4ed0;
    pub unsafe fn gui_display_callback_unregister(slot: u32) at 0x8002_4eb8;
    /// Stock UI timer service, separate from the six DisplayCycle2 slots.
    pub unsafe fn gui_periodic_callback_register(slot: u32, callback: DisplayCallback, period_ms: u32) at 0x8000_59b0;
    pub unsafe fn gui_periodic_callback_unregister(slot: u32) at 0x8000_5910;
    pub unsafe fn gui_push_window(window: *const Window) -> u32, at 0x8008_bd40;
    /// Schedules window callback slot `slot` of the current window.
    pub unsafe fn gui_callback_schedule(slot: u32) at 0x8008_bd90;
    /// Confirmation renderer only. `DRAW` draws the title band, the title,
    /// the highlight under row `selected` and the two choices; `PUBLISH`
    /// publishes; `CLEAR` erases the title, the highlight and the choices
    /// without publishing, so the screen changes at the next publish.
    /// Render type 0 has two choices. This function does not execute them.
    pub unsafe fn gui_confirmation_draw(command: ConfirmationCommand, render_type: u32, selected: u32) -> u32, at 0x8002_e4d8;
    /// Submits a display command and waits for the display task to consume it.
    pub unsafe fn gui_display_command(command: *const GuiBitmapCommand) at 0x8002_6218;
}

firmware_variables! {
    pub mut notification_slot: u32, at 0x8020_a2a0;
    /// The window on screen.
    pub current_window: *const Window, at 0x8020_2610;
    /// Published compositor frame in SSD1306 page order. The display driver
    /// transfers these bytes to the OLED. Socket reads can span a publish.
    pub gui_display_framebuffer: [u8; 1024], at 0x8052_8c24;
    /// 1 while a notification shows; `gui_notification_is_active` returns it.
    pub notification_active: u8, at 0x8020_a2c0;
    /// 1 while the busy overlay shows. The notification routines never
    /// touch it.
    pub notification_busy: u8, at 0x8020_a2b0;
    /// Five queued notification message IDs.
    pub notification_queue: [i16; GUI_NOTIFICATION_QUEUE_LEN], at 0x8020_a2a4;
    /// The queue slot the next notification is written to.
    pub notification_queue_write: u8, at 0x8020_a2c1;
    pub notification_pause: u8, at 0x8020_a2c8;
    pub mut notification_timer: u16, at 0x8020_a2c4;
    /// The queue slot of the showing or next notification.
    pub notification_queue_read: u8, at 0x8020_a2c2;
    pub mut gui_notification_header_y: u16, at 0x8020_098c;
    pub mut gui_notification_header_polarity: u16, at 0x8020_0986;
    pub mut gui_notification_header_font: u16, at 0x8020_0990;
    pub mut gui_notification_value_y: u16, at 0x8020_099c;
    /// The current language's UTF-16 resource capacities, by text ID.
    pub mut gui_text_lengths_by_language: *mut u16, at 0x8020_50fc;
    /// The current language's UTF-16 text-resource pointers, by text ID.
    pub mut gui_text_pointers_by_language: *mut *mut u16, at 0x8020_5118;
    /// Language 0's capacity and pointer arrays, where the two roots above
    /// point at boot.
    pub gui_text_lengths_language_0: [u16; GUI_TEXT_RESOURCE_COUNT], at 0x8020_4e84;
    pub gui_text_pointers_language_0: [*mut u16; GUI_TEXT_RESOURCE_COUNT], at 0x8020_5624;
    /// The descriptor of each background and text widget, by ID.
    pub mut gui_background_table: [*mut Background; GUI_BACKGROUND_COUNT], at 0x8020_0670;
    pub mut gui_widget_table: [*mut Widget; GUI_WIDGET_COUNT], at 0x8020_0af4;
    /// The six DisplayCycle2 callback slots.
    pub gui_display_callback_table: [Option<DisplayCallback>; GUI_DISPLAY_CALLBACK_COUNT], at 0x8020_a59c;
    /// The descriptor of each bitmap, by ID. Entry 0 is null in L6max MAIN
    /// 1.10: background drawing skips bitmap ID 0 before dereferencing the
    /// table, so knob-dialog keeps a state handle there while its callback
    /// is registered.
    pub mut gui_bitmap_table: [*const Bitmap; GUI_BITMAP_COUNT + 1], at 0x8020_73c8;
    /// Each font's glyph records, sorted by codepoint.
    pub gui_font_glyphs: [*const *const Glyph; GUI_FONT_COUNT], at 0x8020_2bdc;
    /// Each font's glyph count.
    pub gui_font_glyph_counts: [u32; GUI_FONT_COUNT], at 0x800c_40f8;
    /// The confirmation renderer's title text ID for each render type; it
    /// loads its title from here at `GUI_CONFIRMATION_TITLE_LOAD`.
    pub gui_confirmation_titles: [u16; 1], at 0x800c_4730;
    /// The notification messages' records.
    pub gui_notification_table: [NotificationRecord; GUI_NOTIFICATION_RECORDS], at 0x8020_2c0c;
    /// The read-only descriptor bitmap 36 shows.
    pub gui_bitmap_36_descriptor: Bitmap, at 0x800c_b964;
}

// Stock windows.
firmware_variables! {
    /// The recorder home screen.
    pub gui_recorder_window: Window, at 0x8020_0408;
    /// The Date/Time editor: first boot opens it, then the Battery Type
    /// choice in menu context `MenuContext::FIRST_BOOT`.
    pub gui_date_time_window: Window, at 0x8020_03d0;
    /// The firmware-update dialog.
    pub gui_update_dialog_window: Window, at 0x8020_03b4;
    /// The update progress screen; `WINDOW_PREPARED` in its flags marks
    /// preparation done.
    pub gui_update_progress_window: Window, at 0x8020_029c;
}

pub const GUI_FONT_COUNT: usize = 5;
pub const GUI_NOTIFICATION_RECORDS: usize = 50;

/// `gui_busy_overlay_show` modes.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusyOverlay {
    Hourglass = 0,
    SdCard = 1,
    Bar = 2,
}

/// A `gui_confirmation_draw` command. A newtype, not an enum: the function
/// is hooked, so it can receive commands not declared here.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConfirmationCommand(pub u32);

impl ConfirmationCommand {
    pub const PUBLISH: Self = Self(0);
    pub const DRAW: Self = Self(1);
    pub const CLEAR: Self = Self(17);
}

/// Offsets into `gui_confirmation_draw` where patches hook it: its title
/// load, with the title in r1, and the point after it has set the choice
/// widgets' text and polarity.
pub const GUI_CONFIRMATION_TITLE_LOAD: u32 = 0x118;
pub const GUI_CONFIRMATION_CHOICES_SET: u32 = 0x176;
/// Bitmap IDs run from 1 to this; entry 0 of the table is null.
pub const GUI_BITMAP_COUNT: usize = 96;

// Fixed table sizes in L6max MAIN 1.10.
pub const GUI_WIDGET_COUNT: usize = 61;
pub const GUI_BACKGROUND_COUNT: usize = 49;
pub const GUI_DISPLAY_CALLBACK_COUNT: usize = 6;
/// DisplayCycle2 calls its slots about every 100 ms: knob-dialog's 20-tick
/// timeout shows its popup for about two seconds.
pub const GUI_DISPLAY_CYCLE_MS: u64 = 100;
pub const GUI_DISPLAY_WIDTH: u32 = 128;
pub const GUI_DISPLAY_HEIGHT: u32 = 64;

/// A DisplayCycle2 or periodic UI callback.
pub type DisplayCallback = unsafe extern "C" fn();
/// A window's enter or leave callback.
pub type WindowCallback = unsafe extern "C" fn() -> u32;
/// A window's input or button callback, taking `(state, _, _)`: state
/// `WINDOW_BUTTON_PRESSED` on press.
pub type WindowInput = unsafe extern "C" fn(state: u32, _: u32, _: u32) -> u32;

/// A window record. `gui_push_window` sets `previous` to the window it
/// replaces. Some windows extend the record with their own fields after it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Window {
    pub flags: u32,
    pub child: Ptr<Window>,
    pub previous: Ptr<Window>,
    pub enter: Callback<WindowCallback>,
    pub leave: Callback<WindowCallback>,
    pub input: Callback<WindowInput>,
    /// The eight button callbacks.
    pub buttons: Ptr<[Callback<WindowInput>; 8]>,
}

/// `Window::flags` bit of the update progress screen once preparation is done.
pub const WINDOW_PREPARED: u32 = 0x100;
pub const WINDOW_BUTTON_PRESSED: u32 = 1;
/// The recorder window's button callback of function key 1; keys 2 to 4 follow.
pub const WINDOW_BUTTON_FUNCTION_1: usize = 4;

/// A text widget's descriptor.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Widget {
    pub layer: u8,
    pub reserved: u8,
    pub polarity: u16,
    /// The text resource it shows.
    pub resource: u16,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub font: u16,
    pub alignment: u8,
    pub scroll: u8,
}

/// A background's descriptor: a bitmap on a layer, in a box.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Background {
    pub layer: u16,
    pub bitmap: u16,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// A bitmap's descriptor: `ceil(height / 8)` pages of `width` column
/// halfwords, ink in the low byte.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Bitmap {
    pub width: u16,
    pub height: u16,
    pub pixels: Ptr<u16>,
}

/// A font glyph: its codepoint, its advance and height in pixels, and
/// `ceil(height / 8)` pages of `width` column bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub codepoint: u16,
    pub width: u8,
    pub height: u8,
    pub pixels: Ptr<u8>,
}

/// A notification message's record.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NotificationRecord {
    pub reserved: u16,
    /// Its three lines' text resources.
    pub texts: [u16; 3],
    pub ticks: u16,
    pub flags: u16,
}

const _: () = {
    assert!(core::mem::size_of::<Widget>() == 16);
    assert!(core::mem::size_of::<Background>() == 12);
    assert!(core::mem::size_of::<NotificationRecord>() == 12);
    assert!(core::mem::offset_of!(Window, previous) == 8);
    assert!(core::mem::offset_of!(Window, enter) == 12);
    assert!(core::mem::offset_of!(Window, leave) == 16);
    assert!(core::mem::offset_of!(Window, buttons) == 24);
    assert!(core::mem::size_of::<Window>() == 28);
    assert!(core::mem::size_of::<Bitmap>() == 8);
    assert!(core::mem::size_of::<Glyph>() == 8);
};

/// DisplayCycle2 bitmap command. Each vertical chunk of eight pixels is a
/// halfword with black bits in the low byte and coverage in the high byte.
/// The firmware consumes the bitmap synchronously.
#[repr(C)]
pub struct GuiBitmapCommand {
    pub opcode: u32,
    pub pixels: Ptr<u16>,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub right: u32,
    pub bottom: u32,
    pub source_right: u32,
    pub reserved: u32,
}

/// Stock window table order, distinct from route-0 panel event IDs.
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum RecorderKey {
    Record = 1,
    PlayStop,
    Bounce,
    Menu,
    Up,
    Down,
    Confirm,
}

macro_rules! gui_ids {
    ($($(#[$meta:meta])* $name:ident;)+) => {
        $(
            $(#[$meta])*
            ///
            /// A newtype rather than an enum: the firmware has more than this
            /// API declares, and can pass or store any of them.
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct $name(pub u32);

            impl $name {
                pub const fn index(self) -> usize {
                    self.0 as usize
                }
            }
        )+
    };
}

gui_ids! {
    /// A text widget, by index in `gui_widget_table`.
    WidgetId;
    /// A background, by index in `gui_background_table`.
    BackgroundId;
    /// A bitmap, by index in `gui_bitmap_table`.
    BitmapId;
    /// A text resource.
    TextId;
    /// A `gui_notification_show` message.
    NotificationId;
}

firmware_symbols! {
    // Hook sites: call instructions and points inside functions.
    /// The `gui_confirmation_draw` instruction that loads the window's title
    /// table.
    pub gui_confirmation_title_load at 0x8002_e5f0;
    /// The point in `gui_confirmation_draw` after it sets the polarity of the
    /// Execute and Cancel widgets.
    pub gui_confirmation_choices_set at 0x8002_e64e;
}
