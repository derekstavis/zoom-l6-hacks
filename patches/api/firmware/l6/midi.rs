// L6 MAIN 1.10 midi bindings.

firmware_functions! {
    pub unsafe fn midi_in(message: *const u8) at 0x8002_f491;
    pub unsafe fn midi_channel() -> u32, at 0x8000_5ed8;
    pub unsafe fn midi_send_mapped_cc(channel: u32, group: u32, value: u32) at 0x8000_8330;
    /// Stock MIDI output sender: queues bytes for the host on USB MIDI cable
    /// `cable`, 0 the MIDI IN/OUT port and 1 Mixer Control. The mixer's own
    /// announcements arrive here with cable 1.
    pub unsafe fn midi_send(data: *const u8, length: u32, cable: u32) at 0x8003_1649;
    /// Queues bytes for the MIDI OUT jack. The USB receive task passes route 0
    /// for host data; the mixer's announcements pass route 1.
    pub unsafe fn din_midi_queue_send(data: *const u8, length: u32, route: u32) at 0x8003_1091;
    /// Sends one message's bytes to the host on USB MIDI cable `cable`.
    /// `UsbMidiSendMsg` calls it for everything it drains from the cable
    /// queues, whether or not a host is connected; cable 0 then carries the
    /// MIDI IN jack's stream.
    pub unsafe fn usb_midi_endpoint_send(cable: u32, data: *const u8, length: u32) at 0x8003_b5e9;
}

firmware_symbols! {
    /// USB MIDI receive task: reads each cable and queues cable 0's host
    /// bytes for the MIDI OUT jack through `din_midi_queue_send` at
    /// `usb_cable0_to_din_call`, unless the MIDI OUT setting byte at
    /// 0x804410e7 is set.
    pub usb_midi_receive_task at 0x8004_0bc8;
    pub usb_cable0_to_din_call at 0x8004_0c2a;
}

firmware_variables! {
    /// Configured MIDI channel, 0-15.
    pub midi_configured_channel: u8, at 0x8044_10f0;
    /// User CC map, 54 entries; 0xff is unmapped.
    pub midi_cc_map: u8, at 0x8044_10f5;
    /// CC dispatch map, 128 entries; 0xff is unmapped.
    pub midi_cc_dispatch_map: u8, at 0x8062_9bb8;
    /// DIN MIDI receive ring.
    pub midi_din_ring: u8, at 0x8062_e5a8;
    /// DIN ring state: write index at +4, read index at +12.
    pub midi_din_ring_state: u32, at 0x8062_eda8;
}
