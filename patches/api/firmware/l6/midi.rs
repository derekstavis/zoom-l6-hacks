// L6 MAIN 1.20 midi bindings.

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
    pub unsafe fn midi_in(message: *const u8) at 0x8002_f869;
    pub unsafe fn midi_channel() -> u32, at 0x8000_5f68;
    pub unsafe fn midi_send_mapped_cc(channel: u32, group: u32, value: u32) at 0x8000_83c0;
    /// Stock MIDI output sender: queues bytes for the host on USB MIDI cable
    /// `cable`, 0 the MIDI IN/OUT port and 1 Mixer Control. The mixer's own
    /// announcements arrive here with cable 1.
    pub unsafe fn midi_send(data: *const u8, length: u32, cable: UsbMidiCable) at 0x8003_1b71;
    /// Queues bytes for the MIDI OUT jack. The USB receive task passes route 0
    /// for host data; the mixer's announcements pass route 1.
    pub unsafe fn din_midi_queue_send(data: *const u8, length: u32, route: DinMidiRoute) at 0x8003_15b9;
    /// Sends one message's bytes to the host on USB MIDI cable `cable`.
    /// `UsbMidiSendMsg` calls it for everything it drains from the cable
    /// queues, whether or not a host is connected; cable 0 then carries the
    /// MIDI IN jack's stream.
    pub unsafe fn usb_midi_endpoint_send(cable: UsbMidiCable, data: *const u8, length: u32) at 0x8003_cb09;
}

firmware_symbols! {
    /// USB MIDI receive task: reads each cable and queues cable 0's host
    /// bytes for the MIDI OUT jack through `din_midi_queue_send` at
    /// `usb_cable0_to_din_call`, unless the MIDI OUT setting byte at
    /// 0x8032e0e7 is set.
    pub usb_midi_receive_task at 0x8004_20d0;
    pub usb_cable0_to_din_call at 0x8004_2132;
}

firmware_variables! {
    /// Configured MIDI channel, 0-15.
    pub midi_configured_channel: u8, at 0x8032_e0f0;
    /// User CC map, the `midi_cc_number` setting: 66 entries, indexed as
    /// the `MIDI_CC_*` constants say; 0xff is unmapped.
    pub midi_cc_map: [u8; MIDI_CC_ENTRIES], at 0x8032_e0f5;
    /// CC dispatch map, by controller; 0xff is unmapped.
    pub midi_cc_dispatch_map: [u8; 128], at 0x8051_6bb8;
    /// DIN MIDI receive ring, up to `midi_din_ring_state`.
    /// `l6_clear_runtime_buffers` sets its capacity to 0x800.
    pub midi_din_ring: [u8; 0x800], at 0x8051_b5a8;
    pub midi_din_ring_state: MidiRingState, at 0x8051_bda8;
}

/// The indices and capacities of two 0x800-byte rings, interleaved: the
/// DIN receive ring's are named; the `reserved_*` words serve the ring at
/// 0x8051ada8, which `midi_din_ring` follows.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiRingState {
    pub reserved_0: u32,
    pub write: u32,
    pub reserved_8: u32,
    pub read: u32,
    pub reserved_10: u32,
    /// The DIN ring's capacity; reads wrap there.
    pub capacity: u32,
}

/// USB MIDI cables: the MIDI IN/OUT port and Mixer Control.
pub const MIDI_CABLE_IO: u32 = 0;
pub const MIDI_CABLE_MIXER: u32 = 1;
/// `din_midi_queue_send` routes: host data from USB cable 0, and the
/// mixer's announcements.
pub const MIDI_ROUTE_HOST: u32 = 0;
pub const MIDI_ROUTE_MIXER: u32 = 1;
