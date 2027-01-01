// The stock L6 MAIN 1.20 USB device as a host enumerates it: the device
// descriptor and the configuration, one descriptor per entry, as an
// enumeration of the emulated device returns them. l6-host-hle answers
// enumeration with them.

/// Zoom's USB vendor ID and the L6's product ID.
pub const USB_VENDOR_ID: u16 = 0x1686;
pub const USB_PRODUCT_ID: u16 = 0x089f;

/// The device descriptor: USB 2.0, interface-association class, 64-byte
/// control endpoint, strings 1 (manufacturer) and 2 (product).
pub const USB_DEVICE_DESCRIPTOR: [u8; 18] = [
    18, 1, 0, 2, 239, 2, 1, 64, 134, 22, 159, 8, 1, 0, 1, 2, 0, 1,
];

/// The configuration: audio control (interface 0), audio streaming out and
/// in (1, 2), then MIDI control (3) and streaming (4) with three cables.
/// Each streaming interface has three alternates: 1 carries two channels
/// in 24-bit subslots, 2 the multitrack channels in 24-bit subslots and 3
/// the multitrack channels in 32-bit subslots. Playback has four channels,
/// capture twelve.
pub const USB_CONFIGURATION: &[&[u8]] = &[
    // configuration
    &[9, 2, 86, 2, 5, 1, 0, 192, 4],
    // interface association
    &[8, 11, 0, 3, 1, 0, 32, 0],
    // interface
    &[9, 4, 0, 0, 0, 1, 1, 32, 3],
    // class-specific interface
    &[9, 36, 1, 0, 2, 8, 93, 0, 0],
    // class-specific interface
    &[8, 36, 10, 40, 3, 7, 0, 6],
    // class-specific interface
    &[17, 36, 2, 2, 1, 1, 0, 40, 4, 0, 0, 0, 0, 0, 0, 0, 0],
    // class-specific interface
    &[18, 36, 6, 10, 2, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    // class-specific interface
    &[12, 36, 3, 20, 3, 6, 0, 10, 40, 0, 0, 0],
    // class-specific interface
    &[17, 36, 2, 3, 3, 6, 0, 40, 12, 0, 0, 0, 0, 0, 0, 0, 0],
    // class-specific interface
    &[12, 36, 3, 21, 1, 1, 0, 3, 40, 0, 0, 0],
    // interface
    &[9, 4, 1, 0, 0, 1, 2, 32, 4],
    // interface
    &[9, 4, 1, 1, 2, 1, 2, 32, 4],
    // class-specific interface
    &[16, 36, 1, 2, 0, 1, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 24],
    // endpoint
    &[7, 5, 2, 5, 112, 0, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // endpoint
    &[7, 5, 130, 17, 4, 0, 4],
    // interface
    &[9, 4, 1, 2, 2, 1, 2, 32, 4],
    // class-specific interface
    &[16, 36, 1, 2, 0, 1, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 24],
    // endpoint
    &[7, 5, 2, 5, 112, 0, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // endpoint
    &[7, 5, 130, 17, 4, 0, 4],
    // interface
    &[9, 4, 1, 3, 2, 1, 2, 32, 4],
    // class-specific interface
    &[16, 36, 1, 2, 0, 1, 4, 0, 0, 0, 4, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 32],
    // endpoint
    &[7, 5, 2, 5, 112, 0, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // endpoint
    &[7, 5, 130, 17, 4, 0, 4],
    // interface
    &[9, 4, 2, 0, 0, 1, 2, 32, 5],
    // interface
    &[9, 4, 2, 1, 1, 1, 2, 32, 5],
    // class-specific interface
    &[16, 36, 1, 21, 0, 1, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 24],
    // endpoint
    &[7, 5, 129, 5, 80, 1, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // interface
    &[9, 4, 2, 2, 1, 1, 2, 32, 5],
    // class-specific interface
    &[16, 36, 1, 21, 0, 1, 1, 0, 0, 0, 12, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 24],
    // endpoint
    &[7, 5, 129, 5, 80, 1, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // interface
    &[9, 4, 2, 3, 1, 1, 2, 32, 5],
    // class-specific interface
    &[16, 36, 1, 21, 0, 1, 4, 0, 0, 0, 12, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 32],
    // endpoint
    &[7, 5, 129, 5, 80, 1, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // interface association
    &[8, 11, 3, 2, 1, 0, 0, 0],
    // interface
    &[9, 4, 3, 0, 0, 1, 1, 0, 10],
    // class-specific interface
    &[9, 36, 1, 0, 1, 9, 0, 1, 4],
    // interface
    &[9, 4, 4, 0, 2, 1, 3, 0, 11],
    // class-specific interface
    &[7, 36, 1, 0, 1, 97, 0],
    // class-specific interface
    &[6, 36, 2, 1, 16, 12],
    // class-specific interface
    &[6, 36, 2, 1, 17, 13],
    // class-specific interface
    &[6, 36, 2, 1, 18, 14],
    // class-specific interface
    &[6, 36, 2, 2, 64, 15],
    // class-specific interface
    &[6, 36, 2, 2, 65, 16],
    // class-specific interface
    &[6, 36, 2, 2, 66, 17],
    // class-specific interface
    &[9, 36, 3, 1, 32, 1, 64, 1, 18],
    // class-specific interface
    &[9, 36, 3, 1, 33, 1, 65, 1, 19],
    // class-specific interface
    &[9, 36, 3, 1, 34, 1, 66, 1, 20],
    // class-specific interface
    &[9, 36, 3, 2, 48, 1, 16, 1, 21],
    // class-specific interface
    &[9, 36, 3, 2, 49, 1, 17, 1, 22],
    // class-specific interface
    &[9, 36, 3, 2, 50, 1, 18, 1, 23],
    // endpoint
    &[9, 5, 3, 2, 0, 2, 0, 0, 0],
    // class-specific endpoint
    &[7, 37, 1, 3, 16, 17, 18],
    // endpoint
    &[9, 5, 132, 2, 0, 2, 0, 0, 0],
    // class-specific endpoint
    &[7, 37, 1, 3, 32, 33, 34],
];

/// The MIDI streaming endpoints.
pub const USB_MIDI_OUT_ENDPOINT: u8 = 0x03;
pub const USB_MIDI_IN_ENDPOINT: u8 = 0x84;
