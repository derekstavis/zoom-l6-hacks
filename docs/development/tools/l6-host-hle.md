# l6-host-hle

[Tool index](../tools.md)

`l6-host-hle` is a high-level emulator of the L6 and the L6max. It runs the
patches' ARM code, as the device runs it, against this repository's own
models of the firmware services and the device around them. The host engine
starts it in place of the MAIN and panel QEMU processes. It serves the same input channels, display
slots, QMP sockets, USB link and MIDI jacks, so scenarios, fragments and
`l6ctl` run unchanged and report results in the same form.

The HLE models L6 MAIN 1.20 and L6max MAIN 1.10: the one its `--firmware`
image is for. It needs the stock image, from which it reads the menus, GUI
descriptors, text, fonts and bitmaps.

Use it to iterate quickly and to preview a suite or an accounting refresh: it runs
the forced `stack` suite about 9× faster than QEMU and the prebuilt accounting cases about
12× faster. QEMU still qualifies every change. See [When to use the HLE](#when-to-use-the-hle),
then [Extending the HLE](#extending-the-hle) when it cannot run a case or
disagrees with QEMU.

## Running scenarios

Build the release binaries, then pass the HLE to `l6test` as the machine:

```sh
cargo build --release -p l6-host-hle -p l6-arm-exec
cargo l6test run --suite stack --model l6max --no-record \
  --qemu target/release/l6-host-hle
cargo l6test run --suite stack --model l6 --no-record \
  --qemu target/release/l6-host-hle
```

The engine starts the HLE when the `--qemu` executable's file name begins
with `l6-host-hle`, and points it at the `l6-arm-exec` beside it
(`L6_ARM_EXEC` overrides the path). The driver still reads the local firmware packages from
`config.toml` for its fixtures. The HLE boots from the stock MAIN image and
draws frames with the fonts and bitmaps `l6fw` extracts from it.

- An HLE machine needs a fraction of a core, so `--jobs` defaults to every
  core rather than a quarter of them.
- `--hle-speed N` runs the guest clock up to N times faster than real time;
  see [the guest clock](#the-guest-clock). QEMU runs in real time, and the
  driver refuses the option for it.
- Pass `--no-record`. The [baseline](../testing.md#the-baseline) does not yet
  tell HLE results from QEMU results.
- Do not rebuild the binaries while a run uses them. The run records the
  HLE's hash, so every case started after a rebuild is BLOCKED.
- Read `results.json` as for QEMU runs. A step the HLE does not model fails
  with an `Unsupported` error naming the service. It never passes.

## Running the machine

The engine starts `l6-host-hle machine` for each case; use `--help` for the
options. It serves the machine interfaces on descriptors it inherits.
`--firmware` gives the MAIN image, `--sd` and `--state-dir` the card and
persistent state, and each `--layout` a firmware build's `patch.json`. The
machine boots the MAIN installed in the state's NOR, else the image, and runs
the payloads of the build whose report names that MAIN's SHA-256. Given
reports, a patched MAIN none of them names is an error; given none, the case
composed nothing and the MAIN runs as stock.

The engine passes every composer report in the case's directory, so a MAIN an
update installed finds its build's report. Both composers write one: `l6patch firmware` and the browser patcher,
whose prebuilt templates carry each unit's part. Nothing is compiled for the
HLE. The card needs nothing more: the Patch loader loads its modules as on
the device.

### The guest clock

The machine's guest clock runs at `--speed` guest milliseconds per wall
millisecond, 1 by default; `l6test --hle-speed` sets it. Each turn of the machine's loop advances it by at
most 20 ms, so the time the HLE spends working, in the ARM worker or on
files, does not count against guest timers and timeouts: a loaded host slows
the guest instead. The machine answers requests that arrive back to back,
such as an observation's memory reads, before it steps again.

## How it works

### Patches run as themselves

The machine runs the payloads the patched image holds: the bytes QEMU runs,
from the same build. The composer records their `layout` in its
`patch.json` (`patch_core::layout`): each unit's place, identity record and
buffers, the handler each hooked stock address branches to, the hooks units
declare and where each continuation stub starts. The image's bytes say where
to branch; the layout says what the HLE's models must do where payloads and
stock code meet, which only the build's symbols record. The image already holds the
buffers' addresses and the linked identity records; the machine clears the
buffers, as startup does.

ARM code runs in `l6-arm-exec`, a separate process that links the Unicorn
engine. Unicorn is GPL-2.0-only, so the worker is GPL-2.0-or-later, links no
crate of this repository but `arm-exec-protocol`, and knows nothing of the
firmware. It maps the HLE's guest memory, a POSIX shared-memory object, at
the same addresses, and runs a CPU state until the code reaches a range the
HLE traps: stock code, a continuation stub, or one of the HLE's own return
addresses.

At a trap the HLE serves the firmware function there with its model, with
arguments and result as the AAPCS passes them. A hooked stock function
branches to its hook chain's head, as on the device. A chain ends in its
continuation stub, where the HLE runs the rest of the function from its
model. The Patch loader loads the card's modules from the card image and
links them as on the device.

### One guest address space

The guest address space holds the MAIN image, its RAM regions and the
payloads at their device addresses. The SCB page is modelled as the device's
fault status registers, for the dump-rom probe.

The HLE keeps its own state below `0x0100_0000`, which no firmware or payload
address reaches: its return addresses from `0x0070_0000`, the hook frames'
scratch area from `0x0080_0000`, and its own call stack down from `0x0100_0000`. Payloads'
`static_buffers!` workspaces sit where the firmware build assigned them.

Allocations come from the FreeRTOS heap_4 arena at its declared addresses,
with the firmware's block rule, so pointers and free counts match the device.
Payload tasks run on the stacks they allocate. A task that blocks keeps its
CPU state until the HLE's scheduler resumes it.

### Stock behavior is our own code

Every model in `src/services/` and the device modules beside it is written
from observable behavior: the declarations in `firmware-api`, the formats in
[`docs/firmware/`](../../firmware/README.md), and what the stock firmware does
in QEMU (frames, memory, MIDI, USB, card files). No model is ported from
firmware code.

- A new firmware address, layout, timing or text is declared once in
  `patches/api/firmware/l6/` or `l6max/`, with the evidence for it, and used
  by name. A size or detail only the HLE needs to reproduce a measurement
  stays in the HLE, beside the model that uses it: adding it to `patches/api`
  makes the prebuilt assets stale.
- A behavior that has not been observed stays unmodeled and fails as
  `Unsupported`.
- The repository holds no firmware bytes. Fonts and bitmaps come from the
  local image through `l6fw`.

The display is kept as a scene: which backgrounds, widgets, texts and bitmaps
each layer shows. The HLE rasterizes it into the frame
`expect-display-image` compares.

## What an HLE pass shows

| An HLE pass shows | It does not show |
| --- | --- |
| The patch's ARM code is correct against the modeled firmware. | That hooks sit at the right places in the real image. |
| Shared infrastructure works for that combination of patches. | That the stock firmware calls a hook when the model does. |
| Heap use and identity records match the modeled firmware. | That a stack is deep enough, or that code fits the stock timing. |
| Screens, MIDI, USB and card output match the models. | Timing, DMA and interrupt behavior beyond what the models declare. |

Report HLE results apart from QEMU results. An HLE pass does not qualify a
change on QEMU.

## When to use the HLE

| Task | On the HLE | Then on QEMU |
| --- | --- | --- |
| Iterating on a patch or a case | its cases, at `--hle-speed 4` | the smallest covering set |
| Before a `stack` or `deep` suite | the same suite, to find failures in minutes | the suite, which qualifies |
| Before an accounting refresh | the prebuilt cases, [compared with the published report](#checking-parity-with-qemu) | the refresh with `--records` |
| After changing the HLE | the suite and the parity check | nothing: the HLE qualifies nothing |

An HLE result never goes into the baseline, `accounting.json` or a
qualification comment as a QEMU result. A case that fails only on the HLE is
an HLE gap: fix the model, not the patch or the case. A case that fails on
both is a real failure.

## Extending the HLE

Extend the HLE when a case fails on it with `Unsupported`, when it passes on
QEMU but fails on the HLE, or when its accounting differs from QEMU's. Each
gap is one observed behavior missing from a model.

1. **Find the smallest case that shows it.** Rerun the failing cases alone
   with `--case` on the HLE; a parity row names its case.
2. **Observe it on QEMU, not in the disassembly.** Run that case on QEMU with
   `--keep-artifacts` and watch what the stock firmware does from outside:
   frames, MIDI, USB, card files, memory through `l6ctl`, and for heap
   differences the allocator calls (below). Record the order, sizes and
   timing you see. Do not read or port firmware code; see
   [Stock behavior is our own code](#stock-behavior-is-our-own-code).
3. **Declare the facts.** A firmware address, layout or timing goes in
   `patches/api/firmware/` with its evidence. A detail only the HLE needs
   stays in the HLE.
4. **Model it** in the service under `src/services/` that the trap reaches,
   or in the device module that owns the behavior. Keep test details out of
   the firmware API. Never change a patch or a case to suit the HLE.
5. **Test without a guest where you can.** Add a crate test
   (`cargo test -p l6-host-hle`) when the behavior can be checked from the
   machine alone.
6. **Rerun** the case on the HLE, then the suite you started from and the
   [parity check](#checking-parity-with-qemu) if the change touches the heap,
   boot or a service every case uses. Update [Limits](#limits) when you model
   something listed there, or when you find a gap you leave unmodeled.

### Tracing the stock heap on QEMU

When a row's allocations or frees differ, find the missing pair on QEMU with
one case. Start the case with `--keep-artifacts`, open an [`l6ctl
debug-session`](l6ctl.md) on its MAIN and break on the allocator,
`firmware_api::l6::pvPortMalloc` and `vPortFree` (or the `l6max` ones).
At each hit, log the size or pointer, the return address and the stack's
return addresses, then step off the breakpoint before continuing, or it hits
again. Comparing that log with the HLE's allocations shows which stock call
the model misses and when the firmware makes it.

## Checking parity with QEMU

The [published accounting report](../../../web/public/loadable-patches/accounting.json)
is a QEMU measurement of every prebuilt case, so checking the HLE against
QEMU needs no QEMU run. Run the prebuilt cases on the HLE into a scratch
directory, then compare each case's measurement with the published one:

```sh
cargo build --release -p l6-host-hle -p l6-arm-exec
cargo l6test run --case '*.matrix.prebuilt.*' --model all --backend headless \
  --qemu target/release/l6-host-hle --hle-speed 4 --no-record --force '*' \
  --resource-accounting "$SCRATCH/hle-accounting"
jq -n --slurpfile qemu web/public/loadable-patches/accounting.json \
  --slurpfile hle "$SCRATCH/hle-accounting/accounting.json" '
  ($qemu[0].cases | map({(.case): .resources.boots}) | add) as $want
  | $hle[0].cases[] | select(.resources.boots != $want[.case]) | .case'
```

The run takes minutes rather than hours. Every case it lists is a gap in a model:
[extend the HLE](#extending-the-hle), then rerun only those cases with
`--case`. The published report must be current for the tree you test: when
`published_prebuilt_accounting_matches_matrix` fails, refresh it on QEMU first
(see [Generated patch matrix](../testing.md#generated-patch-matrix)).

Never commit the HLE's report or copy its rows into the published one.

## Limits

- Cases that stop MAIN in the ARM debugger are BLOCKED on the HLE, which
  models the firmware instead of running it. These are the knob-dialog preflight, audio callback,
  recorder, tap handler and channel signal probes, which check machine code
  and registers inside stock functions; `Scenario::needs_arm_debugger` lists
  them. A campaign with such a member is BLOCKED before any member runs.
  They keep their full checks on QEMU.
- The HLE boots from the MAIN image. It reads the stock menus, GUI
  descriptors and text from the image instead of declaring them.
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
- The L6max multitrack capture lanes are assumed to follow the input
  channels, then the master. The L6's start with the master, as the USB
  round trip expects, then follow its tracks.
- On the L6, only the normal USB identity is modelled: Stereo Mix and USB
  File Transfer keep its descriptors. Where the L6 keeps the Editor session
  state and all four pad paths is not declared, so the HLE keeps them itself.
- L6 recorder playback plays the selected project's `MASTER.WAV` at the level
  `l6::REC_PLAYBACK_DB` gives; whether MASTER scales it is not observed. A
  take plays to its end and the recorder stays in playback.
