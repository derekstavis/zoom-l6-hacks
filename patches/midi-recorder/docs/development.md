# MIDI recording — development notes

[User guide](../README.md)

While a recorder take runs, the patch captures channel messages from three
places in L6 1.20 or L6max 1.10 firmware, stamps them with the take's position
in samples, and a low-priority task writes one Standard MIDI File per source
into the take's folder. It uses only entry hooks, a call hook and catalogued
addresses, so the same payload builds into the firmware and loads from the SD
card.

## Model support

L6 1.20 and L6max 1.10. Both models route MIDI the same way: the MIDI IN
jack's bytes are forwarded to USB cable 0 and drained whether or not a host is
attached, host bytes on cable 0 are queued for the MIDI OUT jack, and the
mixer announces its moves on cable 1 (Mixer Control). The models differ in
their recorder and in where the patch can keep state:

| | L6max | L6 |
| --- | --- | --- |
| File names | `MIDI_IN_NN.mid`, like `MASTER_NN.wav` | `MIDI_IN.MID`, like `MASTER.WAV` |
| Take position | The recorder's sample counter | The scheduler tick, converted to samples |
| State root, firmware build | `.data` in the MAIN image | A reserved RAM word, cleared at boot |
| State root, SD module | The module's `.data` | The module's `.data` |

## How it works

### Capture

| Source | Hook | L6max site | L6 site | Why there |
| --- | --- | --- | --- | --- |
| MIDI IN jack | Entry, `usb_midi_endpoint_send` | `0x80050888` | `0x8003cb08` | `MidiUartRcvMsg` copies every byte it receives to the USB cable 0 queue. `UsbMidiSendMsg` drains that queue into this function one message at a time, with or without a host attached (it returns early without one). Cable 0 carries nothing else |
| USB cable 0 from the host | Call, `din_midi_queue_send` | at `0x80056624` | at `0x80042132` | The USB receive task's one call that forwards host bytes to the MIDI OUT queue, with route 0 |
| Mixer | Entry, `usb_midi_queue_send` (L6max), `midi_send` (L6) | `0x80041f78` | `0x80031b70` | The firmware's single funnel to the host. The mixer announces its moves on cable 1 (Mixer Control), the editor protocol uses cable 2 |
| Take start | Entry, `rec_start_callback` | `0x80047268` | `0x8004d060` | Runs on `RecPlayCtl` after the take's folder is chosen. `recording_pad` (L6max) or `rec_state` (L6) is negative for a take and the pad number while a sound pad is sampled. On L6max it also starts a bounce, with `rec_bounce_mode` (`0x8051e588`) at 2 for a real-time bounce |
| Take stop | Entry, `rec_stop_callback` | `0x80047338` | `0x8004d100` | Runs on `RecPlayCtl` when the take stops |

Only a take records. Sampling a sound pad has no take folder. A bounce is a
mixdown, not a performance, and its files would take the last take's
numbers: the files' number is `current_project`, which a real-time bounce
leaves at the take's while it writes the next `MASTER_NN.wav`. An earlier
build recorded the bounce's MIDI over the take's files. Playback does not
call the start callback.

On L6 the host forward is skipped while the MIDI setting byte at
`0x8032e0e7` is set. L6max checks the same condition through a function pointer.
Both are clear in every tested configuration.

The three message sites see byte streams, not messages: each source has its
own parser that rebuilds channel messages with running status and drops
system messages, SysEx and real-time bytes. Producers append to a 1,024-entry
ring inside a critical section, with the take's time in samples:

- **L6max:** `rec_stream_position` (`0x20014b40`) while
  `rec_stream_position_valid` (`0x8020a28e`) is set. That counter is the
  take's position in samples; the files' End of Track lands within a quarter
  second of the WAV length.
- **L6:** the L6 recorder keeps no take position the patch can read (its
  stream counter at `0x20015e2c` wraps every 240,000 samples), so the time is
  `xTickCount` (1 kHz) times the file rate. The ticks between the start and
  stop callbacks matched the recorded length to within 2 ms.

### Writing

The first take allocates the state (about 11 KB) from the FreeRTOS heap and
starts the `MidiRecWrite` task (priority 9, 3 KB stack), below the stream
tasks and `RecPlayCtl` (10 and 11 on L6max, 11 and 12 on L6), so file writes
never delay audio. The task is created
with `xTaskCreate` directly; the L6max firmware's wrapper halts on failure.

The state's address is the patch's one fixed word. L6max runs its MAIN image
from RAM, so the payload keeps it in `.data.midi_recorder_root`, which every
reset restores. The L6 MAIN image is read-only, so the L6 firmware build keeps
it in the second word of `main_unreferenced_ram` (`0x800e0004`), RAM below
`.data` that the firmware never references; the Patch loader's registry root
takes the first word.
Reset keeps that RAM, so an entry hook on
`sys_l6_initialize_and_start_scheduler` clears the word as the firmware
starts. An SD module's `.data` lives in its heap allocation on either model.

