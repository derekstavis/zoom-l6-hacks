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

// TAP, as QEMU runs the stock firmware.

/// The TAP button's lamp.
pub const TAP_LED: usize = 33;
/// On Delay and Echo the lamp flashes for 39 ms once every TIME ms, the
/// first time 329 ms after startup's Ready. A changed TIME takes effect after
/// the flash already due.
pub const TAP_FLASH_MS: u64 = 39;
pub const TAP_FIRST_FLASH_AFTER_READY_MS: u64 = 329;
/// TAP sets TIME to the mean of the last four intervals between taps, at
/// most 1,999 ms. A tap more than 3 s after the last one starts a new run of
/// taps: QEMU kept a 2,844 ms interval and dropped a 3,123 ms one.
pub const TAP_INTERVALS: usize = 4;
pub const TAP_TIME_MAX_MS: u64 = 1_999;
pub const TAP_RESET_MS: u64 = 3_000;
/// On EFX TYPE's first position a tap at rest starts a lamp pattern 10 ms
/// later: flashes of these periods and lit lengths, so many of each, then
/// the lamp stays lit. A tap during the pattern is ignored; a tap once the
/// lamp stays lit stops the pattern and leaves the lamp lit.
pub const TAP_PATTERN_START_MS: u64 = 10;
/// (period, lit, count) in ms.
pub const TAP_PATTERN: [(u64, u64, u64); 4] =
    [(199, 99, 6), (149, 74, 4), (99, 49, 4), (49, 24, 20)];

// Channel SIGNAL lamps, as QEMU runs the stock firmware with tone inputs.

/// Channel *n*'s red and green SIGNAL lamps, counting from channel 1.
pub const SIGNAL_RED_LED_FIRST: usize = 44;
pub const SIGNAL_GREEN_LED_FIRST: usize = 52;
/// The lamps change only on a 128 ms tick, the first 15 ms after startup's
/// Ready.
pub const SIGNAL_TICK_MS: u64 = 128;
pub const SIGNAL_FIRST_TICK_AFTER_READY_MS: u64 = 15;
/// Channels 1–4 stay dark until the tick 1,935 ms after Ready, however early
/// their input starts; channels 5–8 light on the first tick.
pub const SIGNAL_MONO_START_AFTER_READY_MS: u64 = 1_935;
/// Green shows one of the five ring brightness steps: the peak input in dBFS
/// at which each step lights, 3 dB apart. Channels 1–4 light 14 dB lower
/// than channels 5–8. Each threshold was measured to within 1 dB.
pub const SIGNAL_MONO_DB: [f32; 5] = [-63.0, -60.0, -57.0, -54.0, -51.0];
pub const SIGNAL_STEREO_DB: [f32; 5] = [-49.0, -46.0, -43.0, -40.0, -37.0];
/// Red lights instead of green at full-scale input: a 0 dBFS sine lit it, a
/// −0.5 dBFS sine did not.
pub const SIGNAL_CLIP_DB: f32 = -0.1;
/// How long after the input's last peak each lamp still shows it: green
/// stayed lit 173 ms after the transport stopped and was dark by 186 ms;
/// red went dark one tick before green. Counted from the input as the
/// mixer hears it, about 60 ms after the transport.
pub const SIGNAL_GREEN_HOLD_MS: u64 = 240;
pub const SIGNAL_RED_HOLD_MS: u64 = 170;
