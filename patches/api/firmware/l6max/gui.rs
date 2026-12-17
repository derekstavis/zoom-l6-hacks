// L6MAX MAIN 1.10 gui bindings.

firmware_functions! {
    pub unsafe fn gui_notification_is_active() -> u32, at 0x8000_6060;
    pub unsafe fn gui_notification_pop(reason: u32) -> u32, at 0x8000_6110;
    pub unsafe fn gui_notification_tick() at 0x8000_64c0;
    pub unsafe fn gui_notification_show(message: u32) -> u32, at 0x8000_6660;
    pub unsafe fn gui_notification_draw() at 0x8000_68f8;
    /// Busy overlay: mode 0 is an hourglass, 1 an SD card, 2 a bar. It
    /// animates from DisplayCycle2 and pauses notifications until hidden.
    pub unsafe fn gui_busy_overlay_show(mode: u32) at 0x8000_68a1;
    pub unsafe fn gui_busy_overlay_hide() at 0x8000_6371;
    pub unsafe fn gui_notification_bind_text(message: u32) -> u32, at 0x8000_69b0;
    pub unsafe fn gui_notification_request_redraw() -> u32, at 0x8000_65f8;
    pub unsafe fn gui_draw_background(layer: u32) at 0x8000_5e70;
    pub unsafe fn gui_clear_background(background: u32) at 0x8000_5db0;
    pub unsafe fn gui_clear_layer_rect(layer: u32, x0: u32, y0: u32, x1: u32, y1: u32) at 0x8000_5f18;
    pub unsafe fn gui_publish(layer: u32) at 0x8000_5f50;
    pub unsafe fn gui_draw_text_widget(widget: u32) at 0x8000_6ad8;
    pub unsafe fn gui_current_language() -> u32, at 0x8000_afd0;
    pub unsafe fn gui_measure_text_widget(language: u32, widget: u32, out: u32) -> u32, at 0x8000_6d50;
    pub unsafe fn gui_set_localized_widget_text(language: u32, widget: u32, text: u32) -> u32, at 0x8000_6fa8;
    pub unsafe fn gui_set_widget_polarity(widget: u32, polarity: u32) -> u32, at 0x8000_7080;
    pub unsafe fn gui_set_widget_resource(widget: u32, resource: u32) -> u32, at 0x8000_7090;
    pub unsafe fn gui_set_widget_x(widget: u32, x: u32) -> u32, at 0x8000_70a0;
    pub unsafe fn gui_set_widget_y(widget: u32, y: u32) -> u32, at 0x8000_70b0;
    pub unsafe fn gui_set_widget_width(widget: u32, width: u32) -> u32, at 0x8000_70c0;
    pub unsafe fn gui_set_widget_text(widget: u32, text: u32) -> u32, at 0x8000_70d8;
    pub unsafe fn gui_draw_text_layout(language: u32, widget: u32, offset: u32, scroll: u32) -> u32, at 0x8006_1ab0;
    /// Valid slots are `0..GUI_DISPLAY_CALLBACK_COUNT`; firmware does not check the bound.
    pub unsafe fn gui_display_callback_register(slot: u32, callback: u32) at 0x8002_4ed0;
    pub unsafe fn gui_display_callback_unregister(slot: u32) at 0x8002_4eb8;
    /// Stock UI timer service, separate from the six DisplayCycle2 slots.
    pub unsafe fn gui_periodic_callback_register(slot: u32, callback: u32, period_ms: u32) at 0x8000_59b0;
    pub unsafe fn gui_periodic_callback_unregister(slot: u32) at 0x8000_5910;
    pub unsafe fn gui_push_window(window: u32) -> u32, at 0x8008_bd40;
    /// Confirmation renderer only. Commands 0, 1 and 17 publish, draw and clear.
    /// Render type 0 has two choices. This function does not execute them.
    pub unsafe fn gui_confirmation_draw(command: u32, render_type: u32, selected: u32) -> u32, at 0x8002_e4d8;
}

