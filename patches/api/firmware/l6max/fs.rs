// L6MAX MAIN 1.10 fs bindings.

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
/// A search found nothing more, or `fs_open` found no such file.
pub const FS_FIND_NOT_FOUND: i32 = -0x28a6;

firmware_functions! {
    pub unsafe fn fs_mount(drive: u32) -> i32, at 0x8007_6e31;
    pub unsafe fn fs_ready() -> u32, at 0x8000_ebc9;
    pub unsafe fn fs_open(handle: *mut u32, path: *const u16, flags: FsOpenFlags, mode: FsMode) -> i32, at 0x8007_71a1;
    pub unsafe fn fs_read(handle: u32, data: *mut u8, length: u32, actual: *mut u32) -> i32, at 0x8007_77c9;
    /// Writes `length` bytes at the file position. `actual` receives the count
    /// written. Returns 0 on success.
    pub unsafe fn fs_write(handle: u32, data: *const u8, length: u32, actual: *mut u32) -> i32, at 0x8007_95c9;
    pub unsafe fn fs_close(handle: u32) -> i32, at 0x8007_33e1;
    pub unsafe fn fs_seek(handle: u32, offset: i32, whence: FsWhence) -> i32, at 0x8007_62b1;
    /// Options used by the stock recorder when it creates its root folder.
    pub unsafe fn fs_directory_defaults() -> *const u8, at 0x8007_5889;
    pub unsafe fn fs_create_directory(path: *const u16, options: *const u8, flags: u32) -> i32, at 0x8007_6511;
    pub unsafe fn fs_find_first(pattern: *const u16, attributes: FsAttributes, info: *mut u8) -> i32, at 0x8007_4a79;
    pub unsafe fn fs_find_next(info: *mut u8) -> i32, at 0x8007_4fd1;
    pub unsafe fn fs_find_close(info: *mut u8) -> i32, at 0x8007_48c1;
}
