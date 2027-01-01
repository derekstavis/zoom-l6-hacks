// L6MAX MAIN 1.10 midi bindings.

#[allow(unused_imports)]
use super::*;

/// A USB MIDI cable. A newtype: the firmware is handed cables this API does
/// not name.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UsbMidiCable(pub u32);

impl UsbMidiCable {
    /// The MIDI IN/OUT port; it also carries the MIDI IN jack's stream.
    pub const PORT: Self = Self(0);
    /// Mixer Control, which carries the mixer's own announcements.
    pub const MIXER_CONTROL: Self = Self(1);
    pub const EDITOR: Self = Self(2);
}

/// Who queues bytes for the MIDI OUT jack.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DinMidiRoute(pub u32);

impl DinMidiRoute {
    /// Host data from the USB receive task.
    pub const HOST: Self = Self(0);
    /// The mixer's announcements.
    pub const MIXER: Self = Self(1);
}

firmware_functions! {
    pub unsafe fn midi_in(message: *const u8) at 0x8003_f7c9;
    pub unsafe fn mixer_control_via_midi() -> u32, at 0x8003_ff10;
    pub unsafe fn apply_mixer_cc(message: *const u8) at 0x8003_f7c8;
    pub unsafe fn midi_channel() -> u32, at 0x8003_feb0;
    pub unsafe fn midi_send_cc(parameter: u32, value: u32) at 0x8003_f9b0;
    /// Queues bytes for the host on USB MIDI cable `cable`: 0 the MIDI IN/OUT
    /// port, 1 Mixer Control, 2 the Editor port. The mixer's own Control
    /// Change announcements arrive here with cable 1.
    pub unsafe fn usb_midi_queue_send(data: *const u8, length: u32, cable: UsbMidiCable) at 0x8004_1f78;
    /// Queues bytes for the MIDI OUT jack. The USB cable 0 receive task passes
    /// route 0 for host data; the mixer's announcements pass route 1.
    pub unsafe fn din_midi_queue_send(data: *const u8, length: u32, route: DinMidiRoute) at 0x8004_1a58;
    /// Sends one message's bytes to the host on USB MIDI cable `cable`.
    /// `UsbMidiSendMsg` calls it for everything it drains from the cable
    /// queues, whether or not a host is connected; cable 0 then carries the
    /// MIDI IN jack's stream in every Mixer Control via MIDI setting.
    pub unsafe fn usb_midi_endpoint_send(cable: UsbMidiCable, data: *const u8, length: u32) at 0x8005_0888;
}

// L6max MAIN 1.10 raw-CC helper. The stock MIDI sender's internal tail starts
// after its user CC-map lookup and expects the stock 16-byte saved-register
// frame plus 8-byte local area. Recreate that frame, resolve the configured
// output channel, then tail-enter the stock sender path so its routing and
// epilogue remain in use.
#[cfg(target_arch = "arm")]
core::arch::global_asm!(
    ".syntax unified\n\
     .thumb\n\
     .section .text.patchrt_midi_send_cc_raw, \"ax\"\n\
     .global __l6_patchrt_midi_send_cc_raw\n\
     .thumb_func\n\
     __l6_patchrt_midi_send_cc_raw:\n\
     push {r4, r5, r6, lr}\n\
     sub sp, #8\n\
     mov r4, r1\n\
     mov r6, r0\n\
     ldr r3, =0x8003feb1\n\
     blx r3\n\
     mov r5, r0\n\
     mov r0, r6\n\
     ldr r3, =0x8003f9c9\n\
     bx r3\n\
     .ltorg\n",
    options(raw)
);

#[cfg(target_arch = "arm")]
unsafe extern "C" {
    fn __l6_patchrt_midi_send_cc_raw(controller: u32, value: u32);
}

/// Send a raw CC number without applying the user's CC map, while retaining
/// the firmware's configured MIDI channel and output routing.
///
/// # Safety
/// Only valid on L6max MAIN 1.10 and from a task context allowed to use the
/// stock MIDI output path.
#[cfg(target_arch = "arm")]
pub unsafe fn midi_send_cc_raw(controller: u32, value: u32) {
    unsafe { __l6_patchrt_midi_send_cc_raw(controller, value) }
}

firmware_symbols! {
    /// Entry of `MidiUartRcvMsg`; static insertion hooks name offsets from it.
    pub midi_uart_rcv_msg_task at 0x8003_e6d0;
    /// In `MidiUartRcvMsg`, where a complete message from the MIDI IN jack
    /// is in `midi_message_buffer`.
    pub midi_uart_message_ready at 0x8003_e8ee;
    /// In `MidiUartRcvMsg`, after the message has passed the factory-mode
    /// check, which outside factory mode every message passes.
    pub midi_uart_message_checked at 0x8003_e90a;
    /// USB cable 0 receive task: reads host bytes and queues them for the MIDI
    /// OUT jack through `din_midi_queue_send` at `usb_cable0_to_din_call`.
    pub usb_cable0_receive_task at 0x8005_65c0;
    pub usb_cable0_to_din_call at 0x8005_6624;
}

firmware_variables! {
    pub midi_message_length: u16, at 0x805e_5d4a;
    /// A message: its length as a word, then its bytes.
    pub midi_message_buffer: u8, at 0x8089_8938;
    /// The SysEx session state, shared by the editor and factory sessions.
    pub midi_sysex_session_state: u8, at 0x805d_ca98;
}
