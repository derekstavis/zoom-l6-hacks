//! Firmware addresses for host tools, from the same declarations patches
//! compile against (`patches/api`).
//!
//! Each model module covers one firmware revision, the supported stock
//! MAIN image. Patched images our tools build keep that image's addresses, so
//! these are valid for any MAIN that `smoke_core::firmware::identify` accepts.
//!
//! Every function, variable and symbol becomes a `u32` constant of the same
//! name, and each model's `symbol` looks one up by name for scenario files. Function addresses are entry points with the Thumb bit cleared;
//! variables and symbols are as declared.
#![allow(non_upper_case_globals, dead_code)]

macro_rules! firmware_functions {
    ($( $(#[$meta:meta])* $vis:vis unsafe fn $name:ident ($($arg:ident : $arg_ty:ty),* $(,)?) $(-> $result:ty,)? at $address:expr; )+) => {
        $( $(#[$meta])* $vis const $name: u32 = ($address as u32) & !1; register!($name); )+
    };
}

macro_rules! firmware_variables {
    (@parse) => {};
    (@parse $(#[$meta:meta])* $vis:vis mut $name:ident : $ty:ty, at $address:expr; $($rest:tt)*) => {
        $(#[$meta])* $vis const $name: u32 = $address as u32;
        register!($name);
        firmware_variables!(@parse $($rest)*);
    };
    (@parse $(#[$meta:meta])* $vis:vis $name:ident : $ty:ty, at $address:expr; $($rest:tt)*) => {
        $(#[$meta])* $vis const $name: u32 = $address as u32;
        register!($name);
        firmware_variables!(@parse $($rest)*);
    };
    ($($declarations:tt)*) => {
        firmware_variables!(@parse $($declarations)*);
    };
}

macro_rules! firmware_symbols {
    ($( $(#[$meta:meta])* $vis:vis $name:ident at $address:expr; )+) => {
        $( $(#[$meta])* $vis const $name: u32 = $address as u32; register!($name); )+
    };
}

/// A declared name and its address, registered by the declaration macros.
pub struct Symbol {
    /// The declaration module, such as `firmware_api::l6max_bindings::fs`.
    module: &'static str,
    pub name: &'static str,
    pub address: u32,
}

inventory::collect!(Symbol);

macro_rules! register {
    ($name:ident) => {
        inventory::submit! {
            crate::Symbol { module: module_path!(), name: stringify!($name), address: $name }
        }
    };
}

/// The symbols `module` declares.
fn declared(module: &'static str) -> impl Iterator<Item = &'static Symbol> {
    inventory::iter::<Symbol>.into_iter().filter(move |symbol| {
        symbol
            .module
            .strip_prefix(module)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with("::"))
    })
}

#[path = "../../../patches/api/firmware/l6/mod.rs"]
mod l6_bindings;

/// L6 MAIN 1.20.
pub mod l6 {
    pub use crate::l6_bindings::*;

    const BINDINGS: &str = concat!(env!("CARGO_CRATE_NAME"), "::l6_bindings");

    /// Every symbol this model declares.
    pub fn symbols() -> impl Iterator<Item = &'static crate::Symbol> {
        crate::declared(BINDINGS)
    }

    /// The address `name` is declared at.
    pub fn symbol(name: &str) -> Option<u32> {
        symbols()
            .find(|symbol| symbol.name == name)
            .map(|symbol| symbol.address)
    }
}

#[path = "../../../patches/api/firmware/l6max/mod.rs"]
mod l6max_bindings;

/// L6max MAIN 1.10.
pub mod l6max {
    pub use crate::l6max_bindings::*;

    const BINDINGS: &str = concat!(env!("CARGO_CRATE_NAME"), "::l6max_bindings");

    /// Every symbol this model declares.
    pub fn symbols() -> impl Iterator<Item = &'static crate::Symbol> {
        crate::declared(BINDINGS)
    }

    /// The address `name` is declared at.
    pub fn symbol(name: &str) -> Option<u32> {
        symbols()
            .find(|symbol| symbol.name == name)
            .map(|symbol| symbol.address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_lose_the_thumb_bit_and_data_keeps_its_address() {
        // L6 1.20 declares the Thumb entry as 0x8002_f869.
        assert_eq!(l6::midi_in, 0x8002_f868);
        assert_eq!(l6max::current_window, 0x8020_2610);
        assert_eq!(l6max::GUI_RECORDER_WINDOW, 0x8020_0408);
    }

    #[test]
    fn native_audio_clock_fields_are_available_to_both_models() {
        for lookup in [l6::symbol, l6max::symbol] {
            assert!(lookup("usb_audio_clock_current_hz").is_some());
            assert!(lookup("usb_audio_clock_rates").is_some());
        }
    }

    #[test]
    fn every_declaration_registers_its_symbol_once() {
        for (model, symbols) in [
            ("l6", l6::symbols().collect::<Vec<_>>()),
            ("l6max", l6max::symbols().collect::<Vec<_>>()),
        ] {
            let mut names: Vec<_> = symbols.iter().map(|symbol| symbol.name).collect();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), symbols.len(), "{model} registers a name twice");
            // Each declaration ends with ` at <address>;`. A linker that
            // dropped registrations would leave fewer symbols than these.
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../patches/api/firmware")
                .join(model);
            let declarations: usize = std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
                .flat_map(|source| {
                    source
                        .lines()
                        .filter(|line| !line.trim_start().starts_with("//"))
                        .filter(|line| line.contains(" at ") && line.trim_end().ends_with(';'))
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .count();
            assert_eq!(symbols.len(), declarations, "{model}");
        }
        assert_eq!(l6max::symbol("system_mode"), Some(l6max::system_mode));
        assert_eq!(l6::symbol("midi_in"), Some(l6::midi_in));
        assert_eq!(l6::symbol("system_mode"), None);
        assert_eq!(
            l6max::symbol("dsp_effect_workspace"),
            Some(l6max::dsp_effect_workspace)
        );
    }
}
