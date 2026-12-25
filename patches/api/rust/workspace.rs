//! Boot-reserved buffers for firmware-installed patches.

use core::cell::UnsafeCell;

/// A buffer whose address is assigned by the firmware composer.
#[repr(transparent)]
pub struct StaticBuffer<const BYTES: usize>(UnsafeCell<u32>);

// The composer fills the address word before boot. The payload only reads it.
unsafe impl<const BYTES: usize> Sync for StaticBuffer<BYTES> {}

impl<const BYTES: usize> StaticBuffer<BYTES> {
    #[doc(hidden)]
    pub const fn unassigned() -> Self {
        Self(UnsafeCell::new(0))
    }

    pub const fn len(&self) -> usize {
        BYTES
    }

    pub const fn is_empty(&self) -> bool {
        BYTES == 0
    }

    /// Returns the assigned address. The caller manages access to the buffer.
    pub fn as_mut_ptr(&self) -> *mut u8 {
        unsafe { core::ptr::read_volatile(self.0.get()) as *mut u8 }
    }
}

#[doc(hidden)]
#[repr(C)]
pub struct StaticBufferRecord {
    magic: u32,
    bytes: u32,
    align: u32,
    slot: *const (),
    name: [u8; 32],
}

// The record is immutable link metadata, and its pointer is never dereferenced.
unsafe impl Sync for StaticBufferRecord {}

impl StaticBufferRecord {
    #[doc(hidden)]
    pub const fn new<const BYTES: usize>(
        buffer: &'static StaticBuffer<BYTES>,
        align: usize,
        name: &str,
    ) -> Self {
        assert!(BYTES > 0 && BYTES <= u32::MAX as usize);
        assert!(align.is_power_of_two() && align <= u32::MAX as usize);
        let source = name.as_bytes();
        assert!(source.len() <= 32);
        let mut bytes = [0; 32];
        let mut index = 0;
        while index < source.len() {
            bytes[index] = source[index];
            index += 1;
        }
        Self {
            magic: u32::from_le_bytes(*b"L6SB"),
            bytes: BYTES as u32,
            align: align as u32,
            slot: (buffer as *const StaticBuffer<BYTES>).cast(),
            name: bytes,
        }
    }
}

/// Declare buffers for the firmware composer to assign from verified SDRAM.
#[macro_export]
macro_rules! static_buffers {
    ($($vis:vis static $name:ident { bytes: $bytes:expr, align: $align:expr $(,)? })+) => {
        $(
            #[used]
            #[cfg_attr(not(l6_hle), unsafe(link_section = ".patch_workspace_slots"))]
            $vis static $name: $crate::rust::workspace::StaticBuffer<{ $bytes }> =
                $crate::rust::workspace::StaticBuffer::unassigned();

            const _: () = {
                #[used]
                #[cfg_attr(not(l6_hle), unsafe(link_section = ".patch_workspaces"))]
                static REQUEST: $crate::rust::workspace::StaticBufferRecord =
                    $crate::rust::workspace::StaticBufferRecord::new(&$name, $align, stringify!($name));
            };
        )+
    };
}
