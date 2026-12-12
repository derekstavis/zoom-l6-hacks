# Audio sample rate — development notes

[User guide](../README.md)

A firmware-compiled patch for L6 MAIN 1.20 and L6max MAIN 1.10.
It cannot load from SD because it changes audio initialization. In **Exclusive 44.1 kHz** mode it selects the stock
44.1 kHz audio PLL at boot and exposes only 44.1 kHz over USB. The mixer
and USB use stock handoffs with no added real-time sample-rate converter.
This is an alternative to the host-selectable USB patch, not a companion
to install with it.

New SD recordings use 44.1 kHz float WAVs. The recorder plays native
tracks and skips tracks at other rates. Sound pads assign and play
supported 44.1 kHz WAVs without rewriting or resampling the file. Use a
separate card or copies of your media while testing. The fixed-rate
profile does not migrate existing 48 kHz projects or convert non-native
pad files. Convert pad samples to 44.1 kHz before assigning them, or
use the host-selectable patch if you need stock SD media compatibility.

The recorder, pads and USB paths have emulator coverage. That does not
verify physical analog I/O, USB bus behavior on real hosts, or Akai MPC
compatibility.

## Configurable 44.1 / 48 kHz

On L6max, choose **Configurable 44.1 / 48 kHz** when patching firmware
in the website or emulator. Only that build includes the settings and menu
loaders. Open **Menu → System → Sample Rate** to choose a rate. **Yes** on
the restart prompt saves and requests stock shutdown. **No** saves for the
next restart without interrupting the current audio rate. **Menu** cancels
without saving. Without a valid preference it starts at the stock 48 kHz.
At 44.1 kHz, 48 kHz recordings and pad files won't play. At 48 kHz,
stock media rules apply, including conversion of supported pad files
when assigned.

## USB only 44.1 kHz

On L6 and L6max, choose **USB only 44.1 kHz** to keep the mixer,
recorder, and pads at stock 48 kHz. The USB interface advertises both
44.1 and 48 kHz, boots at 48 kHz, and accepts rate changes from the
host while the streaming alternate settings are idle. The 48 kHz USB
path uses the original mixer handoffs. At 44.1 kHz, a 56-tap band-limited
converter resamples both directions at the exact 147:160 ratio. The
coefficient tables and histories are allocated once from the firmware
heap. If allocation fails, the interface stays at stock 48 kHz.

This is the most CPU- and memory-intensive mode. USB clock selection,
resampling quality, and timing still need qualification on physical
hardware, including MPC hosts. Only this mode compiles in the converter
and its coefficient data. It neither needs nor includes the menu and
configuration loaders.

The older [duplex probe](../tests/usb-duplex.py) checks clock changes, USB
packet counts, and pitch in both directions. It requires the diagnostic
tooling from the original `feature/usb-audio-sample-rate` branch. Use the
declarative `l6test` cases below for waveform-level regression coverage.

## Audio regression coverage

- **USB negotiation and streaming.** The cases query the guest's UAC2
  clock, select 44.1 and 48 kHz where available, then send different left
  and right WAV chirps through the assigned mixer input and back over USB.
  They compare the actual returned waveform and check packet cadence.
  The stock control excludes the input from the mix and requires the
  USB return to go silent. The patch cases exercise stereo PCM, stereo
  float where supported, and the master pair of the L6 multitrack float
  alternate. The menu-selectable mode streams after an actual restart.
- **Recorder and pads.** Both models record and play native WAVs, reject
  existing recordings at the wrong rate, and play native pads. Both models
  also record directly to an empty sound pad at stock 48 kHz and fixed
  44.1 kHz. The test checks the saved WAV and compares the complete take
  with pad playback after silencing the input. The configurable recorder switches back to 48 kHz and reopens the same
  recording. L6max Quick Bounce and Real Time Bounce preserve both source
  tones in the resulting WAV. Quick Bounce also preserves its full frame
  count. A separate overdub checks the bounced mix in the monitor while
  the new track is recorded. The USB-only recorder test keeps writing a
  48 kHz take while USB streams at 44.1 kHz. The case checks that the
  recorder stays active through the burst, closes the USB alternates,
  then stops the recorder and validates the finalized take.
