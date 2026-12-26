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
    /// Where the encoder handler calls `mixer_apply_channel_parameter` for
    /// one detent.
    pub encoder_apply_parameter_call at 0x8003_6c74;
    /// End of `panel_handle_main_button_event`.
    pub panel_handle_main_button_event_end at 0x8003_728c;
    /// Submits the Play event to its queue.
    pub play_event_submit at 0x8004_5458;
    /// Where `play_event_submit` returns its queue-send result.
    pub play_event_send_return at 0x8002_80a0;
}

firmware_variables! {
    pub panel_key_state: u8, at 0x8088_3554;
    /// The encoders' parameter mode, as an index into
    /// `MIXER_ENCODER_MODES`: 9 is LEVEL.
    pub panel_parameter_mode: u8, at 0x8046_2d2c;
}

/// Key-reader table mapping panel targets to keys.
pub const PANEL_KEY_TABLE: u32 = 0x800c_48c4;

/// Where MAIN marks panel control `target` held in `panel_key_state`, as
/// (32-bit word, bit), from the panel's key reports. Only the mode keys of
/// panel column 4 have been observed, in QEMU.
pub const fn panel_key_held_bit(target: u32) -> Option<(u32, u32)> {
    Some(match target {
        15 => (4, 1),
        20 => (4, 2),
        25 => (4, 3),
        30 => (4, 4),
        _ => return None,
    })
}

firmware_variables! {
    /// The panel's LED records, one per LED in the host's LED table order:
    /// the brightness code and the mode `l6max_panel_led_value_store` was
    /// given, a byte each. `sound_pad_lamps` is records 0x1b-0x1e.
    pub panel_led_records: [u16; 72], at 0x805d_b2e8;
    /// The four sound-pad lamps, LED records 0x1b-0x1e: a value byte and a
    /// mode byte each, as SoundPadLed stores them through
    /// `l6max_panel_led_value_store`.
    pub sound_pad_lamps: [u16; 4], at 0x805d_b31e;
}

/// The brightness code of a fully lit LED in mode 0, steady. Codes
/// `1 << (s - 1)` are taken to be the five brightness steps, as the rings
/// show them; only 0 and full are modelled.
pub const PANEL_LED_FULL: u32 = 0x10;
/// Sound pads 1-4's lamps are LED records `SOUND_PAD_LED_FIRST` onwards.
/// A pad's lamp is lit steady (mode 0) while a file is assigned, and blinks
/// (mode 2) from a press until its sound ends. Traced in QEMU.
pub const SOUND_PAD_LED_FIRST: usize = 0x1b;
/// Mode 2 shows lit, then dark, for this long each, as the panel's lamp
/// levels show in QEMU; its phase was not measured.
pub const PANEL_LED_BLINK_HALF_MS: u64 = 256;

firmware_functions! {
    /// Drive the active-low Record lamp via the stock GPIO writer.
    pub unsafe fn l6max_record_lamp_set(on: u32) at 0x8002_1eb8;
    /// Set the Play/Stop lamp. States 0 and 1 select off and steady on.
    pub unsafe fn l6max_play_lamp_set(state: u32) at 0x8000_c680;
}

/// Route-1 event of a long Power press, word 1 0. Stock shutdown saves the
/// settings, shows `NOTIFICATION_GOODBYE` `SHUTDOWN_GOODBYE_MS` later and
/// powers off when it goes. Measured in MAIN 1.10 under QEMU.
pub const UI_ROUTE_SYSTEM: u32 = 1;
/// Route-0 event of the Power key: word 1 is 0 on press, 2 once held for
/// `UI_POWER_HOLD_MS`, when the route-1 power-off event follows, and 1 on
/// release. Measured in MAIN 1.10 under QEMU.
pub const UI_EVENT_POWER: u32 = 0;
/// Route-0 event posted as a card is inserted while the device runs.
/// Observed in QEMU.
pub const UI_EVENT_CARD_INSERTED: u32 = 0x45;
pub const UI_POWER_HOLD_MS: u64 = 1_000;
pub const UI_EVENT_POWER_OFF: u32 = 4;
pub const SHUTDOWN_GOODBYE_MS: u64 = 800;

