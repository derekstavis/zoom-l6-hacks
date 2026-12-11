// L6 MAIN 1.20 fs bindings.

// L6 and L6max MAIN pass the access/create flags before the permission
// mode to the filesystem driver. Preserve stock writer permissions and the
// loader's existing read-open arguments.
pub const FS_OPEN_READ: u32 = 0;
pub const FS_OPEN_CREATE_READ_WRITE: u32 = 0x102;
pub const FS_MODE_READ: u32 = 0x100;
pub const FS_MODE_READ_WRITE: u32 = 0x180;
// Firmware's start origin, as used by the stock WAV header writer.
pub const FS_SEEK_SET: u32 = 2;

firmware_functions! {
    pub unsafe fn fs_mount(drive: u32) -> i32, at 0x8006_1359;
    pub unsafe fn fs_ready() -> u32, at 0x8000_afc1;
    pub unsafe fn fs_open(handle: *mut u32, path: *const u16, flags: u32, mode: u32) -> i32, at 0x8006_16a9;
    pub unsafe fn fs_read(handle: u32, data: *mut u8, length: u32, actual: *mut u32) -> i32, at 0x8006_1ce1;
    /// Writes `length` bytes at the file position. `actual` receives the count
    /// written. Returns 0 on success.
    pub unsafe fn fs_write(handle: u32, data: *const u8, length: u32, actual: *mut u32) -> i32, at 0x8006_3971;
    pub unsafe fn fs_close(handle: u32) -> i32, at 0x8005_d8b9;
    pub unsafe fn fs_seek(handle: u32, offset: i32, whence: u32) -> i32, at 0x8006_0829;
    pub unsafe fn fs_find_first(pattern: *const u16, flags: u32, info: *mut u8) -> i32, at 0x8005_efa9;
    pub unsafe fn fs_find_next(info: *mut u8) -> i32, at 0x8005_f501;
    pub unsafe fn fs_find_close(info: *mut u8) -> i32, at 0x8005_ede9;
}

firmware_variables! {
    /// L6 1.20 SD volume A status flags; bit 0 marks unavailable, bit 1 marks a mounted volume.
    pub sd_mount_status: u8, at 0x800e_5f6a;
}
