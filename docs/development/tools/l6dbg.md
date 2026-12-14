# `l6dbg`

`l6dbg` performs targeted observations in a disposable headless guest. A
successful diagnostic run means its requested observations were collected; it
does not mean the firmware passed a qualification suite.

## Recipe command

From the repository root, configure the stock packages in the local
[`config.toml`](../testing.md#local-configuration-and-case-files). Only the
selected model needs a package.

```sh
cargo l6dbg list
cargo l6dbg check startup-l6
cargo l6dbg run startup-l6
cargo l6dbg run heap-load-l6max --patch midi-sync
cargo l6dbg run menu-loader-l6max
```

`list` and `check` work without firmware or QEMU. `check` and `run` accept
a catalog name or a TOML file. Run options include `--config FILE`,
`--firmware-package FILE` or `--firmware-dir DIR`, `--qemu PATH`,
`--no-build`, `--trace-sd`, `--audio-input-dir DIR`, and repeatable
`--patch NAME`. The managed runner controls its input and capture settings.
It stages prepared audio files from an explicit audio directory into the
run. Omit `--qemu` to use the repository's QEMU and build it if needed.
`--no-build` requires an existing executable.

The run prints progress to stderr and writes the completed report to stdout.
It saves `recipe.toml`, `inputs.json`, `diagnostic.json`, and guest artifacts
in a new directory under `emulator/logs/`. Use `--logs NEW_DIR` to choose the
directory. The input manifest records the firmware, fixtures and executable
used, including staged firmware segment and audio-file hashes and the trace
source. A failed run keeps completed observations. Callers can inspect the
checkpointed report while the guest runs.

| Recipe | Observations |
| --- | --- |
| [L6 startup](../../../tools/l6dbg/example.toml) | Panel indicators and UART traffic on volatile stock firmware. L6 has six rings and no OLED. |
| [L6max USB modes](../../../tools/l6dbg/recipes/usb-modes-l6max.toml) | [Descriptors in each USB mode](../../emulator/usb.md#l6max-usb-modes) and the detaches during transitions. |
| Heap load on [L6](../../../tools/l6dbg/recipes/heap-load-l6.toml) or [L6max](../../../tools/l6dbg/recipes/heap-load-l6max.toml) | Allocator samples at idle, during recording, and during playback. The recipe supplies matching setup-complete state and a writable card. |
| [L6max menu-loader](../../../tools/l6dbg/recipes/menu-loader-l6max.toml) | OLED captures of the Patches list and the MIDI messages from Send MIDI State. The runner builds the firmware patches and hosted MIDI module. |

### Explicit engine options

The path-first command takes engine options directly. Supply the firmware,
state and card yourself. The recipe's managed fixture declarations apply
only to `run`.

```sh
cargo l6dbg tools/l6dbg/example.toml --no-auto-setup --volatile --no-sd \
  --qemu /path/to/qemu-system-arm --firmware-dir /path/to/unpacked-firmware \
  --logs /tmp/l6-diagnostic
```

Use a disposable state directory and card for this form. The engine can
modify them. A recipe that owns USB needs the native bridge left disabled.
GDB actions use an exclusive [host debugger session](l6ctl.md#scoped-main-debugger).
Managed runs provision the socket automatically.

## TOML recipe schema

Top-level fields:

| Field | Required | Meaning |
| --- | --- | --- |
| `version` | yes | Must be `1`. |
| `model` | yes | `"l6"` or `"l6max"`; must match selected firmware. |
| `main_sha256` | memory actions and firmware calls | Exact 64-digit hexadecimal digest of effective boot MAIN. |
| `state`, `card` | no | Repository-relative [state](l6nor.md#state-specs) and [card](../testing.md#local-configuration-and-case-files) specs for a managed run. The defaults are volatile state and no card. |
| `patches`, `sd_patches` | no | Firmware and hosted SD patch names for a managed run. Hosted patches need a card spec. |
| `wall_timeout_s` | no | Wall-time budget after guest startup, default `600`, valid range `1..3600`. Managed preparation and shutdown have separate bounds. |
| `step` | yes, repeated | Between 1 and 2,000 ordered `[[step]]` action blocks. |

Each `[[step]]` has one required `action`. The action value is kebab-case and
the action’s fields are strict; unknown fields fail parsing.

| `action` | Fields | Result |
| --- | --- | --- |
| `wait` | `guest_ms` | Wait for the requested guest time (`1..600000` ms). |
| `audio-input-transport` | `command`, optional `position_ms` | Play, pause, stop or seek prepared audio input; waits for the emulator's acknowledgement. `command` is `play`, `pause`, `stop`, or `seek`. A nonnegative `position_ms` is allowed only for seek. |
| `press` | `target` or `control`, optional `hold_ms` (default `50`) | Press GPIO target `0..53`, or the semantic control name scenarios use, such as `recorder.confirm`; hold is `1..60000` ms. |
| `button` | `target` or `control`, `pressed` | Hold (`true`) or release (`false`) the input across subsequent steps. A release requires an earlier hold in the same recipe; a hold may remain active until the guest exits. |
| `encoder` | `channel`, `steps` | One-based channel (L6 `1..6`, L6max `1..8`); signed steps `-1000..1000`, excluding zero. |
| `snapshot` | `name` | Save guest time, indicator rows/rings and sampled duty, the MAIN GPIO1–5 output latches, a compact display preview and the full display frame when available. |
| `trace` | `name`, `contains`, optional `limit` (default `100`) | Record matching lines from the last 2 MiB of `engine.trace`, or `sdhci.trace` with `--trace-sd`. `contains` takes 1–256 bytes and `limit` takes 1–1,000 lines. |
| `memory` | `name`, `address` or `symbol`, `length` | Read 1–4,096 bytes in MAIN SRAM or SDRAM with `main_sha256`. Symbol reads require the supported stock image for the recipe model. |
| `memory-write` | `name`, `address`, `bytes` | Write `1..256` bytes to guarded MAIN RAM (`0x80000000..0x82000000`), verify the readback, and report both values. Requires `main_sha256`. Path-first execution also requires `--gdb-socket`. |
| `heap` | `name` | Report the FreeRTOS heap's usable size, free bytes, lowest free bytes since boot, and allocation and free counts on L6 1.20 and L6max 1.10. Patched images work if they retain the guarded allocator routines. |
| `firmware-call` | `name`, `address`, `args`, optional `timeout_ms` (default `2000`) | Run a guarded MAIN Thumb call and record its stop result. Requires `main_sha256`. The path-first invocation also requires `--gdb-socket`. |
| `usb-descriptors` | `name`, optional `guest_timeout_ms` (default `60000`) | Wait for the firmware's USB controller, enumerate and configure the device, then read every referenced string plus the device qualifier, other-speed configuration and BOS descriptors. Saves `NAME-device.bin` and `NAME-config.bin` and reports every descriptor decoded, with the endpoint numbers used in each direction. Optional descriptors the device stalls are reported as errors. |
| `usb-control` | `name`, `setup` | Send an 8-byte setup request after `usb-descriptors`, with up to 16,384 bytes of IN data or no OUT data. Reports device stalls as observations. |
| `usb-midi` | `name`, optional `cable` (default `0`), `send` bytes, `listen_ms` (default `1000`) | Send MIDI bytes as USB MIDI packets on the configured MIDI OUT endpoint, then collect device-to-host messages for up to `listen_ms` guest milliseconds. A device detach, such as a firmware USB mode change, ends the window and reports `detached`. Needs an earlier `usb-descriptors` step. |

The transport controls prepared channel files in `L6_AUDIO_INPUT_DIR`, or in
the engine's default audio-input directory. `cargo l6ctl audio prepare SOURCE.wav
DIRECTORY CHANNEL` prepares a channel file; the transport does not create or
assign files. See
[audio input](../../emulator/audio.md#input) for the file and routing model.

Observation names must be unique and contain
only letters, digits, `_`, and `-`. Recipe output includes `diagnostic.json`,
per-observation artifacts, and raw QEMU logs in the new log directory.
If a recipe action fails, the report retains completed observations and the
error. Validation or startup errors can occur before the report is written.
`press`, `button`, and `encoder` each record an `input_ack` after their
guest-time observation window. It contains the channel, sequence, state, and
guest application time when available. Pending, rejected, and unknown
states are observations.
The `display_available` flag identifies a valid frame, including a retained one.
For an available display, `display_raw` names a 1,024-byte `.oled` file with
the same native 128×64 packed frame used by `PanelData`; it is null when no
display frame has been published. The existing `.txt` file remains a 64×32
preview, and a retained static frame is valid. Pixel `(x, y)` is bit
`(63 - y) % 8` of byte `((63 - y) / 8) * 128 + x`, for zero-based screen
coordinates. The raw file is a diagnostic observation, not a timing or
physical-display qualification.

For example, with Python and Pillow installed, convert a raw frame to a PNG:

```sh
python3 - /path/to/first.oled /tmp/first.png <<'PY'
from pathlib import Path
from PIL import Image
import sys

frame = Path(sys.argv[1]).read_bytes()
if len(frame) != 1024:
    raise ValueError("expected a 1,024-byte OLED frame")
image = Image.new("L", (128, 64))
for y in range(64):
    for x in range(128):
        bit = (frame[((63 - y) // 8) * 128 + x] >> ((63 - y) % 8)) & 1
        image.putpixel((x, y), 255 * bit)
image.save(sys.argv[2])
PY
```

The MAIN guard runs after engine firmware selection and patch preparation.
For persistent state, the installed application must match the selected
image. Numeric reads are limited to MAIN SRAM and SDRAM, and writes to
the bounded MAIN window in the table. Use disposable inputs for intrusive actions.

## Focused probes

The low-level probes write their own evidence. They default to volatile state,
no SD card, and a new directory under `emulator/logs/`. Pass `--state-dir`
or `--sd-image` when a workflow needs saved state or media. Pass `--logs` to
choose the output directory and use each probe's `--help` to see its modes.

```sh
cargo l6dbg input --help
cargo l6dbg midi --help
cargo l6dbg popup-trigger --firmware-dir /path/to/patched-l6max
```

`input` selects recorder, sound-pad, GPIO, and audio probes through its
`L6_*` environment variables. `midi` selects DIN/editor dispatch and forwarding
probes and requires macOS with CoreMIDI. For routine checks, see
[`l6test` case selection](l6test.md) and [`l6ctl` MIDI commands](l6ctl.md).
The [migration design](../l6dbg-migration.md#checked-in-content) maps these
legacy workflows to cases and identifies observations that need parity checks.

### Input probe options

The `input` probe accepts these environment variables:

| Variable | Purpose |
| --- | --- |
| `L6_MAIN_BUTTON_LED_TRACE=1` | Capture MAIN button and panel LED observations. |
| `L6_MAIN_GPIO_TRACE=1` | Include MAIN GPIO read observations. |
| `L6_MAIN_GPIO_OUTPUT_TRACE=1` | Capture MAIN GPIO output changes. |
| `L6_REQUIRE_PAD_FILES=1` | Require the configured pad WAVs to enumerate and be assigned. |
| `L6_PAD_LED_PROBE_ONLY=0..3` | Limit Editor playback to one zero-based pad. |
| `L6_PAD_LED_SKIP_PLAYBACK=1` | Skip Editor-driven playback. |
| `L6_PAD_GPIO_PROBE_ONLY=0..3`, `all`, or `none` | Select which sound-pad GPIO targets are exercised. |
| `L6_PAD_ASSIGNMENT_TIMEOUT_MS` | Assignment timeout in milliseconds, from 1 to 120000; default 30000. |
| `L6_SCREEN_SETTLE_MS`, `L6_BOOT_SETTLE_MS` | Adjust screen-capture and startup wait times. |

For a repeatable playback assertion without Editor or USB setup, use the
sound-pad scenario and a card spec's `[[sound_pad]]` in [l6test](l6test.md).

`popup-trigger` collects a focused L6max popup/callback observation and writes
`popup-trigger.json`. It accepts host engine options.
