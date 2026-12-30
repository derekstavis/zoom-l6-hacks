// Field types for pointers the firmware stores in its records. On the device
// they are pointers; host tools compile the same records with 4-byte values,
// so `size_of` and `offset_of!` give the device layout on both.

#[cfg(not(target_pointer_width = "32"))]
use core::marker::PhantomData;

/// A pointer the firmware stores, 4 bytes on the device and in host tools.
#[repr(transparent)]
pub struct Ptr<T> {
    #[cfg(target_pointer_width = "32")]
    pointer: *const T,
    #[cfg(not(target_pointer_width = "32"))]
    address: u32,
    #[cfg(not(target_pointer_width = "32"))]
    _target: PhantomData<*const T>,
}

impl<T> Clone for Ptr<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Ptr<T> {}

impl<T> core::fmt::Debug for Ptr<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        #[cfg(target_pointer_width = "32")]
        let address = self.pointer as usize as u32;
        #[cfg(not(target_pointer_width = "32"))]
        let address = self.address;
        write!(f, "Ptr({address:#010x})")
    }
}

#[cfg(target_pointer_width = "32")]
impl<T> Ptr<T> {
    pub const NULL: Self = Self::new(core::ptr::null());

    pub const fn new(pointer: *const T) -> Self {
        Self { pointer }
    }

    pub const fn get(self) -> *const T {
        self.pointer
    }

    pub const fn get_mut(self) -> *mut T {
        self.pointer.cast_mut()
    }

    pub fn is_null(self) -> bool {
        self.pointer.is_null()
    }
}

#[cfg(not(target_pointer_width = "32"))]
impl<T> Ptr<T> {
    pub const NULL: Self = Self::from_address(0);

    pub const fn from_address(address: u32) -> Self {
        Self {
            address,
            _target: PhantomData,
        }
    }

    pub const fn address(self) -> u32 {
        self.address
    }
}

/// A callback the firmware stores, 4 bytes on the device and in host tools.
/// `F` is the callback's function pointer type.
#[repr(transparent)]
pub struct Callback<F: Copy> {
    #[cfg(target_pointer_width = "32")]
    function: Option<F>,
    #[cfg(not(target_pointer_width = "32"))]
    address: u32,
    #[cfg(not(target_pointer_width = "32"))]
    _function: PhantomData<F>,
}

impl<F: Copy> Clone for Callback<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: Copy> Copy for Callback<F> {}

#[cfg(target_pointer_width = "32")]
impl<F: Copy> Callback<F> {
    pub const NONE: Self = Self { function: None };

    pub const fn new(function: F) -> Self {
        Self {
            function: Some(function),
        }
    }

    pub const fn from_option(function: Option<F>) -> Self {
        Self { function }
    }

    pub const fn get(self) -> Option<F> {
        self.function
    }

    /// The stored word: the function's address with the Thumb bit, or 0.
    pub fn address(self) -> u32 {
        const { assert!(core::mem::size_of::<Self>() == 4) };
        unsafe { core::mem::transmute_copy(&self) }
    }
}

#[cfg(not(target_pointer_width = "32"))]
impl<F: Copy> Callback<F> {
    pub const NONE: Self = Self::from_address(0);

    pub const fn from_address(address: u32) -> Self {
        Self {
            address,
            _function: PhantomData,
        }
    }

    pub const fn address(self) -> u32 {
        self.address
    }
}

/// A row of the startup scatter-load table.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupRegion {
    pub load: u32,
    pub execution: u32,
    pub length: u32,
    /// The row handler's address, `startup_region_copy`, `_zero` or
    /// `_decompress`, with the Thumb bit clear.
    pub handler: u32,
}

/// A clock source's allowed frequencies, in Hz.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct UsbClockRates {
    pub count: u32,
    pub rates: Ptr<u32>,
}
