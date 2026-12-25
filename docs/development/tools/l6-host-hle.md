# l6-host-hle

[Tool index](../tools.md)

`l6-host-hle` is a high-level emulator of the L6max. It runs patch code,
compiled to `wasm32`, against this repository's own models of the firmware
services and the device around them. The host engine starts it in place of
the MAIN and panel QEMU processes. It serves the same input channels, display
slots, QMP sockets, USB link and MIDI jacks, so scenarios, fragments and
`l6ctl` run unchanged and report results in the same form.

The HLE models L6max MAIN 1.10 only. L6 cases need QEMU.

## Running scenarios

Build the release binary, then pass it to `l6test` as the machine:

```sh
cargo build --release -p l6-host-hle
cargo l6test run --suite stack --model l6max --no-record \
  --qemu target/release/l6-host-hle
```

The engine starts the HLE when the `--qemu` executable's file name begins
with `l6-host-hle`. The driver still reads the local firmware packages from
`config.toml` for its fixtures. The HLE reads the stock MAIN image to check
its declared facts against it and to draw frames with the fonts and bitmaps
`l6fw` extracts.

- Pass `--no-record`. The [baseline](../testing.md#the-baseline) does not yet
  tell HLE results from QEMU results.
- Do not rebuild the binary while a run uses it. The run records the
  binary's hash, so every case started after a rebuild is BLOCKED.
- Read `results.json` as for QEMU runs. A step the HLE does not model fails
  with an `Unsupported` error naming the service. It never passes.

## Commands

The engine runs both commands for each case. Use `--help` for the options.

| Command | Does |
| --- | --- |
| `l6-host-hle build --build-dir DIR` | Builds a selection's `wasm32` twins: `firmware/` for the firmware units, with `--loader` the Patch loader first, and one `card-N/` per card module. `--patch`, `--card-patch`, `--effect`, `--hosted-patch` and `--firmware-effect` name the selection as `l6patch` does. |
| `l6-host-hle machine` | Serves the machine interfaces on descriptors it inherits. `--build-dir` loads a build, `--sd` and `--state-dir` give the card and persistent state, `--firmware` the stock MAIN image. Without `--firmware` it lays out the stock state from `firmware-api` alone. |

`cargo l6patch hle` builds the same twins for other uses; see
[host emulator builds](l6patch.md#host-emulator-builds).

The machine's guest clock runs at `--speed` guest milliseconds per wall
millisecond, 1 by default. Scenarios observe guest-time windows in wall time,
as on QEMU, which runs in real time.

## How it works

### Patches run as themselves

Each patch builds from its own source for `wasm32-unknown-unknown`, with
`cfg(l6_hle)`. Pointers stay 32 bits wide, so the patch's firmware addresses
keep working. The shared API macros in `patches/api/rust/mod.rs` expand
differently for this target:

| API item | Device build | HLE build |
| --- | --- | --- |
| `firmware_functions!` | a call to the stock address | an import from module `l6`, served by a model |
| `firmware_variables!` | a volatile access at the address | the same access, in the shared memory |
| hook attributes | hook metadata and trampolines | exports the HLE runs at the hooked call |
| `call_original!` | the continuation, past every entry hook | the stock model, past every entry hook |

The Patch loader runs as itself too. It loads the card's modules from the
card image and links them as on the device.

### One guest address space

Every payload imports one wasm linear memory, the guest address space. With
firmware, the stock image and its RAM regions sit at their real addresses.
Each unit's data and stack link in a slot at the top of SDRAM, past the
firmware's own use of it: firmware units from `0x8384_0000` in 128 KiB slots,
card modules from `0x83C0_0000` in 1 MiB slots. Host tools read a twin's
pointers there as they read a device build's. The build refuses a twin that
outgrows its slot.

The HLE keeps its own state below `0x0100_0000`, which no firmware or payload
address reaches: the hook frames' scratch area from `0x0080_0000`, the
payloads' `static_buffers!` workspaces from `0x0081_0000`, stock records
without a firmware image from `0x0090_0000`, and the tasks' stacks from
`0x00A0_0000`.

Allocations come from the FreeRTOS heap_4 arena at its declared addresses,
with the firmware's block rule, so pointers and free counts match the device.
Payload tasks that block are unwound and resumed with Binaryen's asyncify
transform, on one cooperative scheduler.

### Stock behavior is our own code

Every model in `src/services/` and the device modules beside it is written
from observable behavior: the declarations in `firmware-api`, the formats in
[`docs/firmware/`](../../firmware/README.md), and what the stock firmware does
in QEMU (frames, memory, MIDI, USB, card files). No model is ported from
firmware code.

- A new address, layout, timing or text is declared once in
  `patches/api/firmware/l6max/`, with the evidence for it, and used by name.
- A behavior that has not been observed stays unmodeled and fails as
  `Unsupported`.
- The repository holds no firmware bytes. Fonts and bitmaps come from the
  local image through `l6fw`.

The display is kept as a scene: which backgrounds, widgets, texts and bitmaps
each layer shows. With firmware, the HLE rasterizes it into the frame
`expect-display-image` compares.

## What an HLE pass shows

| An HLE pass shows | It does not show |
| --- | --- |
| The patch's logic is correct against the modeled firmware. | That hooks sit at the right places in the real image. |
| Shared infrastructure works for that combination of patches. | That the stock firmware calls a hook when the model does. |
| Heap use and identity records match the modeled firmware. | ARM code generation, alignment or stack depth. |
| Screens, MIDI, USB and card output match the models. | Timing, DMA and interrupt behavior beyond what the models declare. |

Report HLE results apart from QEMU results. An HLE pass does not qualify a
change on QEMU.

## Limits

- Cases that stop MAIN in the ARM debugger are BLOCKED on the HLE, which runs
  no ARM code. These are the knob-dialog preflight, audio callback,
  recorder, tap handler and channel signal probes, which check machine code
  and registers inside stock functions; `Scenario::needs_arm_debugger` lists
  them. A campaign with such a member is BLOCKED before any member runs.
  They keep their full checks on QEMU.
- `l6test` needs the firmware packages, and reference images compare pixels,
  so a run without firmware is not available yet.
- The HLE draws no startup screen. Without a card it shows the home screen
  when the card check gives up. Factory mode's screens are not drawn, and its
  controls are ignored.
- The SD card's busy overlay (mode 1) is drawn as mode 0.
- The SIGNAL lamps follow the input peak measured from tone inputs: their
  steps are within 1 dB of QEMU's and their changes within a tick. Other
  waveforms and input types are not observed.
- The USB audio interface mode is not kept across a restart.
- Whether the mode keys announce their change over MIDI, and how the device
  refuses a clock rate it does not list, are not observed.
- The multitrack capture lanes are assumed to follow the input channels, then
  the master.
