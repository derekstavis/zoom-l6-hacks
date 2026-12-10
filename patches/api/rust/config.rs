//! Firmware patch configuration service ABI. These declarations do not
//! reserve RAM or require config-loader unless a client uses the service.
use super::{PATCH_INFO_LAYOUT, PATCH_INFO_MAGIC, PatchInfo, fixed_text};
use core::{
    marker::PhantomData,
    ptr::{addr_of, read_volatile},
};

#[cfg(all(sd_dynamic_module, not(sd_l6)))]
#[allow(dead_code, unused_attributes)]
#[path = "../../../tools/patch-abi/src/lib.rs"]
mod patch_abi;

pub const SERVICE_ABI: u32 = 2;
pub const PROVIDER_NAME: [u8; 32] = fixed_text("config-loader");

#[path = "config/key.rs"]
mod key;
pub use key::ConfigKey;
pub use patch_hook_macros::ConfigValue;

/// Convert a typed preference to and from its stable on-flash scalar.
/// Enum implementations must reject unknown encodings in `decode`.
pub trait ConfigValue: Copy {
    fn encode(self) -> u32;
    fn decode(raw: u32) -> Option<Self>;
}

impl ConfigValue for u32 {
    fn encode(self) -> u32 {
        self
    }

    fn decode(raw: u32) -> Option<Self> {
        Some(raw)
    }
}

impl ConfigValue for bool {
    fn encode(self) -> u32 {
        self as u32
    }

    fn decode(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigError {
    Unavailable,
    InvalidValue,
    Rejected,
}

/// Task-local handle to the built-in provider. Do not pass it to another
/// task or an interrupt handler.
pub struct Config {
    service: &'static ConfigService,
    task_local: PhantomData<*mut ()>,
}

impl Config {
    /// Connect from a firmware patch or an already loaded L6max SD module.
    ///
    /// # Safety
    /// Call from a firmware task after stock settings initialization, not
    /// from an interrupt or real-time audio callback.
    pub unsafe fn connect() -> Result<Self, ConfigError> {
        #[cfg(not(all(sd_dynamic_module, not(sd_l6))))]
        let record = (&raw const super::__identity::__l6_patch_info).cast::<PatchInfo>();
        #[cfg(all(sd_dynamic_module, not(sd_l6)))]
        let record = {
            use patch_abi::registry;
            let root = unsafe { read_volatile(registry::L6MAX_POINTER as *const u32) };
            if root == 0
                || root == registry::L6MAX_POINTER_STOCK
                || unsafe { read_volatile(root as *const u32) } != registry::MAGIC
            {
                return Err(ConfigError::Unavailable);
            }
            (unsafe { read_volatile((root + registry::FIRMWARE_IDENTITY_OFFSET) as *const u32) })
                as *const PatchInfo
        };
        let service = unsafe { find(record) }.ok_or(ConfigError::Unavailable)?;
        let config = Self {
            service,
            task_local: PhantomData,
        };
        config.available()?;
        Ok(config)
    }

    pub fn status(&self) -> Status {
        unsafe { (self.service.status)() }
    }

    /// Request an asynchronous save, not confirmation of a flash commit.
    pub fn request_save(&self) -> Result<(), ConfigError> {
        if unsafe { (self.service.request_save)() } {
            Ok(())
        } else {
            Err(ConfigError::Unavailable)
        }
    }

    fn available(&self) -> Result<(), ConfigError> {
        if self.status() == Status::Unavailable {
            Err(ConfigError::Unavailable)
        } else {
            Ok(())
        }
    }
}

/// A typed key plus its default. Declaring or reading a default does not
/// allocate a slot. Staging a value uses the provider's shared table.
pub struct Preference<T> {
    key: ConfigKey,
    default: T,
}

impl<T: ConfigValue> Preference<T> {
    pub const fn new(key: ConfigKey, default: T) -> Self {
        Self { key, default }
    }

    pub fn read(&self, config: &Config) -> Result<T, ConfigError> {
        config.available()?;
        let mut value = 0;
        if unsafe { (config.service.get)(&self.key, &mut value) } {
            T::decode(value).ok_or(ConfigError::InvalidValue)
        } else {
            Ok(self.default)
        }
    }

    /// Stage without touching NOR. A new key can be rejected at capacity.
    pub fn stage(&self, config: &Config, value: T) -> Result<(), ConfigError> {
        config.available()?;
        let raw = value.encode();
        T::decode(raw).ok_or(ConfigError::InvalidValue)?;
        if unsafe { (config.service.set)(&self.key, raw) } {
            Ok(())
        } else {
            Err(ConfigError::Rejected)
        }
    }

    /// Stage removal of this exact key version.
    pub fn reset(&self, config: &Config) -> Result<(), ConfigError> {
        config.available()?;
        if unsafe { (config.service.remove)(&self.key) } {
            Ok(())
        } else {
            Err(ConfigError::Rejected)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Status {
    Ready = 0,
    Dirty = 1,
    Queued = 2,
    Failed = 3,
    Unavailable = 4,
}

#[repr(C)]
pub struct ConfigService {
    pub abi: u32,
    /// Returns false for absent keys. This reads the staged table.
    pub get: unsafe extern "C" fn(&ConfigKey, &mut u32) -> bool,
    /// Stages a value without touching flash. Returns false at capacity.
    pub set: unsafe extern "C" fn(&ConfigKey, u32) -> bool,
    /// Stages removal of a value, so the client can use its default again.
    pub remove: unsafe extern "C" fn(&ConfigKey) -> bool,
    /// Queues the firmware's settings worker. Does not wait for NOR.
    pub request_save: unsafe extern "C" fn() -> bool,
    pub status: unsafe extern "C" fn() -> Status,
}

/// Only the config-loader payload has this identity trailer. Keep the
/// layout-1 prefix unchanged so the menu loader still sees an ordinary record.
#[repr(C)]
pub struct ConfigProvider {
    pub identity: PatchInfo,
    pub service: *const ConfigService,
}

unsafe impl Sync for ConfigProvider {}

const _: () = assert!(core::mem::offset_of!(ConfigProvider, service) == 24);

/// Discover the service by walking a built-in firmware patch's identity ring.
/// Only call this with a builder-linked firmware record.
pub unsafe fn find(mut record: *const PatchInfo) -> Option<&'static ConfigService> {
    let first = record;
    for _ in 0..64 {
        if record.is_null() {
            return None;
        }
        unsafe {
            if read_volatile(addr_of!((*record).magic)) != PATCH_INFO_MAGIC
                || read_volatile(addr_of!((*record).layout)) != PATCH_INFO_LAYOUT
            {
                return None;
            }
            if read_volatile(addr_of!((*record).patch_count)) == 1 {
                let patch = read_volatile(addr_of!((*record).patches));
                if !patch.is_null() && read_volatile(addr_of!((*patch).name)) == PROVIDER_NAME {
                    let provider = record.cast::<ConfigProvider>();
                    let service = read_volatile(addr_of!((*provider).service)).as_ref()?;
                    return (service.abi == SERVICE_ABI).then_some(service);
                }
            }
            // The firmware builder patches this word after rustc emits the payload.
            record = read_volatile(addr_of!((*record).next)) as *const PatchInfo;
        }
        if record == first {
            break;
        }
    }
    None
}
