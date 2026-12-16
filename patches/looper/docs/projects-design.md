# Looper projects on microSD

Design proposal for L6max MAIN 1.10. The current Looper provides a UI preview and an opt-in SD build that records and reopens one mono take per project. The first implementation should let someone select a saved loop, play it, record a new first take, and reopen that take after power-off. Audio and MIDI still originate from live capture in the Looper workflow.

The [stock audio analysis](stock-audio-design.md) tracks the recorder and bounce internals, the reuse boundaries, and the probes behind the audio hooks. The [probe results](audio-probe-results.md) record what the emulator has verified.

## What the recorder does

The stock recorder groups media and settings in a timestamped folder under `RECORDER/`. It writes mono and stereo WAV tracks and can also write a stereo master. The numbered file suffix identifies the take within the project. Its **Project** menu provides **Create Empty**, **Select**, and maintenance actions such as rename, copy, protect, and delete. Its home-screen arrows also browse projects. [Zoom L6max project layout](https://zoomcorp.com/documents/3789/E_L6max.pdf#page=97) · [Project selection](https://zoomcorp.com/documents/3789/E_L6max.pdf#page=101)

The observed 1.10 firmware writes a 3,388-byte `L6MAXPRJDATA.prj` and 48 kHz float WAVs with an extra `PAD ` chunk. The manual’s diagram shows a different settings filename. The captured files and fixture generator agree on the 1.10 name and layout. The settings contain mixer data, including track levels. The existing emulator case loads a generated recorder project at boot and checks audio playback. [Recorder project research](https://github.com/derekstavis/zoom-l6max-research/blob/main/docs/firmware/model-subsystems.md#recorder-project-files) · [SD fixture generator](../../../tools/sd-image/src/spec.rs) · [Playback case](../../../tests/emulator/cases/audio/l6max-recorder-playback.toml)

The firmware separates recorder commands from streaming. `RecPlayCtl` runs queued commands, and the streaming tasks handle file access, preload, and record/play updates. The MIDI recorder patch separately demonstrates that a low-priority patch task can write sidecar MIDI files through the firmware filesystem while the recorder is active. Its observed behavior establishes task-context filesystem access. Looper still needs its own real-time and card-latency measurements. [Recorder runtime state](https://github.com/derekstavis/zoom-l6max-research/blob/main/docs/firmware/recorder-runtime-state.md#control-blocks) · [MIDI recorder implementation notes](../../midi-recorder/docs/development.md)

## Project workflow

The stock wildcard search returned both folders and regular files for `A:\LOOPER\*` with the directory mask. The emulator probe returned short filenames at search-record offset `0x12` and long filenames at `0x2c`, including a timestamped folder and a name containing a space. The project picker can skip dot entries and validate each candidate's manifest before displaying it. [Filesystem bindings](../../api/firmware/l6max/fs.rs)


- Tap **MENU → Project → Select Project** while stopped. The storage worker checks each candidate's manifest and media before returning a page. The native menu scrolls through up to eight names per page plus navigation rows. **Confirm** loads the project stopped at frame zero, and **Play/Stop** starts playback.
- **Project → Create Empty** clears the in-memory session. The first recording creates its folder as `YYMMDD_HHMMSS` using the stock RTC. The worker chooses a suffix for collisions, or a numbered name if the clock is unset. A later increment will add **Save** for project settings and recovery actions for unsaved edits.
- Save completed passes, mute choices, and part settings automatically when stopping. **Save** commits changes made while stopped, retries a failed save, and reports success. If the performer exits, switches, or creates a project before saving succeeds, offer **Save & Continue**, **Discard**, and **Cancel**, with **Cancel** selected initially. Keep the active project visible and usable if selecting another fails.
- Keep Up/Down for arming and hold MENU for the armed layer’s Setup. Project browsing, save feedback, and error prompts use the existing native menu and notification patterns, leaving the four-column performance screen available for the transport and layers.

## On-card layout

Each folder uses the two manifest filenames below and generation-specific WAVs. The 24-byte `L6LOOP01` manifest records one mono slot, the generation, frame count, capture source, and a CRC32. This version keeps prior WAVs on the card. The planned multi-part schema and media reclamation appear below.

Use the recorder’s folder-per-project convention under a sibling directory on the same card. Stock recorder software can continue to manage `RECORDER/` independently. Looper owns a separate manifest because its loop length, part routing, and MIDI data need a different schema from the recorder’s mixer settings. This example contains audio on A and MIDI on D.

```text
LOOPER/261215_142530/
  LOOP0.L6P
  LOOP1.L6P
  A0000001.WAV
  D0000002.MID
```

- A small versioned manifest stores the generation, project sample rate and exact loop length in frames. Each of the four part slots stores media type and filename, source and channel layout, return level, MIDI routing, and mute state. Stopped/playing state, cursor, armed selection, pending commands, and the single undo/redo operation are session state. Loading starts stopped at frame zero. Use a fixed-width, explicitly encoded format validated independently of Rust’s in-memory layout.
- Use ordinary IEEE float WAV for audio and Standard MIDI Files for MIDI. Audio parts can be mono or stereo. Resolve channel count from the verified capture tap and record it per part. In v1, load at the project’s native sample rate and reject a project that would require resampling. Schedule MIDI on the frame clock and use the SMF End of Track position to retain trailing silence. The MIDI recorder already demonstrates a one-tick-per-sample SMF encoding at the supported rates.
- The worker writes changed media to fresh filenames and checks close and sync before updating the inactive manifest slot. Each slot includes a generation and a checksum. On reopen, select the highest valid generation whose referenced media pass length and format checks. A corrupt or incomplete new generation falls back to the prior one. If both fail, show a project error and keep the current session. Keep media referenced by either valid manifest or the active session’s undo/redo state. Reclaim only unreferenced files after the new generation is committed. Interrupted performance can lose work since the last completed save. The firmware’s actual flush semantics and power-cut behavior need verification before promising recovery guarantees.
- Check media bounds and reject invalid part IDs, unsafe paths, incompatible versions or rates, truncated data, and out-of-range MIDI events. Keep card-absent, full-card, invalid-card, and USB card-reader paths explicit. Treat card removal and remount as a new media session so a late completion can never publish a save to a different card. Close handles before releasing card ownership. Confirm what serialization is needed with the stock recorder, USB card reader, and sound-pad streams before enabling concurrent access.

## Playback, capture, and delivery

Use an audio-frame counter for loop length, wrap, clock, mute application, and queued passes. Keep audio and MIDI scheduling out of the UI task and filesystem operations out of the audio and MIDI timing paths. Start with a bounded, prebuffered worker and measure refill and write latency at the loop boundary and during sound-pad playback. Four 60-second stereo float parts at 48 kHz would take about 92 MB of audio data. Playing all four and recording one stereo overdub would move about 1.9 MB/s of payload before filesystem overhead. A previous emulator measurement showed about 160 KB of free stock heap, and the mapped SDRAM addresses do not establish a safe extra allocation. Set buffer and loop limits from measured throughput, stalls, and heap headroom. [Recorder patch’s heap measurements](../../midi-recorder/docs/development.md#heap) · [L6max memory map](../../../docs/emulator/storage.md)

For overdubs, leave the earlier layer media available and stage a new version. For an early keep, preserve the prior audio outside the captured interval and use silence for an empty layer. **Play/Stop** during the overdub discards the staged version. Publish a completed version at a loop boundary once it is ready to play, and bound the number of staged versions so slow media cannot accumulate unfinished work. Keep old and new media references for one undo/redo and apply the change without rewinding transport. On MIDI stop, mute, undo, wrap, or media failure, release the notes owned by that Looper layer so the output does not leave notes hanging.

1. **Read-only mono audio.** Identify a pre-fader capture point and a return path that avoids recording the Looper’s own output. Verify directory listing, name rendering, format validation, SD ownership, and repeat-accurate playback of a generated project. The current [filesystem API](../../api/firmware/l6max/fs.rs) already exposes file operations and enumeration. Verify directory creation, durability, and cleanup separately against 1.10 before binding them.
2. **Record and reopen.** Capture a first live audio take, save it on stop, and reopen it in a fresh emulator with the same disposable card. Check sample count, audio across the repeat, and recovery from interrupted saves, short writes, missing or changed cards, and full media. Include a stock recorder project on the card and check that it still loads and its contents are intact.
3. **Extend the engine.** Add stereo, queued passes, overdubs and undo/redo, then use the same project and frame clock for MIDI capture and playback. Add a mixed audio/MIDI fixture and check wrap, mute and note cleanup. Qualify buffer headroom and SD behavior on hardware before setting production limits.
