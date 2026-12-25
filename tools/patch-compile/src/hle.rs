//! `wasm32` builds of payload units for the host emulator (`l6-host-hle`).
//!
//! A unit's HLE build compiles the same crate root, feature cfgs and identity
//! record as its device build, with `--cfg l6_hle`: firmware functions become
//! imports, and the shared API swaps its ARM-only pieces for portable ones.
//! Every module imports the emulator's memory and links its data and stack in
//! its own slot, so units share one guest address space without overlapping.

use super::{
    HOMEBREW_NM, STATIC_COMPOSED_CFG, composed_crate_source, identity_source, llvm_tool,
    package_name_for_root, patch_hook_macro_library, patch_identity, payload_crate_source, run,
    rustc_executable,
};
use std::{fs, path::Path, process::Command};

/// The first module slot's address. On the device a unit's data is in the
/// image or the card module's memory, both in SDRAM, where host tools expect
/// its pointers, so every twin's slot is there too: past the firmware's own
/// use of SDRAM, which ends below `0x8384_0000`. In QEMU the rest stays zero
/// through boot, recording and playback.
pub const MODULE_BASE: u32 = 0x8384_0000;
/// Bytes each firmware unit's data and stack may use.
pub const MODULE_SLOT: u32 = 0x0002_0000;
/// Card module twins link from here, after the firmware units'.
pub const CARD_MODULE_BASE: u32 = 0x83c0_0000;
/// The first slot of a card module's twin.
pub const CARD_SLOT: u32 = (CARD_MODULE_BASE - MODULE_BASE) / MODULE_SLOT;
/// Bytes each card module twin's data and stack may use.
pub const CARD_MODULE_SLOT: u32 = 0x0010_0000;
/// The number of slots: the firmware units', then the card modules' to the
/// end of SDRAM.
pub const MODULE_SLOTS: u32 = CARD_SLOT + (0x8400_0000 - CARD_MODULE_BASE) / CARD_MODULE_SLOT;
const _: () = assert!(MODULE_BASE + CARD_SLOT * MODULE_SLOT == CARD_MODULE_BASE);

/// The address module slot `slot` links its data and stack at.
pub fn slot_base(slot: u32) -> u32 {
    if slot < CARD_SLOT {
        MODULE_BASE + slot * MODULE_SLOT
    } else {
        CARD_MODULE_BASE + (slot - CARD_SLOT) * CARD_MODULE_SLOT
    }
}

/// One past the last byte module slot `slot` may use.
fn slot_end(slot: u32) -> u32 {
    slot_base(slot)
        + if slot < CARD_SLOT {
            MODULE_SLOT
        } else {
            CARD_MODULE_SLOT
        }
}

