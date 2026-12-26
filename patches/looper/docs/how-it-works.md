# How the L6max Looper works

Looper targets L6max MAIN 1.10 and uses the stock menu controller, live mixer, MIDI routes, and microSD filesystem. It owns four parts and a common repeat clock. The [operator manual](../README.md) covers playing and recording.

## Build and run in the emulator

Start from an [unpacked stock MAIN 1.10 package](../../../docs/development/tools/l6patch.md) and run from the repository root. Set `STOCK_DIR` to the unpacked package, `L6_QEMU` to a compatible emulator executable, and `SD_IMAGE` to a writable FAT card image.

```sh
session=$(mktemp -d /tmp/l6-looper.XXXXXX)
cargo l6patch firmware "$STOCK_DIR" "$session/firmware" --patch looper
cargo run --offline --locked -p l6nor -- apply \
  --firmware "$session/firmware" \
  --spec tests/emulator/fixtures/states/l6max-setup-complete.toml "$session/state"
cargo run --offline --locked -p l6max-host -- \
  --model l6max --firmware-dir "$session/firmware" --state-dir "$session/state" \
  --qemu "$L6_QEMU" --sd-image "$SD_IMAGE" --logs "$session/logs"
```

For the simulated controls use `--patch looper+ui-preview` and `--no-sd`. The preview keeps its simulated takes in RAM for the session. The live build is experimental. Physical SDRAM backing, DMA behavior, storage timing, and power-cut durability still need hardware validation.

## Returning to the recorder

The native menu puts the current submenu title in widget 7. **Stop & Exit** switches directly to the recorder, skipping the redraw that normally restores the main menu title. Looper saves the title resource when it borrows the menu stack and restores both together. This lets [Knobs on display](../../knob-dialog/docs/development.md) verify the stock widget before drawing. The [combined scenario](../tests/emulator/cases/l6max/looper-knobs.toml) checks the popup before and after Looper and the performance screen during a channel turn.

## Transport, audio, and MIDI

The first captured phrase sets the loop length at 48 kHz. The same frame counter drives the repeat, progress display, scheduled overdubs, mute changes, and MIDI. A queued overdub owns its destination even when the performer arms another part.

The live mixer copies input before the channel fader and mixes the loop return after the stock noise reduction stage. The storage worker preloads WAV data into rings and writes new takes separately from the mixer callback. It prioritizes playback refill over overdub I/O. If a refill falls behind, the live mixer keeps running while the Looper clock pauses so audio and MIDI resume together. Looper requires the stock recorder and card-reader mode to be idle.

A MIDI part captures channel messages from one selected input port and channel. A separate worker plays them through the selected stock output route and tracks notes and sustain by part. It releases them when the part stops, mutes, changes take, or wraps. Audio and MIDI edits take effect at a repeat. Overdubbing saves a new version of the part. A partial kept pass preserves the previous phrase outside the captured interval. Undo and redo swap the latest part revision in the current session.

## Fixed media workspace

