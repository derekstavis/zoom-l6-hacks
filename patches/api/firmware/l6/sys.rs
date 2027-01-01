// L6 MAIN 1.20 startup bindings.

#[allow(unused_imports)]
use super::*;

firmware_symbols! {
    /// End of the stock MAIN image (exclusive): the update package's MAIN
    /// length, 0xb_72ec bytes from 0x8000_1000. Firmware patch payloads go after it.
    pub main_image_end at 0x800b_82ec;
}

firmware_variables! {
    /// The startup scatter-load table.
    pub startup_region_table: [StartupRegion; STARTUP_REGIONS], at 0x800a_7fc0;
}

pub const STARTUP_REGIONS: usize = 8;

// The ARM compiler's scatter-load row handlers. Each takes its row's load
// address, execution address and length.
firmware_functions! {
    /// Copies the region word by word.
    pub unsafe fn startup_region_copy(load: *const u8, execution: *mut u8, length: usize) at 0x8007_ab58;
    /// Zeroes the region.
    pub unsafe fn startup_region_zero(load: *const u8, execution: *mut u8, length: usize) at 0x8007_ab68;
    /// Expands the ARM compiler's compressed RW data.
    pub unsafe fn startup_region_decompress(load: *const u8, execution: *mut u8, length: usize) at 0x8000_1994;
}

firmware_functions! {
    pub unsafe fn sys_l6_initialize_and_start_scheduler() at 0x8006_9120;
}

firmware_symbols! {
    /// Submits an event to the MAIN task's queue.
    pub main_event_submit at 0x8002_1050;
    /// Reads the MAIN task's event queue.
    pub main_event_queue_reader at 0x8002_0a40;
    /// Entry of the MAIN task.
    pub main_task at 0x8006_f430;
    /// The MAIN task's call that waits for an event.
    pub main_wait_call at 0x8002_c5c6;
    /// Return address of `main_wait_call`.
    pub main_wait_return at 0x8002_c5ca;
    /// Where the MAIN task resumes with its event state.
    pub main_state_return at 0x8002_c5ce;
    /// Gives the semaphore the MAIN task waits on.
    pub main_wait_give at 0x8007_7a98;
    /// MAIN handler for class-2 (DIN control) events.
    pub main_class2_event_handler at 0x8002_c8c0;
    /// Dispatches system events, including Play.
    pub system_event_dispatcher at 0x8002_cdb0;
    /// The Idle task's loop.
    pub idle_loop at 0x8004_8258;
}

firmware_variables! {
    /// Events waiting in the MAIN task's queue.
    pub main_event_queue_pending: u32, at 0x8059_ff20;
    /// The pads' WAV paths (UTF-16), which open the 0xc34-byte active
    /// assignment record.
    pub sound_pad_paths: [SoundPadPath; 4], at 0x8033_2524;
    /// Sound Pad 1's path in `sound_pad_paths`, named for scenarios.
    pub sound_pad1_path: SoundPadPath, at 0x8033_2524;
    /// Sound Pad 1's play mode from its SD assignment; 0 is one-shot.
    pub sound_pad1_play_mode: u8, at 0x8032_ed8c;
}

/// The bytes each pad's path takes in `sound_pad_paths`: the assignment
/// reset writes the four paths this far apart.
pub const SOUND_PAD_PATH_BYTES: u32 = 0x20a;
/// A pad's UTF-16 path.
pub type SoundPadPath = [u16; SOUND_PAD_PATH_BYTES as usize / 2];

firmware_symbols! {
    /// Main's startup calls, in order. Main calls the first four and then
    /// `main_task_loop`, which calls the rest before looping.
    pub main_init_word_set at 0x8001_b6a8;
    pub gpt1_microsecond_timer_start at 0x8003_2e20;
    pub main_device_initializer at 0x8001_b498;
    pub main_runtime_buffers_clear at 0x8002_fc78;
    pub main_task_loop at 0x8002_c598;
    pub sampler_file_assign_priority_raise at 0x8000_8cf0;
    pub recorder_media_refresh at 0x8000_9b70;
    pub recplayctl_state_reset at 0x8003_6378;
    pub sound_pad_sampler_init at 0x8000_9978;
    pub uicycle_init at 0x8003_d168;
    pub timer_11_init at 0x8004_1810;
    /// Drains `main_event_queue` into the Main task's event buffer. The two
    /// variants share its queue, mutex and buffer.
    pub main_event_queue_drain at 0x8002_0710;
    pub main_event_queue_drain_variant at 0x8002_07e8;
    pub main_event_queue_drain_with_args at 0x8002_08f8;
    /// Restart software timers 22 and 4.
    pub timer_22_restart at 0x8003_5a40;
    pub timer_4_restart at 0x8003_5a90;
}

firmware_variables! {
    /// The Main task's event queue: 4096 items of 20 bytes.
    pub main_event_queue: *mut u8, at 0x800e_5f34;
}

// Stock memory helpers, rebound by the patch linker for guarded MAIN 1.20 images.
firmware_functions! {
    pub unsafe fn firmware_memcpy(destination: *mut u8, source: *const u8, length: usize) -> *mut u8, at 0x8000_1754;
    pub unsafe fn firmware_aeabi_memset(destination: *mut u8, length: usize, byte: i32) at 0x8000_177c;
    pub unsafe fn firmware_aeabi_memclr(destination: *mut u8, length: usize) at 0x8000_178a;
    pub unsafe fn firmware_memset(destination: *mut u8, byte: i32, length: usize) -> *mut u8, at 0x8000_178e;
    pub unsafe fn firmware_memcmp(left: *const u8, right: *const u8, length: usize) -> i32, at 0x8000_17e2;
}

firmware_variables! {
    /// The RAM below `.data` (0x800e2400), from the start of the writable
    /// region the scatter table maps, that the firmware never references.
    /// Reset leaves it as it was. Patches claim words in it.
    pub mut main_unreferenced_ram: [u32; 0x900], at 0x800e_0000;
}

firmware_symbols! {
    // Hook sites: call instructions and points inside functions.
    /// The `sys_l6_initialize_and_start_scheduler` call that starts the
    /// scheduler.
    pub sys_l6_start_scheduler_call at 0x8006_9144;
}
