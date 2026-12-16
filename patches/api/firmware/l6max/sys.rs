// L6max MAIN 1.10 startup bindings.

pub const LOOPER_WORKSPACE_BYTES: usize = 128 * 1024;

firmware_symbols! {
    /// Scatter-load descriptor that zeroes the stock high SDRAM workspaces.
    pub startup_high_zi_row at 0x800e_8c68;
    /// First byte after the stock high ZI region. Reserved by looper+sd-playback.
    pub looper_workspace at 0x83be_4000;
}

firmware_functions! {
    pub unsafe fn sys_main_startup_initialize() at 0x8000_fe08;
    /// Takes the stock clock semaphore and copies year, month, day, hour,
    /// minute and second as six u16 values. Used by shutdown settings save.
    pub unsafe fn sys_read_clock(fields: *mut u16) at 0x8004_c9f8;
}

firmware_variables! {
    /// 0 is the recorder, 1 a rejected update package, 4 after an update installs, 6 a valid update package.
    pub system_mode: u32, at 0x8046_2d9c;
    /// Bits 0 and 3 mark a rejected update package.
    pub update_package_flags: u8, at 0x8020_a5ca;
    /// Start of the live global settings; while nonzero, startup opens the
    /// Date/Time setup window.
    pub setup_required: u8, at 0x8046_01e0;
    /// Set while a factory session is connected.
    pub factory_connected: u32, at 0x8046_2da8;
    /// Sound Pad 4's WAV path (UTF-16) in the active settings table.
    pub sound_pad4_path: u16, at 0x8046_1872;
}

// Stock memory helpers, rebound by the patch linker for guarded MAIN 1.10 images.
firmware_functions! {
    pub unsafe fn firmware_memcpy(destination: *mut u8, source: *const u8, length: usize) -> *mut u8, at 0x8000_06e8;
    pub unsafe fn firmware_aeabi_memset(destination: *mut u8, length: usize, byte: i32) at 0x8000_0710;
    pub unsafe fn firmware_aeabi_memclr(destination: *mut u8, length: usize) at 0x8000_071e;
    pub unsafe fn firmware_memset(destination: *mut u8, byte: i32, length: usize) -> *mut u8, at 0x8000_0722;
    pub unsafe fn firmware_memcmp(left: *const u8, right: *const u8, length: usize) -> i32, at 0x8000_0776;
}