firmware_variables! {
    pub mut notification_slot: u32, at 0x8020_a2a0;
    pub current_window: u32, at 0x8020_2610;
    /// Published compositor frame in SSD1306 page order. The display driver
    /// transfers these bytes to the OLED. Socket reads can span a publish.
    pub gui_display_framebuffer: [u8; 1024], at 0x8052_8c24;
    /// 1 while a notification shows; `gui_notification_is_active` returns it.
    pub notification_active: u8, at 0x8020_a2c0;
    /// 1 while the busy overlay shows. The notification routines never
    /// touch it.
    pub notification_busy: u8, at 0x8020_a2b0;
    /// Five queued notification message IDs.
    pub notification_queue: [i16; 5], at 0x8020_a2a4;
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
    /// Root pointer to the per-language UTF-16 resource-capacity tables.
    pub gui_text_lengths_by_language: u32, at 0x8020_50fc;
    /// Root pointer to the per-language UTF-16 text-resource pointer tables.
    pub gui_text_pointers_by_language: u32, at 0x8020_5118;
    /// GUI descriptor pointer arrays are stored directly at these addresses;
    /// use `.address()` to index their entries.
    pub gui_background_table: u32, at 0x8020_0670;
    pub gui_widget_table: u32, at 0x8020_0af4;
    /// Six-slot DisplayCycle2 callback pointer table; `.address()` is its base.
    pub gui_display_callback_table: u32, at 0x8020_a59c;
    /// Null bitmap-table slot 0 in L6max MAIN 1.10; background drawing skips
    /// bitmap ID 0 before dereferencing the table. knob-dialog uses it as a
    /// persistent state handle while its callback is registered.
    pub mut gui_bitmap_table_entry_0: u32, at 0x8020_73c8;
}

// Fixed table sizes in L6max MAIN 1.10.
pub const GUI_WIDGET_COUNT: usize = 61;
pub const GUI_BACKGROUND_COUNT: usize = 49;
pub const GUI_DISPLAY_CALLBACK_COUNT: usize = 6;
pub const GUI_DISPLAY_WIDTH: u32 = 128;
pub const GUI_DISPLAY_HEIGHT: u32 = 64;
/// Address of the recorder home window descriptor in L6max MAIN 1.10.
pub const GUI_RECORDER_WINDOW: u32 = 0x8020_0408;

/// Callback entry passed to the firmware's display callback table.
pub const GUI_NOTIFICATION_TICK: usize = 0x8000_64c0;

firmware_symbols! {
    /// Schedules a window callback slot (r0) for the current window.
    pub gui_callback_schedule at 0x8008_bd90;
}

/// Window descriptor of the firmware-update dialog.
pub const GUI_UPDATE_DIALOG_WINDOW: u32 = 0x8020_03b4;
/// Window descriptor of the update progress screen; bit 0x100 of its first word marks preparation done.
pub const GUI_UPDATE_PROGRESS_WINDOW: u32 = 0x8020_029c;
/// Read-only descriptor bitmap-table entry 36 points to.
pub const GUI_BITMAP_36_DESCRIPTOR: u32 = 0x800c_b964;

firmware_symbols! {
    /// 50 twelve-byte notification records: three text resource IDs at +2,
    /// a tick count at +8 and flags at +10.
    pub gui_notification_table at 0x8020_2c0c;
}

/// DisplayCycle2 bitmap command. Each vertical chunk of eight pixels is a
/// halfword with black bits in the low byte and coverage in the high byte.
/// The firmware consumes the bitmap synchronously.
#[repr(C)]
pub struct GuiBitmapCommand {
    pub opcode: u32,
    pub pixels: *const u16,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub right: u32,
    pub bottom: u32,
    pub source_right: u32,
    pub reserved: u32,
}

firmware_functions! {
    /// Submits a display command and waits for the display task to consume it.
    pub unsafe fn gui_display_command(command: *const crate::firmware::gui::GuiBitmapCommand) at 0x8002_6218;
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
