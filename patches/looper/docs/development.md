# Developing the Looper

The prototype targets L6max MAIN 1.10. It is a local, experimental firmware patch. The default UI preview advances a simulated transport using the stock scheduler clock. The first phrase sets the length, clamped to 250 ms–60 s for the preview. It allocates no audio buffers, creates no files, and changes no MIDI routes.

See the [SD project design](projects-design.md) for the card format, project menu, and engine design.

## Build and start the emulator

Run these commands from the repository root. Supply a local unpacked L6max 1.10 package and a pinned, executable QEMU build. Use a new directory for each run.

```sh
session=$(mktemp -d /tmp/l6-looper.XXXXXX)
cargo l6patch firmware "$STOCK_DIR" "$session/firmware" --patch looper
cargo run --offline --locked -p l6nor -- apply \
  --firmware "$session/firmware" \
  --spec tests/emulator/fixtures/states/l6max-setup-complete.toml "$session/state"
cargo run --offline --locked -p l6max-host -- \
  --model l6max --firmware-dir "$session/firmware" --state-dir "$session/state" \
  --no-sd --qemu "$L6_QEMU" --logs "$session/logs" \
  --control-socket "$session/control.sock"
```

Supply the same session directory in a second shell. The first Menu press may dismiss the stock No SD Card message at startup. Press again if the recorder home remains visible.

```sh
cargo l6ctl --socket "$session/control.sock" button recorder-function-1
cargo l6ctl --socket "$session/control.sock" menu main
cargo l6ctl --socket "$session/control.sock" button recorder-function-2
cargo l6ctl --socket "$session/control.sock" button recorder-function-4
cargo l6ctl --socket "$session/control.sock" button rec-record
cargo l6ctl --socket "$session/control.sock" recorder-state
cargo l6ctl --socket "$session/control.sock" symbol-read gui_display_framebuffer 1024
```

`recorder-state` reports the active window and whether stock notification and busy overlays are active. The framebuffer is a diagnostic read of SSD1306 page bytes. Pixel `(x, y)` is byte `((63-y)/8)*128+x` with bit `(63-y)%8`. A read during publication may span two frames. For stable pixel assertions and images, the suite uses completed emulator OLED frames.

## Firmware integration

- **Window and navigation.** Menu-loader exposes **Menu → Looper**. The action pushes a 28-byte stock-format window record with seven native button callbacks. Up and Down arm the previous or next part in the performance screen. The transport saves a separate part index when Record starts or queues a pass. Scene A–D toggle playback of the corresponding recorded part on the performance screen and are consumed in settings. Sound pads and mixer controls keep their stock handling. Entry checks that recorder commands and sound-pad sampling are idle and that SD transfer is inactive. The exit action pushes the stock recorder home window.
- **Time and task ownership.** The stock recorder’s periodic UI timer slot 3 forwards a private refresh event to the stock UI queue while Looper owns the recorder controls. DisplayCycle2 remains available to stock animations and notifications. A guarded entry hook consumes the refresh and the four Scene shortcuts. A Scene press claimed by Looper also owns its hold and release events across window transitions. The hook also handles Back from the Looper settings root and Play/Stop while settings are open. The window callbacks, input events and draw calls run on the UI task. The original stock button path retains event normalization, hold/release behavior and notification priority. A recorder-button press can dismiss a stock notification before Looper receives another press.
- **Settings and confirmation.** A MENU tap opens the Looper settings list on release. The UI refresh opens Setup for the armed part after MENU has been held for 600 ms of guest time. The stock menu controller handles lists, scrolling, radio marks and nested Back. Looper supplies its own nodes and action callbacks, and temporarily borrows the recorder-menu navigation stack. Clear and Exit present stock choice lists. The patch restores the saved stock navigation context when returning to the performance screen or recorder.
- **Display.** Native bitmap commands and the stock glyph renderer draw the Looper. The top transport strip uses 7 × 7 Play, Record and Stop bitmaps and a stock-font clock. The clock uses guest time and shares its loop position with the progress bar. The one-pixel column dividers use one column of stock bitmap 23. Each part has independent rows for playback state, recording state and pending playback changes. The affected part’s recording row shows an outlined UNDO or REDO for one second of guest time. Global notices appear beside the transport icon for one second of guest time and the progress bar shrinks beneath them. A private localized text resource and a borrowed widget slot let the patch draw short, bounded UTF-16 strings. Both pointer-table entries are restored after each synchronous draw. The scene clears layers 2–4 while keeping the stock notification and busy layers above it. Exiting clears the scene and unregisters the periodic callback.
- **Lamps.** The firmware's Record GPIO and Play/Stop lamp helpers show the Looper transport. Exiting turns both indicators off before the stock window resumes control. BOUNCE is unavailable in Looper mode.
- **State.** The window descriptor and preview state are stored in writable MAIN image data and initialized at boot. They persist in RAM when leaving the mode and clear at power-off. The UI preview uses only this static storage.

