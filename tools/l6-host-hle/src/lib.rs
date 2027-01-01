//! High-level emulation of the L6 and L6max firmware for host tests of
//! patch code.
//!
//! Patch payloads run as the device's ARM code, in the `l6-arm-exec`
//! worker, against models of the firmware services they call. Guest memory
//! holds the MAIN image, its RAM and the payloads at their device
//! addresses, so firmware pointers keep their device values. See
//! `docs/development/tools/l6-host-hle.md`.

/// A firmware-api declaration both models make under one name, for
/// `model`: `l6::NAME` or `l6max::NAME`.
macro_rules! sym {
    ($model:expr, $name:ident) => {
        match $model {
            l6fw::Model::L6 => firmware_api::l6::$name,
            l6fw::Model::L6max => firmware_api::l6max::$name,
        }
    };
}
pub(crate) use sym;

pub mod arm;
pub mod audio_input;
mod device;
mod eq;
mod exec;
mod firmware_info;
mod gui;
pub mod hardware;
mod heap;
pub mod l6;
pub mod l6_audio;
pub mod l6_mixer;
mod machine;
pub mod memory;
mod menu;
mod meter;
mod mix;
pub mod mixer;
pub mod panel;
mod screens;
pub mod server;
mod services;
pub mod settings;
mod setup;
mod signal;
mod sound_assign;
mod sound_pad;
pub mod startup;
mod tasks;
mod update;
pub mod usb;
mod usb_audio;
mod usb_storage;

pub use device::{Carried, Device, Output};
pub use gui::{Element, Scene};
pub use hardware::Hardware;
pub use heap::{Allocation, Heap, Owner, l6max_cost};
pub use machine::{Event, Hook, HookKind, Machine, MixerLamps};
pub use memory::Guest;
pub use screens::{Recorder, Transport};
pub use services::fs::Card;

/// "L6PI": marks a payload's identity record.
pub(crate) const PATCH_INFO_MAGIC: u32 = 0x4950_364c;

/// Why a machine could not do what was asked.
#[derive(Debug)]
pub enum Error {
    /// A payload called a firmware service, or reached a stock behavior, that
    /// the HLE does not model. Never a pass.
    Unsupported {
        service: String,
        payload: String,
    },
    /// A payload trapped: a panic, an unmapped access, an unreachable.
    Trap {
        payload: String,
        reason: String,
    },
    /// Guest memory outside the mapped address space.
    Unmapped {
        address: u32,
        len: usize,
    },
    Heap(String),
    Image(String),
    Payload(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported { service, payload } => {
                write!(
                    f,
                    "{payload} called {service}, which the HLE does not model"
                )
            }
            Self::Trap { payload, reason } => write!(f, "{payload} trapped: {reason}"),
            Self::Unmapped { address, len } => {
                write!(f, "{len} bytes at {address:#010x} are outside guest memory")
            }
            Self::Heap(message) | Self::Image(message) | Self::Payload(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for Error {}
