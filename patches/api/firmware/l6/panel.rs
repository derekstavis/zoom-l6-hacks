// L6 MAIN 1.20 panel bindings.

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
    /// Threshold masks and codes, 0x32 bytes.
    pub level_meter_thresholds: u8, at 0x800e_5e88;
    pub level_meter_converted_accumulators: u32, at 0x800e_60c8;
    /// Twelve bytes of meter group A records.
    pub level_meter_group_a_records: u8, at 0x8051_63dc;
    /// Twelve bytes of meter group B records.
    pub level_meter_group_b_records: u8, at 0x8051_63e8;
    /// The three-byte panel report being dispatched.
    pub panel_report: u8, at 0x807b_89ad;
    /// One byte per sound pad.
    /// Per-pad assignment pending flags, one byte per pad; the worker clears
    /// each when it finishes.
    pub sound_pad_assignments: u8, at 0x8033_037f;
}

/// Panel event map: 0xa0 bytes per column, 0x14 per row; the mapped event is at +8.
pub const PANEL_EVENT_TABLE: u32 = 0x800a_2c74;
/// Panel event map for column 0, laid out like `PANEL_EVENT_TABLE` rows.
pub const PANEL_COLUMN0_EVENT_TABLE: u32 = 0x800a_2ef4;

/// The panel MCU reports a key to MAIN on its UART as three bytes: this
/// status for a press (a switch turned on), `PANEL_KEY_RELEASE` for a
/// release, then the key's column and row from `panel_key_position`.
pub const PANEL_KEY_PRESS: u8 = 0x91;
pub const PANEL_KEY_RELEASE: u8 = 0x90;

/// The (row, column) the panel reports for control `target`, the host
/// control id. Other controls have no recovered panel report.
pub const fn panel_key_position(target: u32) -> Option<(u8, u8)> {
    Some(match target {
        7..=26 => (((target - 7) / 3) as u8, ((target - 7) % 3 + 1) as u8),
        28 => (7, 1),
        29 => (7, 2),
        2 => (1, 0),
        3 => (2, 0),
        6 => (3, 0),
        47 => (4, 0),
        _ => return None,
    })
}
