// L6MAX MAIN 1.10 fs bindings.

// Both MAIN 1.10 versions pass the access/create flags before the permission
// mode to the filesystem driver. Preserve stock writer permissions and the
// loader's existing read-open arguments.
pub const FS_OPEN_READ: u32 = 0;
pub const FS_OPEN_CREATE_READ_WRITE: u32 = 0x102;
pub const FS_MODE_READ: u32 = 0x100;
pub const FS_MODE_READ_WRITE: u32 = 0x180;
// Firmware's start origin, as used by the stock WAV header writer.
pub const FS_SEEK_SET: u32 = 2;
/// FAT directory attribute passed to the stock project directory search.
pub const FS_ATTR_DIRECTORY: u32 = 0x10;
/// A search found nothing more, or `fs_open` found no such file.
pub const FS_FIND_NOT_FOUND: i32 = -0x28a6;

firmware_functions! {
    pub unsafe fn fs_mount(drive: u32) -> i32, at 0x8007_6e31;
    pub unsafe fn fs_ready() -> u32, at 0x8000_ebc9;
    pub unsafe fn fs_open(handle: *mut u32, path: *const u16, flags: u32, mode: u32) -> i32, at 0x8007_71a1;
    pub unsafe fn fs_read(handle: u32, data: *mut u8, length: u32, actual: *mut u32) -> i32, at 0x8007_77c9;
    /// Writes `length` bytes at the file position. `actual` receives the count
    /// written. Returns 0 on success.
    pub unsafe fn fs_write(handle: u32, data: *const u8, length: u32, actual: *mut u32) -> i32, at 0x8007_95c9;
    pub unsafe fn fs_close(handle: u32) -> i32, at 0x8007_33e1;
    pub unsafe fn fs_seek(handle: u32, offset: i32, whence: u32) -> i32, at 0x8007_62b1;
    /// Options used by the stock recorder when it creates its root folder.
    pub unsafe fn fs_directory_defaults() -> *const u8, at 0x8007_5889;
    pub unsafe fn fs_create_directory(path: *const u16, options: *const u8, flags: u32) -> i32, at 0x8007_6511;
    pub unsafe fn fs_find_first(pattern: *const u16, flags: u32, info: *mut u8) -> i32, at 0x8007_4a79;
    pub unsafe fn fs_find_next(info: *mut u8) -> i32, at 0x8007_4fd1;
    pub unsafe fn fs_find_close(info: *mut u8) -> i32, at 0x8007_48c1;
}
