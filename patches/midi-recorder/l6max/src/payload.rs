//! Records MIDI alongside each recorder take on L6max: the MIDI IN jack, the
//! host's MIDI on the USB MIDI IN/OUT port, and the mixer's own Control
//! Change announcements, each into its own Standard MIDI File in the take's
//! folder.
use crate::rust::prelude::*;
#[path = "../../common/recorder.rs"]
mod recorder;

use recorder::Source;


#[function_entry_hook(rec_start_callback)]
pub unsafe fn midi_recorder_start(context: *mut u32) -> u32 {
    // A negative recording pad is a recorder recording; otherwise a sound pad
    // is being sampled, which has no take folder. A bounce is a mixdown, not
    // a performance, and numbers its master past the takes once it runs, so
    // its MIDI would land in the last take's files: only a take records.
    if unsafe { recording_pad.read() } < 0 && unsafe { rec_bounce_mode.read() } == 0 {
        unsafe { recorder::record_started() };
    }
    hook_continue(context)
}

#[function_entry_hook(rec_stop_callback)]
pub unsafe fn midi_recorder_stop(context: *mut u32) -> u32 {
    unsafe { recorder::record_stopped() };
    hook_continue(context)
}

/// The mixer's announcements and other replies to the host. Only the Mixer
/// Control cable carries mixer moves.
#[function_entry_hook(usb_midi_queue_send)]
pub unsafe fn midi_recorder_mixer(data: *const u8, length: u32, cable: UsbMidiCable) {
    if cable == UsbMidiCable::MIXER_CONTROL && recorder::recording() {
        unsafe { recorder::capture(Source::Mixer, data, length as usize) };
    }
    hook_continue(data, length, cable)
}

/// Host MIDI from USB cable 0, on its way to the MIDI OUT jack.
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

mod platform {
    use super::*;
    use core::sync::atomic::AtomicPtr;

    /// The recorder's state root. `.data` is part of the MAIN image, which
    /// L6max runs from RAM, so every reset restores it to null.
    #[unsafe(link_section = ".data.midi_recorder_root")]
    static ROOT: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());

    pub fn root() -> &'static AtomicPtr<u8> {
        &ROOT
    }

    /// Files are numbered like the recorder's, as in `MIDI_IN_01.mid`.
    pub const NUMBERED_FILES: bool = true;
    pub const EXTENSION: &[u8] = b".mid";

    /// Recorder position in samples, or 0 while the stream is inactive.
    pub unsafe fn now() -> u32 {
        unsafe {
            if rec_stream_position_valid.read() != 0 {
                rec_stream_position.read()
            } else {
                0
            }
        }
    }

    pub unsafe fn project_number() -> u32 {
        unsafe { current_project.read() }
    }
}
