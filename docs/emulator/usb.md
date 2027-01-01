# SD storage and USB

[Documentation index](../README.md)

The board models card detection, the RT USDHC controller, and a USB device
controller. The firmware owns card
initialization, its filesystem, USB descriptors, MIDI processing, and SCSI
commands. Host requests reach those handlers through modeled peripherals.

## SD card

In the macOS bundle, **File → Use SD Card Folder…** imports a folder into a
private persistent card and inserts it live, like inserting a card into the
slot, with no engine restart; **File → Eject SD Card** removes it the same
way and **File → Insert SD Card** puts it back. See the
[app guide](../guides/macos-app.md#use-a-folder-as-the-sd-card) for semantics and limits.
From a source checkout, create the same folder snapshot explicitly:

```sh
cargo run -p l6fs -- card import /path/to/card.img --directory /path/to/sd-folder --model l6max
cargo run -p l6max-gui -- /path/to/qemu-system-arm --sd-image /path/to/card.img
```

| Surface | Mapping |
| --- | --- |
| Card detect | GPIO2 pin 28, active high |
| GPIO2 upper-bank IRQ | NVIC 83 |
| USDHC1 | `0x402c0000`, NVIC 110 |
| Card transport | Upstream QEMU SD card, SDHCI/IMX USDHC, ADMA and block backend |

The card-detect setup at `0x80022a90` samples GPIO2 and invokes its insertion
callback when bit 28 is high. Firmware also enables that pin's interrupt.
The board samples QEMU SDBus medium state at the existing virtual millisecond
tick, updates the input, latches GPIO ISR, and raises IRQ 83 when unmasked.
GPIO ISR is write-one-to-clear. QMP media replacement therefore changes both
the card model and the detect pin. The Rust QAPI client provides `eject_sd`
and `insert_sd`, wrapped as `Engine::eject_sd`/`insert_sd`. The slot itself
is always inherited (an `-drive if=sd,id=l6-sd` with no `file=` when no card
is given at boot, like the real card-edge connector is always present), so
both work at any time, including inserting a card that was never attached at
boot — no engine restart needed either way, mirroring the [USB and DIN MIDI
jacks' own hotplug](#hotplug).

RT USDHC derives its clock and power from the SoC. Firmware waits for
PRES_STATE.SDSTB before programming SYS_CTRL, whose low three bits are reserved
on this controller. QEMU's SDHCI clock model instead requires an internal
clock enable bit. The board adapter retains the firmware-visible divider and
timeout fields, supplies stable SoC clock and 3.3 V power, and translates
reset requests. RSTA/RSTC/RSTD and INITA self-clear. Card removal does not
gate that clock, so a command issued to an empty slot ends with a command
timeout error. PROT_CTRL WECINT/WECINS/WECRM enable wakeup events only; the
adapter keeps them readable but out of the interrupt decision, so card
insertion and removal interrupt only through INT_SIGNAL_EN. Card commands, DMA
and controller interrupts continue through upstream QEMU.

### Card layout

Observed on firmware 1.10 through the emulator, by pressing Record, on L6max unless
noted:

| Card | Result |
| --- | --- |
| FAT16 with 2 KiB clusters | `Invalid SD Card!` |
| FAT16 with 16 KiB clusters, no system file | Opens the SD Card menu, which also blocks pad input |
| FAT16 with 16 KiB clusters, with the system file | Records, on L6 and L6max |
| FAT32 with 8 KiB clusters or less, up to 16 GiB | `Invalid SD Card!` |
| FAT32 with 16 KiB clusters, up to 32 GiB | `Invalid SD Card!` |
| FAT32 with 32 KiB clusters, 2.5 to 16 GiB, with the system file | Records; 4 GiB also on L6 |
| FAT32 with 32 KiB clusters, 33 GiB | `Invalid SD Card!` |
| exFAT, 32 GiB or smaller | `Invalid SD Card!` |
| exFAT, 33 GiB or larger, 128 KiB clusters, with the system file | Records |

The system file is `ZOOM_L6max.sys` on L6max and `ZOOM_L6.SYS` on L6, as observed on
cards the firmware formatted. It is 2188 bytes: a header naming the file with
ZOOM's copyright notice, a version ` 1.00` at offset `0x50`, the model name padded to
32 bytes at `0x60`, and zeros. Generated cards include it. Cards with small clusters still boot and play assigned pads. WAV
files need the FAT archive attribute to appear in the firmware's file list. The firmware's
own Format, on a 4 GiB card, writes an MBR with one FAT32 partition at sector 8192,
32 KiB clusters, and the label `ZOOM_SD`. Generated cards are 4 GiB FAT32 with 32 KiB
clusters, with no partition table. They are sparse, so they use only the disk
space their files need.

### Validation

Validation covers CMD0/8, ACMD41, identification, card selection, CMD17/18
reads, filesystem startup, and removal/reinsertion. With the tested FAT32
image, the recorder changes from `No SD Card` to `No File`. Removing the
medium restores `No SD Card`; reinserting it restores the original recorder
frame and produces a new initialization/read sequence. A card that holds a
recorder project returns with a new project named from the current clock
instead of the project selected at power-on.

## USB device controller

| Surface | Mapping |
| --- | --- |
| ChipIdea USB1 | `0x402e0000`, NVIC 113 |
| Queue-head list | Firmware programs ENDPTLISTADDR, observed `0x20007000` |
| Queue heads / dTDs | 64-byte / 32-byte guest-memory DMA structures |
| Normal device | VID `1686`, PID `08f5`, configuration 507 bytes, 5 interfaces |
| USB MIDI | Interface 4; bulk OUT 3, IN 4; 3 cables |
| File-transfer device | Adds mass-storage interface 5; bulk IN 5, OUT 6 |

Upstream QEMU's ChipIdea implementation models the host controller. The
board's device model handles reset, setup packets, endpoint prime/flush,
DMA transfer completion, stalls, write-one-to-clear status, OTG VBUS status,
and USB IRQ delivery. SOF interrupts run on QEMU virtual time at 1 ms; FRINDEX
uses 125 microsecond increments. It advertises high-speed device operation.

A dedicated inherited Unix socket carries host setup/IN/OUT transactions and
replies. It uses no socket pathname or shared RAM file. QEMU reads and writes
guest dQH/dTD buffers through the CPU address space, then updates controller
status and interrupts. Rust does not substitute descriptors or execute
firmware class handlers on the host.

The firmware exposes USB audio and MIDI descriptors in normal mode. Selecting
`USB File Transfer` in the recorder menu adds the mass-storage interface.
The firmware's menu entry is index 5, after Project, Recorder Mode, Sound Pad,
Mixer and SD Card. The transition stops and restarts the USB controller;
host enumeration allows that transition and bus-reset processing to finish.
The device model tracks a host SETUP until an EP0 transfer completes it. When
firmware flushes every endpoint or resets the controller first, as its bus-reset
handling does, later EP0 tokens return ECONNRESET and the host resends the
control transfer from SETUP.

L6 and L6max both enumerate through the direct USB device socket. On L6, the
USB startup wrapper, initializer, and PHY gate run at about 3.1 seconds in a
volatile QEMU boot, followed by controller-register writes. The direct L6 USB
smoke reads the 18-byte device descriptor and 598-byte configuration, accepts
`SET_CONFIGURATION`, and receives an encoder-generated MIDI packet. The
model-aware direct MIDI smoke also passes the host-to-device path: L6 emits
CC 83 for the tested encoder, and host CC 81 changes its channel-1 indicator
ring from `0x1` to `0x3`. L6max retains its CC 81 encoder mapping and its ring
changes from `0x1` to `0x1ff`. These are QEMU results; physical USB behavior
has not been tested.

### L6max USB modes

L6max 1.10 presents three USB identities, captured through the emulator with
the [`usb-modes-l6max.toml`](../../tools/l6dbg/recipes/usb-modes-l6max.toml)
`l6dbg` recipe. All use VID `1686`, USB 2.00, one configuration and device
class `EF/02/01` (interface association). The device stalls the device
qualifier, other-speed configuration and BOS requests, so it describes
high-speed operation only. Each mode change restarts the device and the host
enumerates it again.

| Mode | Entered by | PID | Configuration | Interfaces |
| --- | --- | --- | --- | --- |
| Normal | Boot | `08f5` | 507 bytes | 5 |
| Audio interface mode | [Editor](../firmware/protocols/editor-midi.md#parameter-change) `usbAudioIFMode` (`18`) = 1 | `08f3` | 499 bytes | 5 |
| SD card reader | Editor `sdCardReaderMode` (`09`) = 1 | `08f2` | 522 bytes | 6 |
| USB File Transfer | Recorder menu, from normal mode | `08f4` | 530 bytes | 6 |

The recipe enters card reader mode from audio interface mode, so that capture
carries the two-channel audio formats. USB File Transfer, captured from the
`l6max.usb.usb-storage` case, keeps the normal configuration and appends
interface 5. About 1.3 s after the menu action the device restarts.

As a card reader, the device answers INQUIRY as a removable direct-access
device, vendor `ZOOM`, product `L6max SD R&W`, revision `1.00`. The first TEST
UNIT READY fails with UNIT ATTENTION (ASC `28`, medium may have changed).
READ CAPACITY reports the card's last 512-byte sector. SYNCHRONIZE CACHE
fails with ILLEGAL REQUEST (ASC `20`, invalid command).

| Interface | Function | Endpoints |
| --- | --- | --- |
| 0 | USB Audio 2.0 control (association of interfaces 0–2) | — |
| 1 | Playback; alternates 1 (24-bit) and 2 (32-bit) | `02` OUT isochronous; `82` IN isochronous feedback, 4 bytes, interval 4 |
| 2 | Record; alternates 1 and 2 | `81` IN isochronous |
| 3 | Audio control for MIDI (association of interfaces 3–4) | — |
| 4 | MIDI streaming, three cables each way | `03` OUT bulk 512, `84` IN bulk 512 |
| 5 | Mass storage, bulk-only SCSI (card reader only) | `06` OUT bulk 512, `85` IN bulk 512 |

| Mode | Playback `02` per microframe | Record `81` per microframe | Channels |
| --- | --- | --- | --- |
| Normal | 112 bytes | 392 bytes | 4 out, 14 in, 4-byte subslots |
| Audio interface mode | 56 bytes | 56 bytes | 2 out, 2 in |

Endpoint numbers IN 1, 2, 4 and OUT 2, 3 are used in every mode, plus IN 5
and OUT 6 as a card reader. IN 3, 6, 7 and OUT 1, 4, 5, 7 are unused in every
mode. The RT1040 controller provides endpoint numbers 0–7 in each direction.

L6 1.20's normal device, captured from QEMU with an `l6dbg`
`usb-descriptors` step, is PID `089f` with a 598-byte configuration. It has
the same interfaces and endpoints, but each streaming interface has three
alternates: 1 carries two channels of 24-bit PCM, 2 every channel as 24-bit
PCM and 3 every channel as 32-bit floats. Playback has 4 channels and
capture 12; the endpoints take 112-byte and 336-byte packets. The
[firmware API](../../patches/api/firmware/l6/usb_descriptors.rs) declares
the descriptors.

## USB audio

The direct USB test host schedules isochronous IN and OUT transfers in
125 µs microframes. The [stock USB audio case](../../tests/emulator/cases/usb/usb-audio-stock.toml)
exercises 48 kHz stereo on L6 and L6max and checks the change when the USB
source is switched off or muted. The [44.1 kHz audio patch cases](../../patches/rate-44k1hz/tests/emulator/cases/)
also exercise the patched sample-rate modes, including host-selected rates.
The desktop app sends mixer output to its host audio backend. Direct USB
streaming is available through the diagnostic test host.

## Native MIDI

Run the native app with `--usb` to expose three CoreMIDI source/destination
pairs on macOS. The MAIN firmware reset vector selects the model-specific
names automatically:

- L6: `L6 MIDI I/O Port (Emulator)`, `L6 Mixer Control Port (Emulator)`, and
  `for L6 Editor Port (Emulator)`.
- L6max: `L6max MIDI I/O Port (Emulator)`, `L6max Mixer Control Port
  (Emulator)`, and `for L6 Editor Port (Emulator)`.

These correspond to the documented USB MIDI ports in the [L6 operation
manual](https://zoomcorp.com/manuals/l6-en/) and [L6max operation
manual](https://zoomcorp.com/manuals/l6max-en/).
The CoreMIDI callback queues bytes to a worker, which preserves running status
and SysEx across packet boundaries and converts them into USB MIDI 1.0 event
packets. Firmware-generated endpoint data takes the reverse path. The worker
continues consuming MIDI IN even when no host application is connected.
Closing the engine cancels socket operations, joins the worker and disposes
its endpoints.

The ports appear after firmware completes USB enumeration; startup can take
longer in host wall time than the guest-time initialization. Clients should
wait for the endpoints. `--auto-usb-unlock` supplies the L6 startup inputs used
by the direct MIDI-sync scenario; basic Editor connectivity does not require it.

### Hotplug

Both the USB cable and the DIN MIDI jacks are hotpluggable at any time,
matching real hardware — no engine restart needed. `--usb` and `--midi` only
pick the state at startup; the native app's **Connections** menu toggles each
independently while running, offering "Connect USB" or "Disconnect USB" and
"Connect MIDI" or "Disconnect MIDI" for the current state, and `Engine::connect_usb`/`disconnect_usb`/
`connect_midi`/`disconnect_midi` do the same from code (`engine.rs`).

Disconnecting USB removes its host endpoints and reconnecting enumerates the
guest again. Disconnecting DIN MIDI closes its host port; guest output is
drained and discarded until the port is reconnected.

### Host MIDI back ends

The worker is written once, against the `HostMidi` trait in
`emulator/host/src/host_midi/`: `open` creates the three endpoints, `read`
drains messages host applications sent (per cable), and `write` delivers device
bytes to a cable's subscribers. Back ends are selected by `cfg`:

| Platform | Back end | Endpoints |
| --- | --- | --- |
| macOS | CoreMIDI | Virtual sources and destinations |
| Linux | ALSA sequencer | One client, `L6max Emulator`, three duplex subscribable ports (`aconnect -l`) |
| Other | none | The worker still drains the device and reports "Host MIDI unavailable" |

Dropping a back end removes its endpoints. A new platform adds one file that
implements `HostMidi`. USB framing, chunking and cable routing stay in
`usb_midi.rs` and are unit-tested with an in-memory back end. Opening
`/dev/snd/seq` may need `audio` group membership; see the
[Linux guide](../guides/linux.md). The `l6max-direct-midi-sync` driver case
exercises USB MIDI without a host MIDI system and checks the mixer-control
cable routing.

The mixer-control round trip is verified with a separate host MIDI client (CoreMIDI on macOS, ALSA on Linux):
a channel-1 encoder produces CC `0x51` on cable 1, and host CC `0x51` with
value 100 changes the firmware-driven channel-1 GPIO LED ring.

## Physical MIDI IN/OUT (DIN/TRS) jacks

Use `--midi` to expose the model's MIDI IN/OUT port independently of USB.
The native app can connect or disconnect the port from **Connections** while
the emulator is running. L6 uses MAIN LPUART2 and L6max uses LPUART3.

The L6max MIDI input forwards messages to the USB MIDI I/O port. The optional
[Mixer MIDI control patch](../../patches/din-mixer-control/README.md) adds
the mixer-control route on L6max. Stock L6 has separate cases for
[DIN mixer control](../../tests/emulator/cases/l6/midi/din-sweep.toml) and
[DIN-to-USB forwarding](../../tests/emulator/cases/l6/midi/din-usb-forwarding.toml).

## Host file access

The `l6fs usb` tool starts its own engine, accepts the startup dialogs using
GPIO button events, selects USB File Transfer, enumerates the device, and
uses USB Bulk-Only Transport. SCSI INQUIRY identifies `ZOOM / L6max SD R&W /
1.00`. TEST UNIT READY and REQUEST SENSE handle startup unit attention before
READ CAPACITY. READ(10) and WRITE(10) reach the firmware SD driver. The Rust
FAT filesystem accesses a cached, seekable USB disk; dirty sectors are flushed
before shutdown. Both superfloppy FAT volumes and FAT MBR partitions are
supported.

From the repository root:

```sh
# Create an empty FAT32 raw card. Existing files are never overwritten.
cargo run -p l6fs -- card create /path/to/card.img --model l6max

# Native panel with SD storage and host MIDI ports (CoreMIDI or ALSA).
cargo run -p l6max-gui -- --sd-image /path/to/card.img --usb

# File commands own a separate guest; the card image has one QEMU owner at a time.
cargo run -p l6fs -- usb --sd-image /path/to/card.img -- list /
cargo run -p l6fs -- usb --sd-image /path/to/card.img -- get /TRACK.WAV /path/to/track.wav
cargo run -p l6fs -- usb --sd-image /path/to/card.img -- put /path/to/track.wav /TRACK.WAV
```

`put` replaces the named SD file. Firmware and card images remain local and
are excluded from Git. USB file access has been validated by creating,
writing, reading and deleting a 1537-byte file, crossing sector boundaries.
Separate `put` and `get` runs also verified byte-identical readback after
restarting the guest with the same card image.

## Validation

```sh
cargo test -p l6max-host --lib
cargo run --offline --locked -p l6test -- run --case storage.storage-empty --model l6 --config config.toml
cargo run --offline --locked -p l6test -- run --case storage.storage --model l6max --config config.toml
cargo run --offline --locked -p l6test -- run --case usb.usb --model l6max --config config.toml
cargo run --offline --locked -p l6test -- run --case l6max.usb.usb-storage --model l6max --config config.toml
```

The `usb-storage` driver case writes back an unchanged sector and checks the
FAT-level round trip by creating a temporary test file, reading it back
byte-for-byte, and deleting it. Integration checks use guest-clock input
durations and published frames; they do not move the host mouse. Logs and
captured screens are excluded from Git.

## Current limits

- Finder/OS USB disk mounting is not implemented; host file access uses
  `l6fs usb`.
- The diagnostic USB audio host covers the transfers described in
  [USB audio](#usb-audio). Complete compatibility with the L6 Editor and
  physical USB and MIDI timing remain unverified.
- Host MIDI bridging uses CoreMIDI on macOS and the ALSA sequencer on Linux;
  other platforms have no bridge (see the back-end table above). The USB link
  to QEMU is a Unix socket pair with inherited descriptors, so Windows is not
  supported.
- Ordinary USB transactions consume complete dTDs or short OUT stages, up to
  16 KiB. Full-packet partial dTD transfers remain unsupported.
- USDHC clock, initialization clocks, and regulator transitions are functional
  approximations rather than cycle-accurate electrical timing.
- GPIO interrupt modeling here covers the SD detect input, not every GPIO pin.
