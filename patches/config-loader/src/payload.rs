#![no_std]
#![no_main]

#[path = "../../api/rust/mod.rs"]
#[macro_use]
pub mod patch_api;
mod bank;
#[path = "../../api/firmware/l6max/mod.rs"]
mod firmware_bindings;
mod format;
#[path = "../../api/firmware/l6max/hooks.rs"]
mod hook_catalog;
mod table;

use bank::{BANK_A, BANK_B, BANK_LEN, BankIo, EXT_OFFSET, MARKER_LEN, STOCK_LEN};
use core::{
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};
use firmware_bindings::*;
use format::{PAGE_LEN, Page};
use patch_api::{
    OffsetHookFrame,
    config::{ConfigKey, ConfigService, SERVICE_ABI, Status},
    function_entry_hook, function_offset_hook,
};
use table::Entries;

#[repr(C)]
struct State {
    // Shared staged table. Only accessed under the stock scheduler critical section.
    table: Table,
    // I/O staging only: Main init owns it until boot completes; then the stock
    // settings worker owns it. APIs never touch it.
    extension: Page,
    readback: [u8; PAGE_LEN],
}

struct Table {
    entries: Entries,
    revision: u32,
    status: Status,
}

impl Table {
    fn mark_dirty(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.status = Status::Dirty;
    }
}

#[unsafe(link_section = ".data.config_root")]
static ROOT: AtomicPtr<State> = AtomicPtr::new(ptr::null_mut());

#[unsafe(no_mangle)]
pub static __l6_config_service: ConfigService = ConfigService {
    abi: SERVICE_ABI,
    get: config_get,
    set: config_set,
    remove: config_remove,
    request_save: config_save,
    status: config_status,
};

fn root() -> *mut State {
    ROOT.load(Ordering::Acquire)
}

unsafe fn with_table<T>(state: *mut State, f: impl FnOnce(&mut Table) -> T) -> T {
    unsafe {
        vPortEnterCritical();
        let value = f(&mut (*state).table);
        vPortExitCritical();
        value
    }
}

unsafe extern "C" fn config_get(key: &ConfigKey, value: &mut u32) -> bool {
    let state = root();
    if state.is_null() {
        return false;
    }
    unsafe {
        with_table(state, |table| {
            if let Some(stored) = table.entries.get(key) {
                *value = stored;
                true
            } else {
                false
            }
        })
    }
}

unsafe extern "C" fn config_set(key: &ConfigKey, value: u32) -> bool {
    let state = root();
    if state.is_null() || !key.is_valid() {
        return false;
    }
    unsafe {
        with_table(state, |table| {
            let Some(changed) = table.entries.set(key, value) else {
                return false;
            };
            if changed {
                table.mark_dirty();
            }
            true
        })
    }
}

unsafe extern "C" fn config_remove(key: &ConfigKey) -> bool {
    let state = root();
    if state.is_null() {
        return false;
    }
    unsafe {
        with_table(state, |table| {
            if table.entries.remove(key) {
                table.mark_dirty();
            }
            true
        })
    }
}

unsafe extern "C" fn config_save() -> bool {
    let state = root();
    if state.is_null() {
        return false;
    }
    unsafe {
        let should_save = with_table(state, |table| match table.status {
            Status::Dirty | Status::Failed => {
                table.status = Status::Queued;
                true
            }
            _ => false,
        });
        if should_save {
            cfg_request_save();
        }
    }
    true
}

unsafe extern "C" fn config_status() -> Status {
    let state = root();
    if state.is_null() {
        Status::Unavailable
    } else {
        unsafe { with_table(state, |table| table.status) }
    }
}

#[function_entry_hook(cfg_runtime_init)]
unsafe fn config_boot() {
    if root().is_null() {
        unsafe {
            let state = pvPortMalloc(core::mem::size_of::<State>()).cast::<State>();
            if !state.is_null() {
                // All-zero initializes Entry, the bank buffer and Status::Ready.
                ptr::write_bytes(state, 0, 1);
                ROOT.store(state, Ordering::Release);
            }
        }
    }
    hook_continue()
}

