// The stock L6max MAIN 1.10 USB device as a host enumerates it: the
// device descriptor and the full-speed configuration, one descriptor per
// entry. The firmware assembles the configuration at runtime; these are the
// bytes on the bus, as an enumeration of the emulated device returns them.
// l6-host-hle answers enumeration with them.

/// Zoom's USB vendor ID and the L6max's product ID.
pub const USB_VENDOR_ID: u16 = 0x1686;
pub const USB_PRODUCT_ID: u16 = 0x08f5;

/// The device descriptor: USB 2.0, interface-association class, 64-byte
/// control endpoint, strings 1 (manufacturer) and 2 (product).
pub const USB_DEVICE_DESCRIPTOR: [u8; 18] = [
    18, 1, 0, 2, 239, 2, 1, 64, 134, 22, 245, 8, 1, 0, 1, 2, 0, 1,
];

/// In USB File Transfer the device descriptor names this product, and the
/// configuration is `USB_CONFIGURATION` under this header with
/// `USB_STORAGE_INTERFACE` after it: interface 5, SCSI transparent over
/// bulk-only transport, OUT endpoint 6 and IN endpoint 0x85.
pub const USB_STORAGE_PRODUCT_ID: u16 = 0x08f4;
pub const USB_STORAGE_CONFIGURATION_HEADER: [u8; 9] = [9, 2, 18, 2, 6, 1, 0, 192, 4];
pub const USB_STORAGE_INTERFACE: &[&[u8]] = &[
    &[9, 4, 5, 0, 2, 8, 6, 80, 0],
    &[7, 5, 6, 2, 0, 2, 0],
    &[7, 5, 133, 2, 0, 2, 0],
];
pub const USB_STORAGE_OUT_ENDPOINT: u8 = 6;
pub const USB_STORAGE_IN_ENDPOINT: u8 = 0x85;
/// The card reader's INQUIRY data: a removable direct-access device, SPC-4,
/// "ZOOM" "L6max SD R&W" "1.00".
pub const USB_STORAGE_INQUIRY: [u8; 36] =
    *b"\x00\x80\x06\x02\x1f\x00\x00\x00ZOOM    L6max SD R&W    1.00";
/// The first TEST UNIT READY after the switch fails with UNIT ATTENTION,
/// medium may have changed; commands it does not take, SYNCHRONIZE CACHE
/// among them, fail with ILLEGAL REQUEST, invalid command. Sense key and
/// additional sense code.
pub const USB_STORAGE_SENSE_MEDIUM_CHANGED: (u8, u8) = (6, 0x28);
pub const USB_STORAGE_SENSE_INVALID_COMMAND: (u8, u8) = (5, 0x20);