The live payload requests 128 KiB with [`static_buffers!`](../../../docs/development/patch-api.md#boot-reserved-static-buffers). For the current build, the composer places it at `0x83be4000..0x83c04000`, immediately after the recorder capture lanes, and extends the guarded stock zero-fill descriptor.

| Region | Use |
| --- | --- |
| First 40 KiB | Shared audio or MIDI capture. The 32 KiB capture ring holds 8,192 mono or 4,096 stereo frames. Overdubs use another 8 KiB for up to 1,024 stereo frames. MIDI capture uses 24,000 bytes for 3,000 events. |
| Playback PCM, up to 64 KiB | Each audio part has 4,096 playback frames when all audio sources are mono. Selecting any stereo source reduces this to 2,048 frames per audio part. |
| MIDI slots from the end | Each MIDI part reserves 18,000 bytes for 3,000 playback events. Each event stores a 24-bit frame number and three MIDI bytes. One additional slot holds a replacement until the sender switches clips. |

Four MIDI parts and a replacement clip use 130,960 bytes including capture, leaving 112 bytes free. The 24-bit frame number preserves every sample position in a 60-second loop. Stop and Exit release access to the media buffers so the next request can reuse their addresses. FreeRTOS provides the storage and MIDI workers and semaphores on demand. The workers remain available until reset.

With the Patch loader installed, firmware payloads share a separate 64 KiB resident window. The live Looper payload uses about 43 KiB. The builder rejects combinations that exceed the window.

## Projects on microSD

Each project lives in a folder under `LOOPER/`, alongside the stock recorder’s separate `RECORDER/` tree. **Create Empty** creates a folder on the first recording using the mixer clock. Audio parts use 48 kHz IEEE float WAV. The [WAV writer](../l6max/src/wave.rs) reserves a zero sector and fills it on completion. A 460-byte RIFF `JUNK` payload places the first sample at byte 512 so full writes start on sector boundaries. The reader scans chunks and also accepts older 44-byte headers. MIDI parts use single-track Standard MIDI Files with one tick per audio frame at 120 BPM. Media filenames combine a part letter and a seven-digit hexadecimal revision, as in `A0000001.WAV` or `D0000002.MID`.

Each project manifest is 58 bytes. Integers are little-endian.

| Byte offset | Field |
| --- | --- |
| 0 | Six ASCII bytes `L6LP01` |
| 6 | 32-bit generation |
| 10 | 32-bit loop length in 48 kHz frames |
| 14 | Four 10-byte part records in A–D order |
| 54 | CRC-32 of bytes 0–53 |

A part record contains a 32-bit media revision, then six bytes for source, level, mute, MIDI input route, MIDI output route, and a reserved zero byte. Revision zero marks an empty part. Sources 1–8 select CH1–CH8 and 9 selects MIDI. The level is 0–10 in 10% steps. The mute flag is 0 or 1. In each route byte, bits 0–3 store the zero-based MIDI channel and bit 4 selects USB.

The worker closes new media before writing the inactive manifest slot, `LOOP0.L6P` or `LOOP1.L6P`. On reopen it uses the newest valid generation whose files pass format and length checks. A structurally incomplete generation can fall back to the older slot. A filesystem I/O error aborts the load. Removing or inserting a card invalidates the current request and loaded project.

## Diagnosing a failed take

**Save failed** covers several failures. Identify the armed part’s source and when the message appeared. Use a copy of the project folder for inspection. Check both manifests before interpreting a media file. An abandoned revision can remain on the card, and a later attempt can skip its filename.

- **Audio during OVERDUB.** At 48 kHz the empty capture ring holds about 171 ms of mono or 85 ms of stereo. The [storage worker](../l6max/src/audio.rs) refills playback first. Each [audio drain](../l6max/src/overdub.rs) handles at most 1,024 frames, about 21.3 ms of incoming audio. Once the worker has mixed these frames into its separate write buffer, the mixer can reuse their ring slots while the write is pending. If capture runs out of room, the worker closes the incomplete revision without publishing it. A short WAV with a zeroed first sector (44-byte header on older builds) is consistent with an interrupted write, including an overrun. It cannot by itself distinguish an overrun from an I/O failure or cancellation. An overdub onto a recorded part also reads the previous take. An empty destination skips that read.
- **MIDI at save time.** [MIDI capture](../l6max/src/midi.rs) counts channel messages on the selected port and channel. The display shows **MIDI full** if the new take exceeds 3,000 messages or if adding it to the loaded clip would exceed that limit. The worker checks the loaded event count before creating an overdub file and checks again while merging. An overflow leaves the previous manifest active. The count is per part across passes, independent of the 60-second first-take limit.
- **Either source.** File creation, writes, close and manifest publication can also fail. Record the firmware and patch selection, part source, elapsed time, card model and free space, and a directory listing with byte sizes. An early audio failure and a MIDI failure at the end of capture can have different causes.

## Hardware qualification

Test the candidate built by the catalog on an L6max with stock MAIN 1.10 as the
input package. Record the exact update SHA-256 and whether the stock updater
accepts it. Use a dedicated microSD card, then exercise these workflows.

- Record and reopen mono and stereo audio. Check loop length, stereo separation,
  playback level, and continuity while overdubbing or changing another part.
- Record and play back physical-jack and USB MIDI, including held notes, sustain,
  and release at stop, mute, and wrap. Play MIDI and audio together.
- Fill all four parts and exercise overdub, undo, redo, mute, project switching,
  card removal and reinsertion, and reopening after a power cycle.
- Exit Looper and check normal recording, bounce, scene recall, and pads.
  Repeat with the resident loader if testing a build alongside SD patches.

The release remains gated on the hardware results.