/// Route-0 events of the analog front end's controls: the INPUT 1 and 2
/// Hi-Z buttons, the INPUT 1 and 3 48V buttons, four consecutive events for
/// the channel 5-8 PAD switches, four for the channel 5-8 mode buttons and
/// one for the master SUB MIX switch. A PAD switch turned on posts word 1
/// as 1 and turned off as 0; the SUB MIX switch posts 0 on and 1 off. Each
/// button toggles its lamp in `FRONT_END_LEDS`; the stock handler draws
/// nothing for any of them. Observed in QEMU.
pub const UI_EVENT_INPUT1_HI_Z: u32 = 0x09;
pub const UI_EVENT_INPUT2_HI_Z: u32 = 0x0a;
pub const UI_EVENT_INPUT1_48V: u32 = 0x0b;
pub const UI_EVENT_INPUT3_48V: u32 = 0x0c;
pub const UI_EVENT_CH5_PAD: u32 = 0x0d;
pub const UI_EVENT_CH5_MODE: u32 = 0x11;
pub const UI_EVENT_MASTER_SUBMIX: u32 = 0x2a;
/// First of four consecutive route-0 events for the sound pads. Word 1 is 0
/// on press, 2 once the pad has been held 800 ms and 1 on release.
/// Observed in QEMU.
pub const UI_EVENT_SOUND_PAD_1: u32 = 0x1f;
/// Route-0 event of the MAIN board's TAP button: on a press the stock
/// handler calls `l6max_tap_press_handler`; the release does nothing more.
/// Observed in QEMU.
pub const UI_EVENT_TAP: u32 = 0x23;
/// Route-0 COMPRESSOR button event. Each press toggles `COMPRESSOR_LED`;
/// the stock handler draws nothing. Observed in QEMU.
pub const UI_EVENT_COMPRESSOR: u32 = 0x25;

/// First of four consecutive route-0 events for the physical Scene buttons.
pub const UI_EVENT_SCENE_A: u32 = 0x26;

/// Route-0 events of the recorder buttons: 42 plus the button's slot in a
/// window's key table (`RecorderKey`). Word 1 is 0 on press and 1 on
/// release. Observed in QEMU for every button but Bounce.
pub const UI_EVENT_RECORD: u32 = 43;
/// Route-0 Play/Stop button event.
pub const UI_EVENT_PLAY_STOP: u32 = 44;
pub const UI_EVENT_BOUNCE: u32 = 45;
/// Route-0 MENU button event: recorder function key 1. Keys 2 to 4 follow.
pub const UI_EVENT_MENU: u32 = 46;
pub const UI_EVENT_UP: u32 = 47;
pub const UI_EVENT_DOWN: u32 = 48;
pub const UI_EVENT_CONFIRM: u32 = 49;

/// The panel MCU reports a key to MAIN on its UART as three bytes: this
/// status for a press (a switch turned on), `PANEL_KEY_RELEASE` for a
/// release, then the key's column and row from `panel_key_position`.
pub const PANEL_KEY_PRESS: u8 = 0x91;
pub const PANEL_KEY_RELEASE: u8 = 0x90;
/// Status byte of the panel's encoder report: the encoder's index and then
/// its direction follow, `PANEL_ENCODER_POSITIVE` for a positive host step
/// and `PANEL_ENCODER_NEGATIVE` for a negative one. One report per detent.
/// Observed in QEMU.
pub const PANEL_ENCODER_REPORT: u8 = 0xa1;
pub const PANEL_ENCODER_POSITIVE: u8 = 0x00;
pub const PANEL_ENCODER_NEGATIVE: u8 = 0x01;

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

// Startup, as QEMU runs the stock firmware and panel.

/// When startup asks the panel for the time, and when the answer starts:
/// QEMU logs the request at 386 ms and the response 8 ms later.
pub const STARTUP_RTC_REQUEST_MS: u64 = 386;
pub const STARTUP_RTC_RESPONSE_MS: u64 = 394;

/// A start that programs the panel asks for the time later, and the panel
/// answers only once it has written its flash: QEMU logs the request at
/// 496 ms on a first boot and 287 ms on an installed update's, and the
/// response 1,783 ms after the request on both. The panel's startup
/// sequence (chaser, every ring lit, dark, the mixer) runs late by as much
/// as the response.
pub const PANEL_PROGRAMMING_RTC_REQUEST_MS: u64 = 496;
pub const INSTALLED_PROGRAMMING_RTC_REQUEST_MS: u64 = 287;
pub const PANEL_PROGRAMMING_RTC_DELAY_MS: u64 = 1_783;

/// Once started, MAIN asks the panel for the time every 512 ms, and the
/// panel answers 2 ms later: QEMU logs the first of these requests 3,086 to
/// 3,124 ms after the startup response, on a first boot and a restart alike.
/// An installed update's start asks only once; factory mode polls too.
pub const RTC_POLL_START_MS: u64 = 3_105;
pub const RTC_POLL_MS: u64 = 512;
pub const RTC_POLL_RESPONSE_MS: u64 = 2;

/// An installed update's start shows the busy overlay from 86 ms, with no
/// startup screen before it.
pub const INSTALLED_BUSY_MS: u64 = 86;

/// The startup sequence: a chaser from 400 ms, every ring lit at 2.75 s,
/// dark at 3.4 s, the mixer back at 3.9 s and the mode lamp at 4.5 s.
pub const STARTUP_CHASE_START_MS: u64 = 400;
pub const STARTUP_CHASE_STEP_MS: u64 = 100;
pub const STARTUP_CHASE_SEGMENTS_PER_STEP: usize = 3;
pub const STARTUP_ALL_LIT_MS: u64 = 2_750;
pub const STARTUP_DARK_MS: u64 = 3_400;
pub const STARTUP_READY_MS: u64 = 3_875;
pub const STARTUP_MODE_LAMP_MS: u64 = 4_475;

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
