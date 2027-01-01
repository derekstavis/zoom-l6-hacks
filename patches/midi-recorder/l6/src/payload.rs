//! Records MIDI alongside each recorder take on L6: the MIDI IN jack, the
//! host's MIDI on the USB MIDI IN/OUT port, and the mixer's own MIDI
//! announcements, each into its own Standard MIDI File in the take's folder.
use crate::rust::prelude::*;
#[path = "../../common/recorder.rs"]
mod recorder;

use recorder::Source;


#[function_entry_hook(rec_start_callback)]
pub unsafe fn midi_recorder_start() {
    // A negative state is a recorder take; otherwise a sound pad is being
    // sampled, which has no take folder.
    if unsafe { rec_state.read() } < 0 {
        unsafe { recorder::record_started() };
    }
    hook_continue()
}

#[function_entry_hook(rec_stop_callback)]
pub unsafe fn midi_recorder_stop(context: *mut u32) {
    unsafe { recorder::record_stopped() };
    hook_continue(context)
}

/// The mixer's announcements and other replies to the host. Only the Mixer
/// Control cable carries mixer moves.
#[function_entry_hook(midi_send)]
pub unsafe fn midi_recorder_mixer(data: *const u8, length: u32, cable: UsbMidiCable) {
    if cable == UsbMidiCable::MIXER_CONTROL && recorder::recording() {
        unsafe { recorder::capture(Source::Mixer, data, length as usize) };
    }
    hook_continue(data, length, cable)
}

/// Host MIDI from USB cable 0, on its way to the MIDI OUT queue.
#[function_call_pre_hook(din_midi_queue_send, at = usb_cable0_to_din_call)]
pub unsafe fn midi_recorder_host(data: *const u8, length: u32, route: DinMidiRoute) {
    if route == DinMidiRoute::HOST && recorder::recording() {
        unsafe { recorder::capture(Source::Usb, data, length as usize) };
    }
}

/// The MIDI IN jack's stream on its way to the host. The stock firmware
/// forwards every byte it receives there to USB cable 0 and drains that queue
/// even with no host connected.
#[function_entry_hook(usb_midi_endpoint_send)]
pub unsafe fn midi_recorder_din(cable: UsbMidiCable, data: *const u8, length: u32) {
    if cable == UsbMidiCable::PORT && recorder::recording() {
        unsafe { recorder::capture(Source::Din, data, length as usize) };
    }
    hook_continue(cable, data, length)
}

/// Reset keeps RAM, so the firmware build's state root would otherwise point
/// into the previous boot's heap.
#[cfg(not(sd_dynamic_module))]
#[function_entry_hook(sys_l6_initialize_and_start_scheduler)]
pub unsafe fn midi_recorder_reset() {
    platform::root().store(core::ptr::null_mut(), core::sync::atomic::Ordering::Release);
    hook_continue()
}

mod platform {
    use super::*;
    use core::sync::atomic::AtomicPtr;

    /// The recorder's state root. The L6 runs its MAIN image from read-only
    /// memory, so the firmware build keeps the root in a reserved RAM word,
    /// which `midi_recorder_reset` clears. An SD module's `.data` is in its heap
    /// allocation, which is writable and new each boot.
    #[cfg(sd_dynamic_module)]
    #[unsafe(link_section = ".data.midi_recorder_root")]
    static ROOT: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());

    #[cfg(sd_dynamic_module)]
    pub fn root() -> &'static AtomicPtr<u8> {
        &ROOT
    }

    /// The firmware build's root word: the second of the RAM the firmware
    /// never references. The Patch loader's registry root takes the first.
    #[cfg(not(sd_dynamic_module))]
    const ROOT_WORD: crate::rust::FirmwareVariable<u32, crate::rust::ReadWrite> =
        main_unreferenced_ram.element(1);

    #[cfg(not(sd_dynamic_module))]
    pub fn root() -> &'static AtomicPtr<u8> {
        unsafe { &*(ROOT_WORD.address() as *const AtomicPtr<u8>) }
    }

    /// The L6 recorder does not number its files (`TRACK01.WAV`,
    /// `MASTER.WAV`), so neither does this patch (`MIDI_IN.MID`).
    pub const NUMBERED_FILES: bool = false;
    pub const EXTENSION: &[u8] = b".MID";

    /// Scheduler ticks per second.
    const TICK_RATE: u64 = 1000;

    /// The scheduler tick in samples at the recorder rate. The L6 recorder
    /// keeps no take position the patch can read; the tick between the start
    /// and stop callbacks matches the recorded length to within a few
    /// milliseconds.
    pub unsafe fn now() -> u32 {
        let ticks = unsafe { xTickCount.read() } as u64;
        (ticks * unsafe { rec_file_rate() } as u64 / TICK_RATE) as u32
    }

    /// The L6 recorder does not number its files.
    pub unsafe fn project_number() -> u32 {
        0
    }
}