The companion research repository documents [the stock window and input ABI](https://github.com/derekstavis/zoom-l6max-research/blob/main/docs/firmware/gui/windows-and-input.md) and [the bitmap and widget formats](https://github.com/derekstavis/zoom-l6max-research/blob/main/docs/firmware/gui/drawing.md). The [shared firmware API](../../api/firmware/l6max/gui.rs) owns the revision-specific addresses.

## SD playback

Build the optional audio feature from the same stock package and boot with a writable FAT SD image in place of `--no-sd`.

```sh
cargo l6patch firmware "$STOCK_DIR" "$session/firmware" --patch looper+sd-playback
```

Use `--sd-image "$SD_IMAGE"` with the emulator. The [manual](../README.md#record-and-reopen-a-take-on-microsd) gives the controls. During playback, the storage worker validates and preloads the WAV. The guarded post-AINR hook mixes ready samples into the live output and advances the source clock. Stop invalidates playback immediately. The worker then closes the files and withdraws the shared ring pointers.

During capture, the ring runs in the opposite direction. The guarded mixer-entry hook copies and normalizes the selected channel’s pre-fader plane or stereo pair before calling the original mixer. The worker creates the project directories through the stock filesystem, writes complete blocks, then finalizes and closes the WAV before publishing a checksummed generation to the inactive manifest slot. A missing or structurally invalid current take can fall back to the previous valid generation. An I/O error aborts the load. An overrun or failed write leaves the new generation unpublished. A card-change event invalidates the current request and loaded project. The worker acknowledges queued cancellations and checks the originating request and card epoch at filesystem write boundaries. Power-cut durability and physical card timing need hardware validation. The worker scans manifest headers for the project picker and validates the selected project before opening it. The UI owns the picker nodes and lends their private text resources to the native renderer for the life of the menu. The worker stages each overdub as a new WAV and publishes the changed playback lane at a repeat. Undo and redo exchange that lane’s media revision on the same clock. The [SD project design](projects-design.md) documents the manifest and broader project workflow.

### Fixed media workspace

The firmware builder extends the stock high-SDRAM scatter-load zero-fill row by 128 KiB for `looper+sd-playback`. It verifies the entire stock descriptor before changing the length. The workspace runs from `0x83be4000` up to `0x83c04000`, immediately after the recorder capture lanes. The patch report records the modification under the Looper entry. The UI preview skips this edit. Physical SDRAM backing, address aliases, and DMA need hardware validation. [Stock MAIN RAM map](https://github.com/derekstavis/zoom-l6max-research/blob/main/docs/firmware/main-ram-map.md#l6max-110)

- The first 36 KiB hold capture scratch shared by the first take and overdubs. A stereo overdub uses a 4,096-frame PCM ring and 512 frames of SD write staging. A MIDI take reuses this scratch for its 1,024-event capture table.
- Playback PCM grows upward from the end of capture scratch. Each configured audio part has room for 4,096 frames when the project uses up to four sample lanes, and 2,048 otherwise. The total is at most 64 KiB. An empty part publishes its ring after zeroing it on the first overdub.
- MIDI clip tables grow downward from the end in 8 KiB slots. A playback session reserves capacity for its configured MIDI parts plus one replacement. The sender releases the previous clip before the corresponding edit completes. Two stereo and two MIDI parts use at most 124 KiB including the reserved capture scratch and a replacement slot. Four MIDI parts need 76 KiB including that scratch and a replacement.

The workspace stays reserved until reset. Stop and Exit withdraw the pointers and release clip slots after the consumers finish, so the next request can reuse the same addresses. FreeRTOS still provides the lazily created storage and MIDI tasks and their semaphores. Both workers stay available until reset. The storage task uses an 8 KiB stack for filesystem calls.

When firmware includes the Patch loader, all resident payloads share its 64 KiB MAIN window. The live Looper payload uses about 45 KiB of that window. Large combinations can exceed that limit and the firmware builder rejects them. The 128 KiB workspace is in SDRAM and uses a separate address range.

### MIDI capture and playback

The DIN receive hook sees completed channel messages. The USB hook captures host messages sent to the stock DIN queue on route 0 and excludes the Looper sender task. Both use the audio frame counter. The DIN task runs at priority 27 and the USB cable 0 receive task at priority 13, above the SD worker at priority 12. The capture hooks do no blocking work while reading the capture buffer. The SD worker writes single-track SMF clips and loads their bounded event tables before playing. A separate FreeRTOS task sends the notes through the stock MIDI queues. It releases notes and sustain at repeats and on Stop. A stop or card change wakes the MIDI sender directly so release can start while the worker is still unwinding its file operations. Coordinated playback changes take effect at the same repeat as the audio lanes.


### Performance counters

In an emulator session, use the payload ELF and `l6ctl memory-read` to sample the Looper's counters as little-endian 32-bit values. `PLAYBACK_MIN_FILL` and `PLAYBACK_UNDERRUNS` track buffered frames and missing 64-frame blocks for the current play request. `CAPTURE_OVERRUNS` counts capture buffer overloads. `STORAGE_MAX_TICKS` tracks the longest timed refill read, PCM write, manifest write, or timed file close since boot. `MIX_MAX_TICKS` measures the Looper return mixer for the current play request in stock scheduler ticks. A tick sample is too coarse to qualify the 1.33 ms AudioProcess deadline. Use `l6ctl heap-counters` and `l6ctl rtos tasks` for allocator and task stack samples. See the [resource sampling commands](../../../docs/development/testing.md#patch-resource-checks).

The worker refills PCM before attempting overdub I/O. A missed refill leaves the live mixer running and holds the loop frame counter so Looper MIDI and audio resume together. The counters help identify that condition. Use physical cards and on-device timing to establish sustainable latency under four stereo playback streams plus one stereo overdub.

## Validate

```sh
cargo l6test list --case looper-ui,looper-sd-playback,looper-record-reopen,looper-projects,looper-audio-parts,looper-stereo,looper-midi,looper-audio-midi
cargo l6test run --case looper-ui,looper-sd-playback,looper-record-reopen,looper-projects,looper-audio-parts,looper-stereo,looper-midi,looper-audio-midi --model l6max --backend headless
```

The UI case builds the unpublished patch with l6patch against the configured stock package. It compares real OLED output for entry, simulated recording, stop, undo, setup and exit. Holding MENU opens Setup D, and Back returns to the settings list with Setup D selected. The case checks that the active first take and a queued overdub keep their destinations while another part is armed, that Scene gestures stay inside Looper, and that mute survives keeping or discarding a pass. It also checks undo and clear on Part D against the four-column display. The [manual](../README.md) includes additional captures from a live control-socket session.

The SD playback case supplies a checked-in mono fixture and attempts to clear DEMO before loading it. It then checks that playback recovers the older take at its expected digital level when the latest manifest points to a truncated WAV. It also verifies the stopped display and silence. The live-take case starts with a blank card, records a prepared input, restarts the guest, and checks the saved audio at the mixer output while the input is stopped. The project case opens a named take, records a different signal into a new project, then switches back to the first take.

The two-part audio case measures both parts at the mixer output, checks undo and redo while playing, and restarts the guest to check that a saved mute still applies to Part B. It then overdubs Part B again and checks the level before and after undo.

The stereo case measures different left and right levels through capture, overdub and a fresh boot from the same card.

The MIDI case checks held-note release, quantized mute, and reopening the same project. The mixed case checks the audio output alongside a MIDI pass, an overdub, undo and redo, and playback after restart.
