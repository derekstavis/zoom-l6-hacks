// L6max MAIN 1.10 panel and UI-event bindings.

firmware_functions! {
    /// Applies one of the stock nine-segment patterns to an encoder ring.
    /// `ring` is 0..8 exclusive, pattern 0 accepts values 0..44, and pattern 1 accepts 0..40.
    pub unsafe fn l6max_encoder_ring_pattern_apply(ring: u32, pattern: u32, value: u32) at 0x8000_c4f0;

    /// Stores a brightness code for one panel-matrix output slot.
    pub unsafe fn l6max_panel_led_value_store(slot: u32, mode: u32, brightness: u32) at 0x8003_3348;

    /// Route-0 main-button event handler. `event` points to the five-word UI
    /// event and `context` is the current window/controller context.
    pub unsafe fn panel_handle_main_button_event(event: *const u32, context: *mut u32) at 0x8003_6a40;

    /// Handles a physical TAP button press on L6max MAIN.
    pub unsafe fn l6max_tap_press_handler() at 0x8005_5468;

    /// Selects the recorder's encoder parameter page (`mode` 6 is EFX).
    /// `event` 1 applies the selection through the stock panel path.
    pub unsafe fn l6max_panel_select_parameter_mode(mode: u32, event: u32) at 0x8005_3bb0;

    /// Enqueue a five-word event through the stock UI queue. The fifth word is
    /// passed on the caller's stack per AAPCS.
    pub unsafe fn panel_ui_event_queue_send(source: u32, kind: u32, event: u32, reserved: u32, reserved2: u32) -> u32, at 0x8002_8088;
}

firmware_symbols! {
    /// End of `panel_handle_main_button_event`.
    pub panel_handle_main_button_event_end at 0x8003_728c;
    /// Submits the Play event to its queue.
    pub play_event_submit at 0x8004_5458;
    /// Where `play_event_submit` returns its queue-send result.
    pub play_event_send_return at 0x8002_80a0;
}

firmware_variables! {
    pub panel_key_state: u8, at 0x8088_3554;
    /// The encoders' parameter mode: 9 is LEVEL.
    pub panel_parameter_mode: u8, at 0x8046_2d2c;
}

/// Key-reader table mapping panel targets to keys.
pub const PANEL_KEY_TABLE: u32 = 0x800c_48c4;

/// The panel MCU reports a key to MAIN on its UART as three bytes: this
/// status for a press (a switch turned on), `PANEL_KEY_RELEASE` for a
/// release, then the key's column and row from `panel_key_position`.
pub const PANEL_KEY_PRESS: u8 = 0x91;
pub const PANEL_KEY_RELEASE: u8 = 0x90;

/// The (row, column) the panel reports for control `target`, the host
/// control id. MAIN controls have no panel report.
pub const fn panel_key_position(target: u32) -> Option<(u8, u8)> {
    Some(match target {
        1 => (5, 5),
        2 => (4, 5),
        3 => (7, 5),
        6 => (6, 5),
        7..=46 => (((target - 7) / 5) as u8, ((target - 7) % 5 + 1) as u8),
        47 => (0, 0),
        _ => return None,
    })
}

firmware_variables! {
    /// The four sound-pad lamps, LED records 0x1b-0x1e: a value byte and a
    /// mode byte each, as SoundPadLed stores them through
    /// `l6max_panel_led_value_store`.
    pub sound_pad_lamps: [u16; 4], at 0x805d_b31e;
}

firmware_functions! {
    /// Drive the active-low Record lamp via the stock GPIO writer.
    pub unsafe fn l6max_record_lamp_set(on: u32) at 0x8002_1eb8;
    /// Set the Play/Stop lamp. States 0 and 1 select off and steady on.
    pub unsafe fn l6max_play_lamp_set(state: u32) at 0x8000_c680;
}

/// First of four consecutive route-0 events for the physical Scene buttons.
pub const UI_EVENT_SCENE_A: u32 = 0x26;

/// Route-0 Play/Stop button event. Word 1 is zero on press.
pub const UI_EVENT_PLAY_STOP: u32 = 44;
/// Route-0 MENU button event.
pub const UI_EVENT_MENU: u32 = 46;