/// The initial value of the module's exported `__stack_pointer`: with the
/// stack after the data, one past the last byte the module uses.
fn stack_top(wasm: &[u8]) -> Option<u32> {
    fn leb(bytes: &[u8], at: &mut usize) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *bytes.get(*at)?;
            *at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                // Sign-extend a negative signed value; addresses read as u32.
                if shift < 57 && byte & 0x40 != 0 {
                    value |= !0u64 << (shift + 7);
                }
                return Some(value);
            }
        }
        None
    }
    fn uleb(bytes: &[u8], at: &mut usize) -> Option<u32> {
        let mut value = 0u32;
        for shift in (0..35).step_by(7) {
            let byte = *bytes.get(*at)?;
            *at += 1;
            value |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    let (mut globals, mut exported) = (Vec::new(), None);
    let mut at = 8;
    while at < wasm.len() {
        let id = wasm[at];
        at += 1;
        let len = uleb(wasm, &mut at)? as usize;
        let end = at.checked_add(len)?;
        let mut cursor = at;
        match id {
            // Globals: type, mutability, then a constant initializer and
            // its `end`.
            6 => {
                for _ in 0..uleb(wasm, &mut cursor)? {
                    cursor += 2;
                    let opcode = *wasm.get(cursor)?;
                    cursor += 1;
                    let value = match opcode {
                        // i32.const, i64.const
                        0x41 | 0x42 => leb(wasm, &mut cursor)? as u32,
                        // global.get
                        0x23 => {
                            uleb(wasm, &mut cursor)?;
                            0
                        }
                        _ => return None,
                    };
                    (*wasm.get(cursor)? == 0x0b).then_some(())?;
                    cursor += 1;
                    globals.push(value);
                }
            }
            7 => {
                for _ in 0..uleb(wasm, &mut cursor)? {
                    let name_len = uleb(wasm, &mut cursor)? as usize;
                    let name = wasm.get(cursor..cursor + name_len)?;
                    cursor += name_len;
                    let kind = *wasm.get(cursor)?;
                    cursor += 1;
                    let index = uleb(wasm, &mut cursor)?;
                    if kind == 3 && name == b"__stack_pointer" {
                        exported = Some(index as usize);
                    }
                }
            }
            _ => {}
        }
        at = end;
    }
    globals.get(exported?).copied()
}
/// Each module's wasm stack.
const STACK_BYTES: u32 = 0x1_0000;
/// The first module's slot in the shared function table. A payload's code
/// address is its function's index in that table; starting above ITCM's
/// 0x5b4c bytes keeps every index distinct from a stock code address.
pub const TABLE_BASE: u32 = 0x6000;
/// Function-table entries each module may use.
pub const TABLE_SLOT: u32 = 0x2000;
/// The shared table's size.
pub const TABLE_SIZE: u32 = TABLE_BASE + MODULE_SLOTS * TABLE_SLOT;

/// `__continuations` for the host emulator: it answers each address, and
/// runs the next call of a stock function past its entry hooks, as a
/// continuation does on the device.
const HLE_CONTINUATIONS: &str = r#"#[link(wasm_import_module = "l6")]
unsafe extern "C" {
    fn __l6_continuation_address(name: *const u8, len: usize) -> usize;
    fn __l6_original_next(name: *const u8, len: usize);
}

pub fn address(name: &str) -> usize {
    unsafe { __l6_continuation_address(name.as_ptr(), name.len()) }
}

pub fn original_next(name: &str) {
    unsafe { __l6_original_next(name.as_ptr(), name.len()) }
}
"#;

/// What a unit contains: one patch, or the composed effect unit.
pub enum Unit<'a> {
    Single {
        root: &'a Path,
    },
    Composed {
        roots: &'a [(&'a str, &'a Path)],
        effect_replacements: &'a [(String, String)],
    },
    /// An SD module, built with the same cfgs as its relocatable ARM build.
    Module {
        roots: &'a [(&'a str, &'a Path)],
        effect_replacements: &'a [(String, String)],
    },
}

