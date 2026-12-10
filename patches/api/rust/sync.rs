//! Task-context synchronization against the stock FreeRTOS kernel.

use core::{
    ffi::CStr,
    ptr::{self, NonNull},
};

use crate::firmware::{
    vPortEnterCritical, vPortExitCritical, vQueueDelete, xQueueCreateCountingSemaphore,
    xQueueGenericSend, xQueueSemaphoreTake, xTaskCreate,
};

/// An owned single-slot semaphore. An already pending wake coalesces with a
/// subsequent give. This handle never deletes itself on drop.
#[must_use = "an owned semaphore must be deleted explicitly when no task can use it"]
#[repr(transparent)]
pub struct Semaphore(NonNull<u8>);

impl Semaphore {
    /// Allocate a semaphore initially empty. An allocation failure returns
    /// `None` without creating a handle.
    ///
    /// # Safety
    /// Call from task context when the firmware heap is available.
    #[inline(always)]
    pub unsafe fn new_empty() -> Option<Self> {
        NonNull::new(unsafe { xQueueCreateCountingSemaphore(1, 0) }).map(Self)
    }

    /// Give without blocking. Returns false if a wake is already pending.
    ///
    /// # Safety
    /// Call from task context with a live semaphore. This is not an ISR API.
    #[inline(always)]
    pub unsafe fn give(&self) -> bool {
        unsafe { xQueueGenericSend(self.0.as_ptr(), ptr::null(), 0, 0) == 1 }
    }

    /// Take a pending wake, waiting at most `timeout_ticks` ticks.
    ///
    /// # Safety
    /// Call from task context. The current task must be allowed to block if
    /// the timeout is nonzero.
    #[inline(always)]
    pub unsafe fn take(&self, timeout_ticks: u32) -> bool {
        unsafe { xQueueSemaphoreTake(self.0.as_ptr(), timeout_ticks) == 1 }
    }

    /// Delete the semaphore using the firmware's queue teardown.
    ///
    /// # Safety
    /// Call from task context. No other task or ISR may use or wait on this
    /// handle now or in the future.
    #[inline(always)]
    pub unsafe fn delete(self) {
        unsafe { vQueueDelete(self.0.as_ptr()) };
    }
}

/// Run a short operation between the stock critical-section calls.
///
/// # Safety
/// Call from task context. The operation must not block or suspend and must
/// return normally, so the firmware's nesting count is balanced.
#[inline(always)]
pub unsafe fn critical_section<T>(operation: impl FnOnce() -> T) -> T {
    unsafe { vPortEnterCritical() };
    let value = operation();
    unsafe { vPortExitCritical() };
    value
}

/// Spawn a stock FreeRTOS task. On success returns the new task handle;
/// on failure returns the original firmware status. The stack size is in
/// 32-bit words. A failed spawn does not take ownership of `parameter`.
///
/// # Safety
/// Call from task context when task creation is allowed. Supply a valid
/// priority, an adequate stack, and a parameter that stays valid while the
/// task can access it. The new task can run before this call returns and its
/// entry point must not return.
#[inline(always)]
pub unsafe fn spawn_task(
    entry: unsafe extern "C" fn(*mut u8),
    name: &CStr,
    stack_words: u16,
    parameter: *mut u8,
    priority: u32,
) -> Result<*mut u8, i32> {
    let mut handle = ptr::null_mut();
    let status = unsafe {
        xTaskCreate(
            entry,
            name.as_ptr().cast(),
            stack_words,
            parameter,
            priority,
            &mut handle,
        )
    };
    if status == 1 { Ok(handle) } else { Err(status) }
}
