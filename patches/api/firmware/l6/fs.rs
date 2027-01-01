// L6 MAIN 1.20 fs bindings.

#[allow(unused_imports)]
use super::*;

/// `fs_open`'s access and create flags. The models pass them before the
/// permission mode to the filesystem driver.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FsOpenFlags(pub u32);

impl FsOpenFlags {
    pub const READ: Self = Self(0);
    pub const CREATE_READ_WRITE: Self = Self(0x102);
}

/// `fs_open`'s permission mode; the stock writer's permissions.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FsMode(pub u32);

impl FsMode {
    pub const READ: Self = Self(0x100);
    pub const READ_WRITE: Self = Self(0x180);
}

/// `fs_seek`'s origin.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FsWhence(pub u32);

impl FsWhence {
    /// The start, as the stock WAV header writer uses it.
    pub const SET: Self = Self(2);
}

/// FAT attributes `fs_find_first` matches.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FsAttributes(pub u32);

impl FsAttributes {
    pub const NONE: Self = Self(0);
    /// As the stock project directory search passes it.
    pub const DIRECTORY: Self = Self(0x10);
}

firmware_functions! {
    pub unsafe fn fs_mount(drive: u32) -> i32, at 0x8006_1359;
    pub unsafe fn fs_ready() -> u32, at 0x8000_afc1;
    pub unsafe fn fs_open(handle: *mut u32, path: *const u16, flags: FsOpenFlags, mode: FsMode) -> i32, at 0x8006_16a9;
    pub unsafe fn fs_read(handle: u32, data: *mut u8, length: u32, actual: *mut u32) -> i32, at 0x8006_1ce1;
    /// Writes `length` bytes at the file position. `actual` receives the count
    /// written. Returns 0 on success.
    pub unsafe fn fs_write(handle: u32, data: *const u8, length: u32, actual: *mut u32) -> i32, at 0x8006_3971;
    pub unsafe fn fs_close(handle: u32) -> i32, at 0x8005_d8b9;
    pub unsafe fn fs_seek(handle: u32, offset: i32, whence: FsWhence) -> i32, at 0x8006_0829;
    pub unsafe fn fs_find_first(pattern: *const u16, attributes: FsAttributes, info: *mut u8) -> i32, at 0x8005_efa9;
    pub unsafe fn fs_find_next(info: *mut u8) -> i32, at 0x8005_f501;
    pub unsafe fn fs_find_close(info: *mut u8) -> i32, at 0x8005_ede9;
}

firmware_variables! {
    /// SD volume A's status.
    pub sd_mount_status: SdStatus, at 0x800e_5f6a;
}

/// SD volume status flags.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SdStatus(pub u8);

impl SdStatus {
    /// No card.
    pub const UNAVAILABLE: Self = Self(1);
    /// The volume is mounted.
    pub const MOUNTED: Self = Self(2);
}