#[function_entry_hook(cfg_set_setup_required)]
unsafe fn config_factory_reset(required: u8) {
    let state = root();
    if required == 1 && !state.is_null() {
        // Both stock reset callers request the settings save immediately
        // after setting this flag. First-boot completion sets it to zero.
        unsafe {
            with_table(state, |table| {
                table.entries.clear();
                table.mark_dirty();
            });
        }
    }
    hook_continue(required)
}

#[function_offset_hook(
    cfg_bank_load,
    at = 0x104,
    displaced_len = 6,
    guard_sha256 = "4053511605a17f331aff85dd62db8b57757f48699b3173bf3ad5c6c3155c2642"
)]
unsafe fn config_read_bank(frame: &mut OffsetHookFrame) {
    unsafe {
        let offset = frame.r0;
        let result = nor_read(offset, frame.r1 as *mut u8, frame.r2);
        let state = root();
        if result == 0
            && !state.is_null()
            && frame.r2 == STOCK_LEN as u32
            && (offset == BANK_A + MARKER_LEN as u32 || offset == BANK_B + MARKER_LEN as u32)
        {
            let page = &mut (*state).extension;
            if nor_read(
                offset - MARKER_LEN as u32 + EXT_OFFSET,
                page.as_bytes_mut().as_mut_ptr(),
                PAGE_LEN as u32,
            ) == 0
            {
                if let Some(entries) = page.validated_entries() {
                    with_table(state, |table| table.entries.restore(entries));
                } else {
                    with_table(state, |table| table.entries.clear());
                }
            }
        }
        // The displaced movs r0, #0 would report success even on a partial
        // read. Keep the real result so the stock caller loads its defaults.
        frame.r0 = result as u32;
    }
    hook_done()
}

struct FirmwareBank {
    stock: *const u8,
}

impl BankIo for FirmwareBank {
    fn erase(&mut self, offset: u32) -> bool {
        unsafe { nor_erase(offset, BANK_LEN as u32) == 0 }
    }

    fn program_stock(&mut self, offset: u32) -> bool {
        // Pass the stock worker's buffer through as-is. Stock producers can
        // still update it, so do not create a shared Rust slice over it.
        unsafe { nor_program(offset, self.stock, STOCK_LEN as u32) == 0 }
    }

    fn program(&mut self, offset: u32, data: &[u8]) -> bool {
        unsafe { nor_program(offset, data.as_ptr(), data.len() as u32) == 0 }
    }

    fn read(&mut self, offset: u32, data: &mut [u8]) -> bool {
        unsafe { nor_read(offset, data.as_mut_ptr(), data.len() as u32) == 0 }
    }

    fn select(&mut self, slot: u32, marker: u32) {
        unsafe { cfg_active_bank.write([slot, marker]) }
    }
}

unsafe fn rotate(state: *mut State, stock: *const u8) {
    unsafe {
        let active = cfg_active_bank.read();
        let page = &mut (*state).extension;
        let revision = with_table(state, |table| {
            table.status = Status::Queued;
            table.entries.snapshot(page);
            table.revision
        });
        page.seal();
        let published = bank::commit(
            &mut FirmwareBank { stock },
            active,
            page.as_bytes(),
            &mut (*state).readback,
        );
        with_table(state, |table| {
            table.status = if !published {
                Status::Failed
            } else if table.revision != revision {
                Status::Dirty
            } else {
                Status::Ready
            };
        });
    }
}

#[function_entry_hook(cfg_write_bank)]
unsafe fn config_write_bank(stock: *const u8) {
    let state = root();
    if state.is_null() {
        hook_continue(stock)
    } else {
        unsafe { rotate(state, stock) };
        hook_done()
    }
}