- **Delivery and filter checks.** The managed updater installs the
  browser-built fixed patch on both models, verifies the installed image,
  and reboots into the 44.1 kHz clock. CI checks the converter's exact
  phase banks, independent lanes, and rejection near Nyquist.

Long real-host sessions, USB clock drift on physical devices, complete
multitrack lane and routing coverage, effects time calibration, and
physical Akai MPC compatibility are outside this emulator evidence.

## Build and check

Use an unpacked L6 1.20 or L6max 1.10 update and an empty destination path.
The legacy `--patch rate-select` spelling is an alias for
`--patch rate-44k1hz+selectable-native`.

```sh
cargo l6patch firmware "$stock" "$output" --patch rate-44k1hz
# Alternatively, on L6max only (use another empty output path)
cargo l6patch firmware "$stock" "$output" --patch rate-44k1hz+selectable-native
# Alternatively, on either model (use another empty output path)
cargo l6patch firmware "$stock" "$output" --patch rate-44k1hz+usb-host
cargo l6test run --case 'rate-44k1hz-*,rate-select-*,usb-audio-sample-rate' --model all --backend headless
```

QEMU's direct MAIN boot uses the nominal SAI route with a 32× divide
from the programmed PLL in the stock MAIN PLL mode. This is an
emulator clock model, not a physical clock measurement.

## Patch structure

- [Package metadata](../package.toml) registers the built-in patch for native
  firmware builds, the website patcher, and the emulator's Audio category.
  It is not an SD module.
- [Clock and USB](../src/clock.rs) asks stock MAIN to use its 44.1 kHz PLL
  preset and sets the UAC2 clock source and application to 44.1 kHz.
  Stock mixer and USB streaming handoffs stay in place.
- [Recorder and pads](../src/media.rs) drives the WAV writer and reader at
  44.1 kHz. It rejects mismatched media at the recorder scan and pad
  assignment checks, and passes native pad files through unchanged.
  Its per-model hook catalog guards the original bytes at each site.
- [Linker layout](../linker/link.ld) rejects writable payload state. The
  fixed mode adds no resampler tables or runtime heap allocation. The
  selectable build adds a small boot latch and a heap-backed dialog.
- [USB-only mode](../src/usb_host/mod.rs) hooks USB initialization and the
  capture and playback handoffs. Its FIR state lives in the firmware heap.
- [Emulator cases](../tests/emulator/cases/) cover boot and USB clock state,
  recording and playback, and pad assignment and playback.

## Stock MAIN functions

These names describe stock functions, not functions added to the original
firmware by the patch. The per-model API files are the canonical address
declarations for the maintained MAIN revision of each model.

| Firmware API name | Scope | What the patch uses it for |
| --- | --- | --- |
| `native_audio_clock_select` | Both | Selects Zoom's existing audio PLL preset before the mixer streams. |
| `usb_start_initializer` | Both | Sets the fixed UAC2 clock range, current rate, and stream rate before enumeration. The L6 entry was already named as an address and gained a typed binding. |
| `rec_file_rate` | Both | Changes the recorder rate getter used for WAV headers and time calculations. |
| `rec_scan_audio_track_files` | Both | Skips non-native WAV tracks during normal recorder playback. L6max already had this binding. |
| `rec_set_source_format` | L6max only | Sets the recorder source rate without changing its frame-block size. |
| `pad_mixer_rate` | Both | Changes the mixer-rate getter used by the pad and internal stream paths. |
| `pad_validate_wave` | Both | Keeps the stock format checks and accepts 44.1 kHz without dispatching file conversion. |
| `pad_open_wave` | Both | Checks for 44.1 kHz when opening an assigned PCM or float WAV. |

The shared model catalogs contain the guarded function-entry windows for
all three rate profiles. The patch's call-site and offset registrations
still select the exact instruction locations they use.

[L6 clock](../../api/firmware/l6/mixer.rs) · [L6 USB](../../api/firmware/l6/usb.rs) ·
[L6 recorder/pads](../../api/firmware/l6/rec.rs) ·
[L6max clock](../../api/firmware/l6max/mixer.rs) · [L6max USB](../../api/firmware/l6max/usb.rs) ·
[L6max recorder/pads](../../api/firmware/l6max/rec.rs)