/// The configuration: audio control (interface 0), audio streaming out and
/// in (1, 2), then MIDI control (3) and streaming (4) with three cables:
/// OUT endpoint 3 feeds embedded jacks 16-18, IN endpoint 0x84 sends from
/// jacks 32-34.
pub const USB_CONFIGURATION: &[&[u8]] = &[
    // configuration
    &[9, 2, 251, 1, 5, 1, 0, 192, 4],
    // interface association
    &[8, 11, 0, 3, 1, 0, 32, 0],
    // interface 0 alternate 0, class 1.1
    &[9, 4, 0, 0, 0, 1, 1, 32, 3],
    // class-specific interface
    &[9, 36, 1, 0, 2, 8, 101, 0, 0],
    // class-specific interface
    &[8, 36, 10, 40, 3, 7, 0, 6],
    // class-specific interface
    &[17, 36, 2, 2, 1, 1, 0, 40, 4, 0, 0, 0, 0, 0, 0, 0, 0],
    // class-specific interface
    &[
        26, 36, 6, 10, 2, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    // class-specific interface
    &[12, 36, 3, 20, 3, 6, 0, 10, 40, 0, 0, 0],
    // class-specific interface
    &[17, 36, 2, 3, 3, 6, 0, 40, 14, 0, 0, 0, 0, 0, 0, 0, 0],
    // class-specific interface
    &[12, 36, 3, 21, 1, 1, 0, 3, 40, 0, 0, 0],
    // interface 1 alternate 0, class 1.2
    &[9, 4, 1, 0, 0, 1, 2, 32, 4],
    // interface 1 alternate 1, class 1.2
    &[9, 4, 1, 1, 2, 1, 2, 32, 4],
    // class-specific interface
    &[16, 36, 1, 2, 0, 1, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 24],
    // endpoint 0x02
    &[7, 5, 2, 5, 112, 0, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // endpoint 0x82
    &[7, 5, 130, 17, 4, 0, 4],
    // interface 1 alternate 2, class 1.2
    &[9, 4, 1, 2, 2, 1, 2, 32, 4],
    // class-specific interface
    &[16, 36, 1, 2, 0, 1, 4, 0, 0, 0, 4, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 32],
    // endpoint 0x02
    &[7, 5, 2, 5, 112, 0, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // endpoint 0x82
    &[7, 5, 130, 17, 4, 0, 4],
    // interface 2 alternate 0, class 1.2
    &[9, 4, 2, 0, 0, 1, 2, 32, 5],
    // interface 2 alternate 1, class 1.2
    &[9, 4, 2, 1, 1, 1, 2, 32, 5],
    // class-specific interface
    &[16, 36, 1, 21, 0, 1, 1, 0, 0, 0, 14, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 24],
    // endpoint 0x81
    &[7, 5, 129, 5, 136, 1, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // interface 2 alternate 2, class 1.2
    &[9, 4, 2, 2, 1, 1, 2, 32, 5],
    // class-specific interface
    &[16, 36, 1, 21, 0, 1, 4, 0, 0, 0, 14, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 32],
    // endpoint 0x81
    &[7, 5, 129, 5, 136, 1, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // interface association
    &[8, 11, 3, 2, 1, 0, 0, 0],
    // interface 3 alternate 0, class 1.1
    &[9, 4, 3, 0, 0, 1, 1, 0, 10],
    // class-specific interface
    &[9, 36, 1, 0, 1, 9, 0, 1, 4],
    // interface 4 alternate 0, class 1.3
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
    // endpoint 0x03
    &[9, 5, 3, 2, 0, 2, 0, 0, 0],
    // class-specific endpoint
    &[7, 37, 1, 3, 16, 17, 18],
    // endpoint 0x84
    &[9, 5, 132, 2, 0, 2, 0, 0, 0],
    // class-specific endpoint
    &[7, 37, 1, 3, 32, 33, 34],
];

/// USB Audio Interface > Mode > Stereo Mix restarts the USB device as this
/// product, with this configuration: `USB_CONFIGURATION`'s layout with two
/// channels each way, 56-byte audio packets and a 0x5d-byte audio control
/// block. Multi Track restarts it as `USB_PRODUCT_ID`. The editor's
/// usbAudioIFMode setter does the same with 1 and 0. Observed in QEMU.
pub const USB_AUDIO_INTERFACE_PRODUCT_ID: u16 = 0x08f3;
/// The controller stops at a mode change and runs again this much later:
/// 1,150 to 1,250 ms in one QEMU observation.
pub const USB_AUDIO_MODE_RESTART_MS: u64 = 1_200;
pub const USB_AUDIO_INTERFACE_CONFIGURATION: &[&[u8]] = &[
    // configuration
    &[9, 2, 243, 1, 5, 1, 0, 192, 4],
    // interface association
    &[8, 11, 0, 3, 1, 0, 32, 0],
    // interface 0 alternate 0, class 1.1
    &[9, 4, 0, 0, 0, 1, 1, 32, 3],
    // class-specific interface
    &[9, 36, 1, 0, 2, 8, 93, 0, 0],
    // class-specific interface
    &[8, 36, 10, 40, 3, 7, 0, 6],
    // class-specific interface
    &[17, 36, 2, 2, 1, 1, 0, 40, 2, 0, 0, 0, 0, 0, 0, 0, 0],
    // class-specific interface
    &[18, 36, 6, 10, 2, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    // class-specific interface
    &[12, 36, 3, 20, 3, 6, 0, 10, 40, 0, 0, 0],
    // class-specific interface
    &[17, 36, 2, 3, 3, 6, 0, 40, 2, 0, 0, 0, 0, 0, 0, 0, 0],
    // class-specific interface
    &[12, 36, 3, 21, 1, 1, 0, 3, 40, 0, 0, 0],
    // interface 1 alternate 0, class 1.2
    &[9, 4, 1, 0, 0, 1, 2, 32, 4],
    // interface 1 alternate 1, class 1.2
    &[9, 4, 1, 1, 2, 1, 2, 32, 4],
    // class-specific interface
    &[16, 36, 1, 2, 0, 1, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 24],
    // endpoint 0x02
    &[7, 5, 2, 5, 56, 0, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // endpoint 0x82
    &[7, 5, 130, 17, 4, 0, 4],
    // interface 1 alternate 2, class 1.2
    &[9, 4, 1, 2, 2, 1, 2, 32, 4],
    // class-specific interface
    &[16, 36, 1, 2, 0, 1, 4, 0, 0, 0, 2, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 32],
    // endpoint 0x02
    &[7, 5, 2, 5, 56, 0, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // endpoint 0x82
    &[7, 5, 130, 17, 4, 0, 4],
    // interface 2 alternate 0, class 1.2
    &[9, 4, 2, 0, 0, 1, 2, 32, 5],
    // interface 2 alternate 1, class 1.2
    &[9, 4, 2, 1, 1, 1, 2, 32, 5],
    // class-specific interface
    &[16, 36, 1, 21, 0, 1, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 24],
    // endpoint 0x81
    &[7, 5, 129, 5, 56, 0, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // interface 2 alternate 2, class 1.2
    &[9, 4, 2, 2, 1, 1, 2, 32, 5],
    // class-specific interface
    &[16, 36, 1, 21, 0, 1, 4, 0, 0, 0, 2, 0, 0, 0, 0, 0],
    // class-specific interface
    &[6, 36, 2, 1, 4, 32],
    // endpoint 0x81
    &[7, 5, 129, 5, 56, 0, 1],
    // class-specific endpoint
    &[8, 37, 1, 0, 0, 0, 0, 0],
    // interface association
    &[8, 11, 3, 2, 1, 0, 0, 0],
    // interface 3 alternate 0, class 1.1
    &[9, 4, 3, 0, 0, 1, 1, 0, 10],
    // class-specific interface
    &[9, 36, 1, 0, 1, 9, 0, 1, 4],
    // interface 4 alternate 0, class 1.3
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
    // endpoint 0x03
    &[9, 5, 3, 2, 0, 2, 0, 0, 0],
    // class-specific endpoint
    &[7, 37, 1, 3, 16, 17, 18],
    // endpoint 0x84
    &[9, 5, 132, 2, 0, 2, 0, 0, 0],
    // class-specific endpoint
    &[7, 37, 1, 3, 32, 33, 34],
];

/// The MIDI streaming endpoints and cables.
pub const USB_MIDI_OUT_ENDPOINT: u8 = 0x03;
pub const USB_MIDI_IN_ENDPOINT: u8 = 0x84;
/// Cable 0: the MIDI I/O port; 1: the mixer control port; 2: the editor port.
pub const USB_MIDI_CABLE_IO: u8 = 0;
pub const USB_MIDI_CABLE_MIXER: u8 = 1;
pub const USB_MIDI_CABLE_EDITOR: u8 = 2;