/// Compile `unit` for the host emulator in module slot `slot`. Writes
/// `<output>/hle/<name>.wasm` and returns its bytes. Needs no firmware: a
/// first pass finds the unit's `menu_items!` arrays for its identity record,
/// as the device build finds them in its ELF.
pub fn compile_unit(
    model: l6fw::Model,
    unit: Unit,
    output: &Path,
    name: &str,
    slot: u32,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    if slot >= MODULE_SLOTS {
        return Err(format!("HLE module slot {slot} is past the last slot").into());
    }
    if model != l6fw::Model::L6max {
        return Err(format!("the host emulator does not model {}", model.label()).into());
    }
    let generated = output.join("hle").join(format!("{name}.generated"));
    fs::create_dir_all(&generated)?;
    let generated = generated.canonicalize()?;
    let (crate_source, cfgs, identity) = match unit {
        Unit::Single { root } => {
            let package = package_name_for_root(root).unwrap_or_else(|| name.to_owned());
            let features = match patch_core::patch_package(&package) {
                Some(found) => patch_core::catalog::selection_features(found, name)?
                    .iter()
                    .map(|feature| format!("patch_feature={:?}", feature.id))
                    .collect(),
                None => Vec::new(),
            };
            (
                payload_crate_source(model, &[(&package, root)])?,
                features,
                vec![patch_identity(&package)],
            )
        }
        Unit::Composed {
            roots,
            effect_replacements,
        } => composed(model, roots, effect_replacements, &[STATIC_COMPOSED_CFG])?,
        Unit::Module {
            roots,
            effect_replacements,
        } => composed(
            model,
            roots,
            effect_replacements,
            &["sd_dynamic", "sd_dynamic_module"],
        )?,
    };
    let crate_root = generated.join("payload.rs");
    fs::write(&crate_root, crate_source)?;
    // A stock function's continuation lies in the patched image, which the
    // emulator knows from the firmware build's report.
    fs::write(generated.join("continuations.rs"), HLE_CONTINUATIONS)?;
    fs::write(
        generated.join("patch_identity.rs"),
        identity_source(&identity, "")?,
    )?;
    let wasm = output.join("hle").join(format!("{name}.wasm"));
    let rustc = rustc_executable().ok_or("could not locate the active rustc executable")?;
    let command = || -> Result<Command, Box<dyn std::error::Error>> {
        let mut command = Command::new(&rustc);
        command
            .current_dir(&generated)
            .env("OUT_DIR", &generated)
            .arg(&crate_root)
            .arg("--extern")
            .arg(format!(
                "patch_hook_macros={}",
                patch_hook_macro_library()?.display()
            ))
            .args([
                "--edition=2024",
                "--target=wasm32-unknown-unknown",
                "--crate-type=cdylib",
                "-Copt-level=s",
                "-Cpanic=abort",
                "-Awarnings",
                "--cfg",
                "l6_hle",
            ]);
        for cfg in &cfgs {
            command.args(["--cfg", cfg]);
        }
        for link_arg in [
            // Firmware functions and stock continuations become imports.
            "--allow-undefined".to_owned(),
            "--import-memory".to_owned(),
            // One function table for every module, so code addresses are global.
            "--import-table".to_owned(),
            format!("--table-base={}", TABLE_BASE + slot * TABLE_SLOT),
            // Data, then the stack, inside this module's slot.
            "--no-stack-first".to_owned(),
            format!("--global-base={}", slot_base(slot)),
            format!("-zstack-size={STACK_BYTES}"),
            // The HLE gives each payload task its own shadow stack.
            "--export=__stack_pointer".to_owned(),
        ] {
            command.arg(format!("-Clink-arg={link_arg}"));
        }
        Ok(command)
    };
    // The first pass stops at the object, whose symbol table lists each
    // `menu_items!` array and its size.
    let object = generated.join("menu-groups.o");
    run(command()?.arg("--emit=obj").arg("-o").arg(&object))?;
    let symbols = run(
        Command::new(llvm_tool("L6_LLVM_NM", HOMEBREW_NM, "llvm-nm")?)
            .arg("-S")
            .arg(&object),
    )?;
    fs::write(
        generated.join("patch_identity.rs"),
        identity_source(&identity, &symbols)?,
    )?;
    run(command()?.arg("-o").arg(&wasm))?;
    let bytes = fs::read(&wasm)?;
    let top = stack_top(&bytes).ok_or_else(|| format!("{name}: no initial stack pointer"))?;
    if top > slot_end(slot) {
        return Err(format!(
            "{name}: its data and stack end at {top:#010x}, past its slot's end at {:#010x}",
            slot_end(slot)
        )
        .into());
    }
    Ok(bytes)
}

type Source = (String, Vec<String>, Vec<(String, String)>);

fn composed(
    model: l6fw::Model,
    roots: &[(&str, &Path)],
    effect_replacements: &[(String, String)],
    cfgs: &[&str],
) -> Result<Source, Box<dyn std::error::Error>> {
    let identity = roots
        .iter()
        .map(|(patch, _)| patch_identity(patch_core::catalog::package_name(patch)))
        .collect();
    Ok((
        composed_crate_source(model, roots, effect_replacements)?,
        cfgs.iter().map(|cfg| (*cfg).to_owned()).collect(),
        identity,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_initial_stack_pointer() {
        let mut wasm = b"\0asm\x01\0\0\0".to_vec();
        // Two globals: an i64 constant, then a mutable i32 stack pointer
        // initialized past 2^31, which the signed encoding makes negative.
        let mut globals = vec![2, 0x7e, 0, 0x42, 5, 0x0b, 0x7f, 1, 0x41];
        globals.extend([0x80, 0x80, 0x90, 0x9c, 0x78, 0x0b]);
        wasm.push(6);
        wasm.push(globals.len() as u8);
        wasm.extend(&globals);
        let mut exports = vec![1, 15];
        exports.extend(b"__stack_pointer");
        exports.extend([3, 1]);
        wasm.push(7);
        wasm.push(exports.len() as u8);
        wasm.extend(&exports);
        assert_eq!(stack_top(&wasm), Some(0x8384_0000));
        assert_eq!(slot_end(0), MODULE_BASE + MODULE_SLOT);
        assert_eq!(slot_base(CARD_SLOT), CARD_MODULE_BASE);
    }
}
