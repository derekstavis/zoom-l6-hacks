// L6max MAIN 1.10 startup bindings.

firmware_symbols! {
    /// First row of the startup scatter-load table. Each 16-byte row is
    /// load address, execution address, length and handler.
    pub startup_region_table at 0x800e_8be8;
    /// End of the startup scatter-load table (exclusive).
    pub startup_region_table_end at 0x800e_8c98;
    /// Scatter-load descriptor that zeroes the stock high SDRAM workspaces.
    pub startup_high_zi_row at 0x800e_8c68;
    /// Row handler: copy the region word by word.
    pub startup_region_copy at 0x8009_3e60;
    /// Row handler: zero the region.
    pub startup_region_zero at 0x8009_3e70;
    /// Row handler: expand the ARM compiler's compressed RW data.
    pub startup_region_decompress at 0x8000_0928;
}

firmware_functions! {
    pub unsafe fn sys_main_startup_initialize() at 0x8000_fe08;
    /// Takes the stock clock semaphore and copies year, month, day, hour,
    /// minute and second as six u16 values. Used by shutdown settings save.
    pub unsafe fn sys_read_clock(fields: *mut u16) at 0x8004_c9f8;
}

firmware_variables! {
    /// 0 is the recorder, 1 a rejected update package, 4 after an update
    /// installs, 6 a valid update package, 7 factory mode.
    pub system_mode: u32, at 0x8046_2d9c;
    /// Bits 0 and 3 mark a rejected update package.
    pub update_package_flags: u8, at 0x8020_a5ca;
    /// Start of the live global settings; while nonzero, startup opens the
    /// Date/Time setup window.
    pub setup_required: u8, at 0x8046_01e0;
    /// Set while a factory session is connected.
    pub factory_connected: u32, at 0x8046_2da8;
    /// The active sound pad settings, as startup loads them from
    /// `SOUND_PAD/L6MAXPADSETTING.ZST`: each pad's WAV path, UTF-16 in
    /// `SOUND_PAD_PATH_BYTES` bytes ("NO ASSIGN" when unassigned), then the
    /// pads' play modes and levels. The file holds the same fields from
    /// offset 0x60. Observed in QEMU.
    pub sound_pad_paths: u16, at 0x8046_1254;
    pub sound_pad_modes: [u8; 4], at 0x8046_1a80;
    pub sound_pad_levels: [u8; 4], at 0x8046_1a84;
    /// Sound Pad 4's WAV path (UTF-16) in the active settings table.
    pub sound_pad4_path: u16, at 0x8046_1872;
}

/// The bytes each pad's path takes in `sound_pad_paths`.
pub const SOUND_PAD_PATH_BYTES: u32 = 0x20a;

/// `system_mode` in factory mode: startup enters it while sound pads 1 to 3
/// are held, keeps its startup screen and starts USB without the recorder.
pub const SYSTEM_MODE_FACTORY: u32 = 7;
/// When startup reads the sound pads for that chord, after reset. In QEMU
/// MAIN queues the pads' edges 498 ms after reset, and factory mode is set
/// within 800 ms of a chord held from 105 ms.
pub const FACTORY_CHORD_CHECK_MS: u64 = 498;
/// When factory mode starts the USB controller, after reset. In QEMU the
/// controller runs between 3,494 and 3,768 ms, however early the chord is
/// found.
pub const FACTORY_USB_START_MS: u64 = 3_600;
/// A factory session ends when no message has arrived for this long. In
/// QEMU it ended 1.0 to 1.1 s after the last request.
pub const FACTORY_SESSION_TIMEOUT_MS: u64 = 1_000;
/// What the factory session's input query (`67 0F 00 nn`) reports for
/// inputs 0 to 14, in QEMU without a test jig; later inputs report 0x7F.
/// What each input is is not established.
pub const FACTORY_INPUTS: [u8; 15] = [6, 6, 0, 1, 1, 1, 1, 1, 1, 0, 0x3f, 0x3f, 0x3f, 0x3f, 0x3f];
/// The factory session's metadata item 0 (`10 00`), in QEMU on fresh MAIN
/// NOR. Its source is not established.
pub const FACTORY_METADATA_0: [u8; 4] = [0x7f; 4];

// Stock memory helpers, rebound by the patch linker for guarded MAIN 1.10 images.
firmware_functions! {
    pub unsafe fn firmware_memcpy(destination: *mut u8, source: *const u8, length: usize) -> *mut u8, at 0x8000_06e8;
    pub unsafe fn firmware_aeabi_memset(destination: *mut u8, length: usize, byte: i32) at 0x8000_0710;
    pub unsafe fn firmware_aeabi_memclr(destination: *mut u8, length: usize) at 0x8000_071e;
    pub unsafe fn firmware_memset(destination: *mut u8, byte: i32, length: usize) -> *mut u8, at 0x8000_0722;
    pub unsafe fn firmware_memcmp(left: *const u8, right: *const u8, length: usize) -> i32, at 0x8000_0776;
}
