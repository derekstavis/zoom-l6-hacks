# Looper projects on microSD

Design proposal for L6max MAIN 1.10. The current Looper provides a UI preview and an opt-in SD build that records, overdubs, and reopens up to four mono audio, stereo audio, or MIDI parts with a shared repeat length. Audio and MIDI still originate from live capture in the Looper workflow.

The [stock audio analysis](stock-audio-design.md) tracks the recorder and bounce internals, the reuse boundaries, and the probes behind the audio hooks. The [probe results](audio-probe-results.md) record what the emulator has verified.

## What the recorder does

The stock recorder groups media and settings in a timestamped folder under `RECORDER/`. It writes mono and stereo WAV tracks and can also write a stereo master. The numbered file suffix identifies the take within the project. Its **Project** menu provides **Create Empty**, **Select**, and maintenance actions such as rename, copy, protect, and delete. Its home-screen arrows also browse projects. [Zoom L6max project layout](https://zoomcorp.com/documents/3789/E_L6max.pdf#page=97) · [Project selection](https://zoomcorp.com/documents/3789/E_L6max.pdf#page=101)

The observed 1.10 firmware writes a 3,388-byte `L6MAXPRJDATA.prj` and 48 kHz float WAVs with an extra `PAD ` chunk. The manual’s diagram shows a different settings filename. The captured files and fixture generator agree on the 1.10 name and layout. The settings contain mixer data, including track levels. The existing emulator case loads a generated recorder project at boot and checks audio playback. [Recorder project research](https://github.com/derekstavis/zoom-l6max-research/blob/main/docs/firmware/model-subsystems.md#recorder-project-files) · [SD fixture generator](../../../tools/sd-image/src/spec.rs) · [Playback case](../../../tests/emulator/cases/audio/l6max-recorder-playback.toml)

The firmware separates recorder commands from streaming. `RecPlayCtl` runs queued commands, and the streaming tasks handle file access, preload, and record/play updates. The MIDI recorder patch separately demonstrates that a low-priority patch task can write sidecar MIDI files through the firmware filesystem while the recorder is active. Its observed behavior establishes task-context filesystem access. Looper still needs its own real-time and card-latency measurements. [Recorder runtime state](https://github.com/derekstavis/zoom-l6max-research/blob/main/docs/firmware/recorder-runtime-state.md#control-blocks) · [MIDI recorder implementation notes](../../midi-recorder/docs/development.md)

## Project workflow

The stock wildcard search returned both folders and regular files for `A:\LOOPER\*` with the directory mask. The emulator probe returned short filenames at search-record offset `0x12` and long filenames at `0x2c`, including a timestamped folder and a name containing a space. The project picker can skip dot entries and validate each candidate's manifest before displaying it. [Filesystem bindings](../../api/firmware/l6max/fs.rs)


- Tap **MENU → Project → Select Project** while stopped. The storage worker checks each candidate's manifest and media before returning a page. The native menu scrolls through up to eight names per page plus navigation rows. **Confirm** loads the project stopped at frame zero, and **Play/Stop** starts playback.
- **Project → Create Empty** clears the in-memory session. The first recording creates its folder as `YYMMDD_HHMMSS` using the stock RTC. The worker chooses a suffix for collisions, or a numbered name if the clock is unset. The old project stays on the card.
- Save completed passes, mute choices, and part settings automatically when stopping. **Save Project** commits changes made while stopped. For a future recovery flow after a failed save, offer **Save & Continue**, **Discard**, and **Cancel**, with **Cancel** selected initially. Keep the active project visible and usable if selecting another fails.
- Keep Up/Down for arming and hold MENU for the armed layer’s Setup. Project browsing, save feedback, and error prompts use the existing native menu and notification patterns, leaving the four-column performance screen available for the transport and layers.

## On-card layout

Each folder uses the two manifest filenames below and generation-specific WAVs. The 24-byte `L6LOOP01` manifest records one mono slot, the generation, frame count, capture source, and a CRC32. The reader still accepts it. Audio-only preview saves used a 52-byte `L6LOOP02` manifest with an 8-byte magic, a 32-bit generation and frame count, an 8-byte record for each part, and a CRC32. Each part record contains a 32-bit media revision, an input channel, a return level, a mute byte, and a reserved byte. Revision zero indicates an empty part. The reader still accepts both formats. Current saves use `L6LOOP03` with four 10-byte part records, expanding the manifest to 60 bytes. Each record adds an input and output MIDI route. The low four bits carry the zero-based channel and bit four selects USB. All versions use little-endian integers and a fixed 48 kHz frame clock. Clearing the last part saves a zero-length project.

Use the recorder’s folder-per-project convention under a sibling directory on the same card. Stock recorder software can continue to manage `RECORDER/` independently. Looper owns a separate manifest because its loop length, part routing, and MIDI data need a different schema from the recorder’s mixer settings. This example contains audio on A and MIDI on D.

```text
LOOPER/261215_142530/
  LOOP0.L6P
  LOOP1.L6P
  A0000001.WAV
  D0000002.MID
```

- Stopped/playing state, cursor, armed selection, pending commands, and the single undo/redo operation are session state. Loading starts stopped at frame zero. The source determines the audio layout. CH1–CH4 use mono WAV and CH5–CH8 use stereo WAV. A MIDI source uses an SMF and the saved route.
- Audio parts use standard 48 kHz IEEE float WAV. The loader validates the channel count against the stored source and rejects audio with a different sample rate. MIDI tracks use Standard MIDI Files. The End of Track position preserves trailing silence on the common frame clock. The MIDI recorder already demonstrates a one-tick-per-sample SMF encoding at the supported rates.
- The worker writes changed media to fresh filenames and checks close before updating the inactive manifest slot. Each slot includes a generation and a checksum. On reopen, select the highest valid generation whose referenced media pass length and format checks. A corrupt or incomplete new generation falls back to the prior one. If both fail, show a project error and keep the current session. Keep media referenced by either valid manifest or the active session’s undo/redo state. Future reclamation must keep both manifest generations and the current session’s undo/redo media. Interrupted performance can lose work since the last completed save. The firmware’s flush semantics and power-cut behavior need verification before promising recovery guarantees.
- Check media bounds and reject invalid part IDs, unsafe paths, incompatible versions or rates, truncated data, and out-of-range MIDI events. Keep card-absent, full-card, invalid-card, and USB card-reader paths explicit. Each observed removal or insertion invalidates the current request and loaded project. The manifest writer checks the request and volume around publication. Card-detect timing and rapid physical swaps still require hardware validation. Close handles before releasing card ownership. Confirm what serialization is needed with the stock recorder, USB card reader, and sound-pad streams before enabling concurrent access.

## Playback, capture, and delivery

Use an audio-frame counter for loop length, wrap, clock, mute application, and queued passes. Keep audio and MIDI scheduling out of the UI task and filesystem operations out of the audio and MIDI timing paths. Start with a bounded, prebuffered worker and measure refill and write latency at the loop boundary and during sound-pad playback. Four 60-second stereo float parts at 48 kHz would take about 92 MB of audio data. Playing all four and recording one stereo overdub would move about 1.9 MB/s of payload before filesystem overhead. A previous emulator measurement showed about 160 KB of free stock heap, and the mapped SDRAM addresses do not establish a safe extra allocation. Set buffer and loop limits from measured throughput, stalls, and heap headroom. [Recorder patch’s heap measurements](../../midi-recorder/docs/development.md#heap) · [L6max memory map](../../../docs/emulator/storage.md)

For overdubs, leave the earlier layer media available and stage a new version. For an early keep, preserve the prior audio outside the captured interval and use silence for an empty layer. **Play/Stop** during the overdub discards the staged version. Publish a completed version at a loop boundary once it is ready to play, and bound the number of staged versions so slow media cannot accumulate unfinished work. Keep old and new media references for one undo/redo and apply the change without rewinding transport. On MIDI stop, mute, undo, wrap, or media failure, release the notes owned by that Looper layer so the output does not leave notes hanging.

1. **Read-only mono audio.** Identify a pre-fader capture point and a return path that avoids recording the Looper’s own output. Verify directory listing, name rendering, format validation, SD ownership, and repeat-accurate playback of a generated project. The current [filesystem API](../../api/firmware/l6max/fs.rs) already exposes file operations and enumeration. Verify directory creation, durability, and cleanup separately against 1.10 before binding them.
2. **Record and reopen.** Capture a first live audio take, save it on stop, and reopen it in a fresh emulator with the same disposable card. Check sample count, audio across the repeat, and recovery from interrupted saves, short writes, missing or changed cards, and full media. Include a stock recorder project on the card and check that it still loads and its contents are intact.
3. **Qualify the engine.** The emulator cases cover mixed audio and MIDI, overdubs, mute, note cleanup and reopening. Qualify buffer headroom and SD behavior on hardware before setting production limits.

### MIDI integration

The input boundaries are the DIN receive task’s completed-message hook and the host’s forwarding into the MIDI OUT queue on USB cable 0. The USB hook excludes the Looper sender by task handle. The stock USB sender drains the same queue that Looper playback would use, so capturing DIN at the USB endpoint would also capture Looper’s own output. The [DIN mixer control patch](../../din-mixer-control/docs/development.md#hook) documents the parser and factory check. Looper hooks immediately after that check to leave the DIN mixer control hook available. The [MIDI recorder notes](../../midi-recorder/docs/development.md#capture) document the USB input call and channel-message decoding.

Each MIDI pass is a single-track Standard MIDI File at 24,000 ticks per quarter note and 120 BPM, so one tick represents one audio frame. The manifest stores routing. A task separate from AudioProcess and the filesystem worker sends messages on the configured USB cable or DIN queue. At a block boundary, AudioProcess supplies the frame position and any repeat, mute or media change. The sender tracks notes by part and output port, channel and pitch so it can release a muted or replaced part’s notes while preserving other Looper parts on the same output.
