// L6 MAIN 1.10 fs bindings.

// Both MAIN 1.10 versions pass the access/create flags before the permission
// mode to the filesystem driver. Preserve stock writer permissions and the
// loader's existing read-open arguments.
pub const FS_OPEN_READ: u32 = 0;
pub const FS_OPEN_CREATE_READ_WRITE: u32 = 0x102;
pub const FS_MODE_READ: u32 = 0x100;
pub const FS_MODE_READ_WRITE: u32 = 0x180;
// Firmware's start origin, as used by the stock WAV header writer.
pub const FS_SEEK_SET: u32 = 2;

firmware_functions! {
    pub unsafe fn fs_mount(drive: u32) -> i32, at 0x8005_fc99;
    pub unsafe fn fs_ready() -> u32, at 0x8000_ac81;
    pub unsafe fn fs_open(handle: *mut u32, path: *const u16, flags: u32, mode: u32) -> i32, at 0x8005_ffe9;
    pub unsafe fn fs_read(handle: u32, data: *mut u8, length: u32, actual: *mut u32) -> i32, at 0x8006_0621;
    /// Writes `length` bytes at the file position. `actual` receives the count
    /// written. Returns 0 on success.
    pub unsafe fn fs_write(handle: u32, data: *const u8, length: u32, actual: *mut u32) -> i32, at 0x8006_22b1;
    pub unsafe fn fs_close(handle: u32) -> i32, at 0x8005_c1f9;
    pub unsafe fn fs_seek(handle: u32, offset: i32, whence: u32) -> i32, at 0x8005_f169;
    pub unsafe fn fs_find_first(pattern: *const u16, flags: u32, info: *mut u8) -> i32, at 0x8005_d8e9;
    pub unsafe fn fs_find_next(info: *mut u8) -> i32, at 0x8005_de41;
    pub unsafe fn fs_find_close(info: *mut u8) -> i32, at 0x8005_d729;
}

firmware_variables! {
    /// L6 1.10 SD volume A status flags; bit 0 marks unavailable, bit 1 marks a mounted volume.
    pub sd_mount_status: u8, at 0x801f_8f5a;
}
