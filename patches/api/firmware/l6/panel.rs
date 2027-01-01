// L6 MAIN 1.20 panel bindings.

#[allow(unused_imports)]
use super::*;

firmware_symbols! {
    /// Entry of the level-meter task.
    pub level_meter_task at 0x8002_b4f0;
    /// Call in the level-meter task that runs its long boot-time output sequence.
    pub level_meter_task_startup_call at 0x8002_b500;
    /// Builds the level-meter threshold stages.
    pub level_meter_threshold_builder at 0x8002_7338;
    /// MAIN dispatcher for panel reports.
    pub panel_event_dispatcher at 0x8003_a8f0;
    /// Handles a sound-pad GPIO event.
    pub sound_pad_event_handler at 0x8004_1e00;
}

firmware_variables! {
    pub level_meter_active_gates: u16, at 0x800e_5e74;
    pub level_meter_task_phase: u32, at 0x800e_5e84;
    /// Threshold masks and codes.
    pub level_meter_thresholds: [u8; 0x32], at 0x800e_5e88;
    pub level_meter_converted_accumulators: u32, at 0x800e_60c8;
    /// Meter group A records.
    pub level_meter_group_a_records: [u8; 12], at 0x8051_63dc;
    /// Meter group B records.
    pub level_meter_group_b_records: [u8; 12], at 0x8051_63e8;
    /// The panel report being dispatched: status, then two bytes.
    pub panel_report: [u8; 3], at 0x807b_89ad;
    /// Per-pad assignment pending flags; the worker clears each when it
    /// finishes.
    pub sound_pad_assignments: [u8; 4], at 0x8033_037f;
    /// The panel event map, by column then row.
    pub panel_event_table: [[PanelEventEntry; PANEL_EVENT_ROWS]; 4], at 0x800a_2c74;
    /// Column 0's panel event map.
    pub panel_column0_event_table: [PanelEventEntry; PANEL_EVENT_ROWS], at 0x800a_2ef4;
}

pub const PANEL_EVENT_ROWS: usize = 8;

/// A panel event map entry; only the mapped event is named.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelEventEntry {
    pub reserved_0: [u32; 2],
    pub event: u32,
    pub reserved_c: [u32; 2],
}

const _: () = {
    assert!(core::mem::size_of::<PanelEventEntry>() == 0x14);
    assert!(core::mem::offset_of!(PanelEventEntry, event) == 8);
    assert!(0x800a_2c74_u32 + 4 * 0xa0 == 0x800a_2ef4);
};

/// The status byte of a report the panel MCU sends MAIN on its UART.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelStatus {
    /// A key released, then its column and row from `panel_key_position`.
    KeyRelease = 0x90,
    /// A key pressed (a switch turned on), then its column and row.
    KeyPress = 0x91,
    /// An encoder's detent, then its index, its `EncoderDirection` and
    /// `PANEL_ENCODER_DETENTS`. One report per detent. Observed in QEMU.
    Encoder = 0xa1,
}

/// The (row, column) the panel reports for control `target`, the host
/// control id: every valid panel input, as QEMU's input sweep reports them.
pub const fn panel_key_position(target: u32) -> Option<(u8, u8)> {
    Some(match target {
        7..=30 => (((target - 7) / 3) as u8, ((target - 7) % 3 + 1) as u8),
        1 => (0, 0),
        2 => (1, 0),
        3 => (2, 0),
        6 => (3, 0),
        47 => (4, 0),
        _ => return None,
    })
}

/// An encoder report's direction. A positive step on the input protocol
/// turns toward lower values.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncoderDirection {
    /// Toward higher values.
    Up = 0x00,
    /// Toward lower values.
    Down = 0x01,
}
pub const PANEL_ENCODER_DETENTS: u8 = 0x01;

// Startup and lamps, as QEMU runs the stock firmware and panel with the
// setup-complete state.

/// The startup sequence: one ring segment at a time from 560 ms through the
/// six channels, every ring lit at 2.26 s and fading over the next 600 ms,
/// dark at 2.885 s, the mixer back at 3.185 s and the mode lamp at 3.335 s.
pub const STARTUP_CHASE_START_MS: u64 = 560;
pub const STARTUP_CHASE_STEP_MS: u64 = 100;
pub const STARTUP_ALL_LIT_MS: u64 = 2_260;
/// The fade: when each step begins and the rings' PWM level from then.
pub const STARTUP_FADE: [(u64, u8); 3] = [(2_435, 48), (2_610, 16), (2_735, 8)];
pub const STARTUP_DARK_MS: u64 = 2_885;
pub const STARTUP_READY_MS: u64 = 3_185;
pub const STARTUP_MODE_LAMP_MS: u64 = 3_335;

/// A blinking lamp's half period: the USB 1-2 and 3-4 lamps while selected,
/// and the current scene's lamp once the mixer differs from it. QEMU shows
/// a period of 650 to 720 ms.
pub const LAMP_BLINK_HALF_MS: u64 = 350;

/// Holding a scene key this long saves the mixer to the scene. QEMU lights
/// the scene lamp 800 to 850 ms after the key goes down.
pub const SCENE_SAVE_HOLD_MS: u64 = 800;

/// Holding the power switch this long powers the L6 off: QEMU's machine
/// shuts down 500 ms into the hold.
pub const POWER_OFF_HOLD_MS: u64 = 500;
