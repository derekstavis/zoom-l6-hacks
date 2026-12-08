//! Bind compiler-generated memory calls to verified stock Thumb routines.
//! Local veneers work in both firmware patches and modules linked at zero.
use firmware_api::{l6, l6max};
use l6fw::Model;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

#[derive(Default)]
pub(crate) struct Bindings {
    pub(crate) symbols: Vec<&'static str>,
    pub(crate) rust_source: String,
}

const COPY: &[&str] = &[
    "memcpy",
    "__aeabi_memcpy",
    "__aeabi_memcpy4",
    "__aeabi_memcpy8",
];
const FILL: &[&str] = &["memset"];
const AEABI_FILL: &[&str] = &["__aeabi_memset", "__aeabi_memset4", "__aeabi_memset8"];
const AEABI_CLEAR: &[&str] = &["__aeabi_memclr", "__aeabi_memclr4", "__aeabi_memclr8"];
const COMPARE: &[&str] = &["memcmp"];

impl Bindings {
    pub(crate) fn for_firmware(model: Option<Model>, firmware: &[u8]) -> Self {
        let Some(model) = model else {
            return Self::default();
        };
        let [copy, aeabi_fill, aeabi_clear, fill, compare] = match model {
            Model::L6 => [
                l6::firmware_memcpy,
                l6::firmware_aeabi_memset,
                l6::firmware_aeabi_memclr,
                l6::firmware_memset,
                l6::firmware_memcmp,
            ],
            Model::L6max => [
                l6max::firmware_memcpy,
                l6max::firmware_aeabi_memset,
                l6max::firmware_aeabi_memclr,
                l6max::firmware_memset,
                l6max::firmware_memcmp,
            ],
        };
        let mut asm = String::new();
        let mut symbols = Vec::new();
        let mut add = |names: &[&'static str], address| {
            emit_veneer(&mut asm, names, address);
            symbols.extend_from_slice(names);
        };
        // The supported bodies are identical across L6/L6max MAIN 1.10.
        // Guard the fill family together because its entry points share code.
        let matches = |address, len, expected| {
            routine_matches(firmware, model.main_base(), address, len, expected)
        };
        if matches(
            copy,
            0x28,
            "e032a35fe19d480ff2cca675435fb3112c77e2a51722183df673e4d95cf8c2ba",
        ) {
            add(COPY, copy);
        }
        if matches(
            aeabi_fill,
            0x24,
            "d1d7fb5ac19877c0c7d6fdcc26ed5e0b6ee69af1024774b5056b244af7d81123",
        ) {
            add(FILL, fill);
            add(AEABI_FILL, aeabi_fill);
            add(AEABI_CLEAR, aeabi_clear);
        }
        if matches(
            compare,
            0x1a,
            "7a72630ce44efe5345af5e3c72666f895667494a31382b70cca1327fb7e04370",
        ) {
            add(COMPARE, compare);
        }
        let rust_source = if asm.is_empty() {
            String::new()
        } else {
            format!("\ncore::arch::global_asm!(r#\"{asm}\"#, options(raw));\n")
        };
        Self {
            symbols,
            rust_source,
        }
    }
}

fn routine_matches(firmware: &[u8], base: u32, address: u32, len: usize, expected: &str) -> bool {
    address
        .checked_sub(base)
        .and_then(|offset| firmware.get(offset as usize..)?.get(..len))
        .is_some_and(|bytes| format!("{:x}", Sha256::digest(bytes)) == expected)
}

fn emit_veneer(asm: &mut String, names: &[&str], address: u32) {
    let primary = names[0];
    // Encode a fixed Thumb target in instructions rather than relocatable
    // absolute data. Only the local call to the veneer moves with an SD module.
    writeln!(asm, ".syntax unified\n.thumb\n.section .text.__wrap_{primary},\"ax\",%progbits\n.p2align 1\n.global __wrap_{primary}\n.thumb_func\n__wrap_{primary}:\nmovw r12, #{:#x}\nmovt r12, #{:#x}\nbx r12\n.size __wrap_{primary}, .-__wrap_{primary}", (address | 1) & 0xffff, address >> 16).unwrap();
    for alias in &names[1..] {
        writeln!(
            asm,
            ".global __wrap_{alias}\n.thumb_set __wrap_{alias}, __wrap_{primary}"
        )
        .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_requires_every_byte_and_an_in_range_address() {
        let bytes = [0u8, 1, 2, 3, 4];
        let expected = format!("{:x}", Sha256::digest([1, 2, 3]));
        assert!(routine_matches(&bytes, 0x1000, 0x1001, 3, &expected));
        assert!(!routine_matches(&bytes, 0x1000, 0x0fff, 3, &expected));
        assert!(!routine_matches(&bytes, 0x1000, 0x1001, 4, &expected));
        assert!(!routine_matches(&bytes, 0x1000, 0x1004, 3, &expected));
    }

    #[test]
    fn unknown_or_unmatched_main_retains_the_rust_fallback() {
        assert!(Bindings::for_firmware(None, &[]).symbols.is_empty());
        assert!(
            Bindings::for_firmware(Some(Model::L6max), &[])
                .symbols
                .is_empty()
        );
    }
}
