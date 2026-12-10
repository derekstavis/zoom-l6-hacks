//! Task-context access to the stock filesystem on either model.

use crate::firmware::{
    FS_MODE_READ, FS_MODE_READ_WRITE, FS_OPEN_CREATE_READ_WRITE, FS_OPEN_READ, FS_SEEK_SET,
    fs_close, fs_open, fs_read, fs_seek, fs_write,
};

/// The firmware reported success but wrote fewer bytes than requested.
pub const SHORT_WRITE: i32 = i32::MIN;

/// Owns a firmware file handle. Close explicitly; there is no implicit I/O
/// on drop.
#[must_use = "an opened firmware file must be closed explicitly"]
#[repr(transparent)]
pub struct File(u32);

impl File {
    /// Open an existing file for reading.
    ///
    /// # Safety
    /// Call in a task allowed to use the mounted filesystem. The path must
    /// be readable, aligned and NUL-terminated UTF-16.
    #[inline(always)]
    pub unsafe fn open_read(path: *const u16) -> Result<Self, i32> {
        unsafe { Self::open(path, FS_OPEN_READ, FS_MODE_READ) }
    }

    /// Create or replace a file with read/write permissions.
    ///
    /// # Safety
    /// Same requirements as [Self::open_read].
    #[inline(always)]
    pub unsafe fn create(path: *const u16) -> Result<Self, i32> {
        unsafe { Self::open(path, FS_OPEN_CREATE_READ_WRITE, FS_MODE_READ_WRITE) }
    }

    #[inline(always)]
    unsafe fn open(path: *const u16, flags: u32, mode: u32) -> Result<Self, i32> {
        let mut handle = 0;
        let status = unsafe { fs_open(&mut handle, path, flags, mode) };
        if status == 0 {
            Ok(Self(handle))
        } else {
            Err(status)
        }
    }

    /// Read once and return the actual byte count on success.
    ///
    /// # Safety
    /// Use a live readable handle in task context. No other caller may use
    /// the handle during this operation.
    #[inline(always)]
    pub unsafe fn read(&mut self, data: &mut [u8]) -> Result<usize, i32> {
        let (status, actual) = unsafe { self.read_status_and_count(data) };
        if status == 0 { Ok(actual) } else { Err(status) }
    }

    // The module loader's EOF probe must observe the count independently of
    // the status. Normal readers must propagate firmware errors.
    #[inline(always)]
    pub(crate) unsafe fn read_status_and_count(&mut self, data: &mut [u8]) -> (i32, usize) {
        let mut actual = 0;
        let status = unsafe { fs_read(self.0, data.as_mut_ptr(), data.len() as u32, &mut actual) };
        (status, actual as usize)
    }

    /// Write once, returning [SHORT_WRITE] if the firmware accepted only a
    /// prefix. This does not retry. A firmware error takes precedence.
    ///
    /// # Safety
    /// Use a live writable handle in task context. No other caller may use
    /// the handle during this operation.
    #[inline(always)]
    pub unsafe fn write_all(&mut self, data: &[u8]) -> Result<(), i32> {
        let mut actual = 0;
        let status = unsafe { fs_write(self.0, data.as_ptr(), data.len() as u32, &mut actual) };
        if status != 0 {
            Err(status)
        } else if actual as usize != data.len() {
            Err(SHORT_WRITE)
        } else {
            Ok(())
        }
    }

    /// Set the file position to a byte offset from its start.
    ///
    /// # Safety
    /// Use a live handle in task context. No other caller may use the handle
    /// during this operation.
    #[inline(always)]
    pub unsafe fn seek_from_start(&mut self, offset: i32) -> Result<(), i32> {
        status_result(unsafe { fs_seek(self.0, offset, FS_SEEK_SET) })
    }

    /// Close the handle and report the firmware's close status.
    ///
    /// # Safety
    /// Use a live handle in task context. No other caller may use it again.
    #[inline(always)]
    pub unsafe fn close(self) -> Result<(), i32> {
        status_result(unsafe { fs_close(self.0) })
    }
}

#[inline(always)]
fn status_result(status: i32) -> Result<(), i32> {
    if status == 0 { Ok(()) } else { Err(status) }
}