At start, the hook copies the take directory (`recording_date_directory`), the
project number and the file rate into one of two start slots and queues a
start marker. The writer opens a source's file on its first message, named
from the directory like the take's WAV files, and buffers 512 bytes per file.
At the stop marker it writes End of Track at the stop position, flushes,
seeks back to offset 18 (`fs_seek` origin 2 is the start of the file) to fill
in the track length, and closes the file. The firmware's file calls take its
own file system locks, so the writer and the stream tasks never interleave
inside them.

Files declare `rate / 2` ticks per quarter note at 120 BPM, so one tick is
one sample at the take's rate (48 or 44.1 kHz). Messages are written with
full status bytes. When the ring fills, new messages are dropped and counted,
and the file gets a text event giving the count before End of Track.

## Source layout

- `common/recorder.rs`: the model-independent recorder: parsers, ring, start
  and stop markers and the writer task. It writes through the shared `File`
  API and synchronizes with `Semaphore`, `critical_section` and `spawn_task`
  from `patches/api/rust/`.
- `l6max/src/payload.rs`, `l6/src/payload.rs`: each model's hooks, and a
  `platform` module with what differs by model: the state root, the clock,
  the project number and the file naming. Firmware declarations come from
  `patches/api/firmware/`.
- `l6max/linker/link.ld`, `l6/linker/link.ld`: placement. The L6max firmware
  build's only static RAM is the 4-byte root; the L6 firmware build has none.

## Heap

Measured in the emulator after two takes, from the same setup-complete state
as the [heap table](../../README.md#heap-headroom):

| Model | Build | Free | Lowest free | Allocations |
| --- | --- | --- | --- | --- |
| L6max | Stock | 160,008 | 160,008 | 197 |
| L6max | midi-recorder in firmware | 145,640 | 145,640 | 201 |
| L6max | midi-recorder from SD | 141,584 | 141,584 | 203 |
| L6 | Stock | 163,104 | 163,104 | 203 → 205 |
| L6 | midi-recorder in firmware | 148,736 | 148,736 | 211 |
| L6 | midi-recorder from SD | 144,424 | 144,424 | 213 |

The patch allocates 14,368 bytes in four blocks at the first take (state,
task stack, task control block and semaphore) and frees nothing, on both
models. The L6 figures come from the `l6.matrix.prebuilt.fw-midi-recorder` and
`l6.matrix.prebuilt.sd-midi-recorder` accounting runs, which record the same two takes; the L6's own
recorder allocates and frees one block per take, which the allocation counts
include.

## Validation

```sh
cargo l6test run --case '*patches.midi-recorder.midi-recorder*'
cargo l6test run --case patches.midi-recorder.sd-midi-recorder --model all
cargo l6test run --case '*.matrix.*midi-recorder*' --model all
```

The cases record a take while sending MIDI to the MIDI IN jack and as a USB
host on cable 0, and muting and unmuting channel 1. They check each file's
structure, track name, exact message list, each message's time within the
take, and that its End of Track matches the take's master WAV. Before the
take, messages on both ports must not be recorded. The MIDI IN stream
includes a running status message and a real-time byte, the USB stream a
SysEx message; neither may appear. A second take without MIDI must leave no
MIDI files, and the heap must keep 128 KiB free. Playing that take back and
then sampling sound pad 1, both while MIDI arrives on both ports, must still
leave it without MIDI files. On L6max, `l6max-midi-recorder-bounce` records a
take with a tone, then runs a real-time bounce while MIDI arrives on both
ports: it may write no MIDI files and must leave the take's as they were. A
second take in the same project, `TRACKnn_02.wav`, then gets its own `_02`
MIDI files. `l6max-midi-recorder-quick-bounce` does the same with a quick
bounce. Each case runs one bounce: the firmware starts no second bounce in
the same project, and leaving bounce mode moves the next bounce to a new,
empty project. The `patches` suite runs the
same take in every combination with the other patches; there the mute values
are matched by prefix, since other checks can leave channel 1 muted. The L6
update case installs the patch through a firmware update and checks that the
patched image boots.

## Limitations

- Only channel messages are saved.
- The tests send real-time bytes between messages, not inside one. On macOS,
  a CoreMIDI packet holding `B0 07 F8 63` reaches the emulated MIDI IN jack
  as `B0 07 78 63 F7`, so stock firmware forwards CC 7 = 120 and the patch
  records that; the jack's UART trace shows the rewritten bytes.
- The quick bounce test sends only MIDI IN during the bounce: once a USB
  MIDI session is open, stock firmware in the emulator stops accepting USB
  MIDI after a quick bounce. The bounce check runs before any source is
  read, so it covers every source.
- Messages are stamped when the firmware handles them: MIDI IN messages after
  their last byte arrives, about 1 ms per byte at 31,250 baud. On L6 the
  stamp has the scheduler tick's 1 ms resolution.
- Recording on real hardware, card-full behavior and very long takes are
  unverified. A take longer than the 32-bit sample counter (about 24 hours at
  48 kHz) is not handled.
