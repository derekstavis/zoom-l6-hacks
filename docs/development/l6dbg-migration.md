# l6dbg migration design

The managed recipe runner and typed recipe operations implement this design.
The baseline is `96682095`, after the `l6test` control migration in `5aa79037`
(PR #215). The legacy probe inventory records distinct exploratory workflows
that remain available while their evidence is evaluated.

## What the tools own

| Layer | Responsibility |
| --- | --- |
| `l6max-host` | Engine and QEMU lifetime, input routing, panel feed, USB ownership, debugger leases and cleanup, and revision-guarded interpretation of guest state. |
| `l6ctl` | Typed guest operations. `OwnedControl` borrows a local engine and `Client` connects over an optional control socket. Some operations are deliberately in-process only. |
| `l6test` and `smoke-core` | `l6test` prepares and identifies fixtures and executables, supervises case processes, and reports outcomes. `smoke-core` owns scenario sequencing, assertions and evidence. The headless session uses `OwnedControl` and the host's `PanelFeed`. The GUI adapter drives the same runner from GUI actions and panel samples. |
| `l6dbg` | Resolve diagnostic inputs, start one disposable headless guest, sequence observations, and save evidence. Reuse `OwnedControl` and `PanelFeed` locally. Keep recipe validation, guest-time durations, artifact naming, and diagnostic outcomes in `l6dbg`. |

Use `l6ctl` for an existing guest, `l6dbg` for a reproducible investigation
from a fresh guest, and `l6test` when an expected outcome becomes a regression
check. Give each useful investigation a discoverable recipe or a focused
command. Recipe waits preserve guest-time durations. A USB step can record a
stall, a detach or an empty receive window as observations. Qualification
policy and assertions belong to `smoke-core`. The recipe runner can own an
engine and panel feed directly.
Extract a shared session helper only where both front ends need the same
lifecycle semantics.

Source entry points are the
[case child](../../tools/l6test/src/main.rs),
[headless scenario adapter](../../tools/smoke-core/src/session.rs),
[GUI scenario adapter](../../emulator/gui/src/scenario_smoke.rs),
[typed control library](../../tools/l6ctl/src/lib.rs), and
[recipe runner](../../tools/l6dbg/src/main.rs).

## Everyday workflow

```sh
cargo l6dbg list
cargo l6dbg run startup-l6
cargo l6dbg run heap-load-l6max --patch NAME
cargo l6dbg run menu-loader-l6max
cargo l6dbg check path/to/local-recipe.toml
```

The [`l6dbg` reference](tools/l6dbg.md) documents the command options and report.

| Input | Managed resolution |
| --- | --- |
| Recipe | A bare name resolves in a unique, sorted catalog of checked-in recipes. A path containing a separator or ending in `.toml` resolves from the caller's working directory. `check` and `run` share the resolver. Checked-in fixture references resolve from the repository root. |
| Firmware | The recipe fixes the model. An explicit package or unpacked directory overrides that model's entry in local `[firmware]` via `--config` or the default ignored file. Reject both explicit sources together and a model mismatch. Paths in the local config resolve relative to that file. Only the selected model needs a package. |
| QEMU | Use `--qemu` as supplied. Otherwise resolve the repository's executable and build it through `qemu-build` when missing or stale. `--no-build` uses the existing executable and reports its identity. A failed requested build is a preparation error. Use the policy in [l6test configuration](../../tools/l6test/src/config.rs). |
| State and card | Default to volatile state and no card. Build declared specs into the run directory. When explicit templates are supported, give that input distinct copy semantics such as `--state-from` and `--card-from`. Reject a template and spec for the same device input. |
| Patches and audio | Recipes declare required patch names and delivery. Repeatable `--patch` adds firmware patches. Reject explicit duplicate or conflicting placements, honor catalog dependency resolution, and report resolved delivery. Stage prepared audio into the run directory for managed transport operations. Keep advanced ambient controls on the legacy path while migrating. |

Construct engine options from resolved inputs. Disable auto setup and leave
GUI preferences unapplied. Reuse the config loader's existing validation
when loading the local file. Follow the
[case environment setup](../../tools/l6test/src/case.rs) by clearing inherited
`L6_*` and `L6MAX_*` in the managed child and passing only resolved settings
and staged paths. QEMU capture variables can open paths for writing, so
setting its audio input path alone leaves other files exposed. Use run-local
state, card, logs and audio paths. Test ambient firmware, patch, audio and
card settings, including an inherited capture path to a sentinel file.
The guest should use and modify only the resolved inputs and outputs.

Let checked-in and local recipes declare their optional state spec, card
spec, and patch selections. Use fresh volatile state and no card by default.
Heap recipes declare setup-complete state and an empty writable card. The
menu-loader recipe declares its firmware patches and hosted module and
keeps its first-boot sequence. The USB modes recipe just needs stock firmware.
Reuse [host configuration](../../emulator/host/src/config.rs),
[`l6nor` state specs](tools/l6nor.md#state-specs),
[`sd-image` card specs](testing.md#local-configuration-and-case-files),
and the existing patch-building or installation libraries. Resolve one
delivery plan and apply it once. The initial explicit build path should
stage firmware and modules before boot, use fresh or spec-built matching
state, and launch with empty engine patch selections. Before supporting
copied state, reconcile or reject patch-install markers that can cause
engine preparation to replace MAIN or remove hosted modules even with
empty selections. Inspect
[l6test fixture preparation](../../tools/l6test/src/fixture.rs) for patches
that change settings fingerprints and need stock settings carried into the
patched boot. Support configurations whose state preparation is understood
and surface a preparation error for the others. Keep case selection, package
campaigns and qualification caching in `l6test`. Extract a preparation
function only where both callers have the same inputs and isolation guarantees.

Allocate a unique artifact directory before preparation under the ignored
`emulator/logs/` tree by default. Send its location and named step progress
to stderr and preserve JSON-only stdout on success. Record the resolved
firmware, QEMU, state/card specs, and patch selections there.
Stage mutable inputs as private copies or freshly generated files. Use
existing lifecycle and storage locks for a template that may be in use.
The path-first invocation keeps the current meaning of explicit engine
options, including writing to the supplied state directory or SD card.
Managed `run` owns its inputs and accepts a file path so a developer can
copy and adjust an example.

## Recipe migration

| Operation | Target and compatibility checks |
| --- | --- |
| Wait, press, button, encoder | Use typed input snapshots and button/tap operations. Keep panel guest time, wrap-safe elapsed time, MAIN power-off detection, display sampling, and the existing settle windows. Use the semantic `panel_knob` path. The recipe currently calls `InputHub::knob`, which reverses the raw encoder direction. Enqueue receipts and guest application are distinct. |
| Audio transport | Use `audio_input_transport` and sequence-specific MAIN `input_ack`. Keep the wait for application and distinguish rejection from timeout. |
| Snapshot | Use `PanelFeed`/`PanelData` and typed input snapshots. Preserve MAIN GPIO latches, model-specific ring counts and duty samples, and the native `.oled` and text preview. Track whether `PanelFeed` has ever published a frame across wait and snapshot sampling. Test unavailable, a published all-black frame, and a retained static frame. |
| Heap and trace | Expose the existing host `heap::read_before_checked` through `OwnedControl` to preserve the guarded, plausibility-checked counters, size, peak fields and caller deadline. Use `heap_counter_reader` for a separate repeated-sampling workflow if needed. Keep trace file selection, bounded tail filtering and artifacts in `l6dbg`. |
| MAIN reads | Preserve the exact image guard and introduce the existing model-specific symbol lookup as an optional addressing mode. Numeric recipe reads use an explicit SRAM and SDRAM range. Symbol reads use the supported stock image guard. |
| Memory writes and firmware calls | Use a host-owned debugger session via `OwnedControl`. Keep the lease across stop, readback or call completion, and explicit close. Use a short run-local socket for recipes that need it. Preserve successful write effects until guest teardown. A failed readback or uncertain call leaves MAIN stopped until teardown. |
| USB enumeration and control | Reuse `usb_attach_before`, `usb_controller_before`, `usb_enumerate_before`, and `usb_control_before` with shared panel and wall budgets. Keep raw device and configuration artifacts, optional-descriptor errors, and decoded evidence. If both clients need detailed descriptor interpretation, make the host decoder authoritative. |
| USB MIDI | Use host-owned bounded MIDI send and nonblocking observation through the enumerated endpoints. Preserve ordered cable-tagged packet fragments, including fragments from different transfers, zero-duration and empty receive windows, receive-only observations, and detach. |

### Guarded debugger access

The engine chooses the model from installed NOR when present, then may
apply an update through the replacement bootloader or change patches before launch. Resolve
effective MAIN identity after those changes in the host. For persistent
boots use the actual installed application and model. L6 maps a fixed
application slot, so define the digest's application extent and verify
the rest of the mapped slot. L6max copies the length specified by its
boot footer. A stock file, matching prefix, or patch marker alone
cannot authorize an operation. Cover mismatches and stale markers, installs
and removals, missing or invalid lengths, and older L6max NOR where QEMU
can replace a legacy footer seed. Guarded operations should fail when
the host cannot establish the effective identity. Require that identity
before opening an intrusive session or reading a raw address. A symbol lookup
also needs the declared model/revision guard. Address-sensitive recipes can
enter the managed path once the guard is enforced. Limit the first managed
release to boots without firmware replacement during the recipe.

The existing debug session's checked writes cover only part of the
legacy recipe's MAIN write window. Resolve that difference explicitly in the
host before routing writes through it. Test boundaries on both sides of the
overlap, plus failed readback and timeout. Keep any supported lower-window
access restricted to a disposable, exact-image diagnostic capability.
Use the same review for raw reads outside the typed SDRAM window. If an
existing range is retired, report the affected range and replacement clearly.
The legacy path should also use verified identity and host cleanup before it
is considered migrated.

Keep the recipe's existing write length, call target, argument count and
timeout limits even where the host session accepts a wider range. Bound all
call setup, continuation and return verification by the earlier of the recipe
deadline and the per-call deadline. Require proof that execution reached the
expected return trap and that temporary debugger state was restored before an
ordinary resume. Use the bounded cleanup allowance for recovery and retain
the original operation error alongside a restoration error. Test a verified
successful return, an unverified stop, and expiry during the call or cleanup.

### USB ownership and stream boundaries

Keep the native USB MIDI bridge disabled when a recipe owns the controller.
The raw reservation owns control/descriptor requests. A scoped direct MIDI
claim borrows the enumerated endpoints and gives control back on drop.
Release the direct claim before control, detach recovery or re-enumeration.
Clear stale endpoints immediately on detach and reset/release the raw
reservation with a bounded host operation before reattaching. Preserve queue
contents when switching access within the same enumeration.

The existing controller requires enumeration for control requests and limits
payload size. The previous recipe interpreter could attempt a request before descriptors.
The migrated recipe diagnoses that precondition and requires enumeration. Record
device stalls and optional-descriptor errors as observations. Budget expiry,
ownership failures and fatal transport errors fail the step. Verify
SysEx fragments across transfers, interleaved cables, active sensing,
empty windows, and queued input at the claim boundary. Keep MIDI traffic
and observed detach distinct from host-forced release.

### Reports, deadlines and recovery

Keep version-1 recipe syntax and schema-1 report fields and step numbering.
Record the input manifest before boot, including a recipe snapshot, resolved
spec identities, initial state/card identities, patch delivery and module
hashes, package identity and the executable used. Keep raw inputs and
captures local. Pin the executable for the managed run so a rebuild cannot
change what the report identifies. QEMU source provenance is unattested for
an external binary. Record the effective MAIN once boot preparation has
resolved it. If preparation or launch fails before identity is available,
record the failed phase in the manifest or status alongside the report.

Preserve the version-1 `wall_timeout_s` start after guest launch. Carry a
single monotonic recipe deadline through each operation, including polling
and lock acquisition. Bound preparation and guest launch separately and
reserve a bounded cleanup allowance. Reuse the child process-group pattern
from [l6test supervision](../../tools/l6test/src/supervise.rs) for an outer
deadline and interruption. The supervised child owns the engine, and
the parent handles group termination, reaping and incomplete-report recovery
when the child cannot exit. Keep live progress visible while the child runs.
Complete the report only after an explicit engine shutdown flushes guest
evidence. Checkpoint completed observations atomically and keep both
operation and cleanup errors when both fail. A cleanup-only error has no
failed step. Keep a nonzero exit for errors.

Expose the existing parser as `l6dbg check RECIPE` so a developer can validate
strict syntax, model controls, spec references, patch selection, digest fields
and statically verifiable step ordering without firmware, config or QEMU.
Report the step and observation name where available. Keep checks that
require the effective firmware or runtime devices in the run path.

## Checked-in content

| Content | Proposed disposition |
| --- | --- |
| [Starter](../../tools/l6dbg/example.toml) | Keep as the shortest copyable example and expose it as `startup-l6`. Check its UART trace and panel evidence on the maintained L6 revision. |
| [Heap recipes](../../tools/l6dbg/recipes/) | Keep both. Have the managed run prepare matching setup-complete scratch state and a writable card. Compare idle, recording, and playback observations separately. Existing patch heap cases own the thresholds. |
| [L6max USB modes](../../tools/l6dbg/recipes/usb-modes-l6max.toml) | Keep as the reproducible source for [USB descriptor observations](../emulator/usb.md#l6max-usb-modes). Verify descriptor artifacts and detach/re-enumeration across all three modes. |
| [Menu loader](../../tools/l6dbg/recipes/menu-loader-l6max.toml) | Keep as the linked observation of on-screen entries and Send MIDI State with an SD module. Rerun with the described patch combination, check OLED captures and the observed 94 CC messages, and point qualification readers to the existing cases. |
| [Legacy input command](../../tools/l6dbg/src/input.rs) | Audit by workflow before removal. Recorder, sound-pad, Editor, GPIO dispatch, and panel behaviors already have named cases. Preserve unique audio DMA, callback, timing or trace evidence through short recipes or a focused, typed probe where the existing cases do not produce it. |
| [Legacy MIDI command](../../tools/l6dbg/src/midi.rs) | Map DIN forwarding and sweep, mixer, and hook assertions to the existing cases. Audit startup breakpoint and Editor dump observations separately. Use the existing `l6ctl midi` native-port workflows for the observations they cover. Keep CoreMIDI-specific evidence until a replacement is demonstrated. |
| [Popup trigger](../../tools/l6dbg/src/popup_trigger.rs) | Preserve the before/after evidence for the recorder refresh callback if still needed. Compare with the knob-dialog callback-race coverage, which answers a related question. A retained probe should use the guarded host knob/debug scope, with normal error reporting and a dedicated artifact directory. |
| [Protocol models](../../tools/l6dbg/src/probes/mod.rs) | These compile only in tests. Identify the feature or research that owns each invariant, including the AINR handoff models, before relocating them. Keep their tests during the runtime migration. |
| [Old USB duplex helper](../../patches/rate-44k1hz/tests/usb-duplex.py) | It generates `usb-iso` and a `usb-control.payload` field unsupported by main's recipe parser. The [patch guide](../../patches/rate-44k1hz/docs/development.md#audio-regression-coverage) describes the current qualification path. Keep the helper marked historical while checking whether packet-level evidence warrants its own workflow. Branch commit `b39c8639` adds a separate `usb-in` observation for endpoints without a receive pump. |

Use these case IDs as starting points in the legacy audit.

| Legacy selectors or workflow | Existing checks | Evidence to account for before retirement |
| --- | --- | --- |
| `L6_RECORDER_RECORD_STOP`, `L6_PLAY_GPIO_RUNTIME_PROBE`, `L6MAX_RECORDER_PLAYBACK_PROBE` | `l6-recorder-record-stop`, `l6-recorder-playback`, `l6max-recorder-playback` | Breakpoint and callback ordering, DMA dumps, and L6max stream-window traces. |
| `L6_SOUND_PAD_PLAYBACK_PROBE`, `L6_EDITOR_PAD_PROBE_ONLY`, `L6MAX_EDITOR_PAD_ASSIGN_TRACE` | `sound-pad-playback`, both model-specific waveform cases, `editor-pad-assignments`, `l6-editor-pad-playback`, `l6max-ui-pad-assignments` | Exploratory assignments and state transitions, including how the guest reacts when the card is inserted after setup. |
| `L6_MAIN_GPIO_EVENT_TRACE`, `L6_MAIN_BUTTON_LED_TRACE`, `L6MAX_PANEL_KEY_TRACE` | `l6-main-gpio-events`, `l6-event-dispatch`, `l6-input-sweep`, `l6max-input-smoke` | Raw trace ordering and cross-channel input observations. |
| `L6_DIN_USB_FORWARDING`, `L6_DIN_TRACE_DISPATCH`, `L6_EDITOR_DUMP_PROBE` and default MIDI path | `l6-din-usb-forwarding`, `l6-din-sweep`, `l6max-din-mixer-control`, patch hook and native MIDI cases | CoreMIDI port behavior, initialization breakpoints and raw Editor dump comparisons. |

Use [case selection](tools/l6test.md) to find model and backend scope. Before
retiring a selector, record its invocation, model/revision, stimulus,
observation window, evidence and replacement. Include the default paths with
no selector and modifiers such as `L6_EDITOR_DUMP_PROBE_PARAM`, audio DMA
dumps and the L6max SAI/DMA switches. Keep a named entry point for each
retained investigation and print a replacement for retired commands.

## Landing order and validation

1. **Establish the recipe baseline and migrate simple actions.** Capture the
   starter and record shapes of the existing recipes. Separate parsing,
   execution and artifact writing as needed and add the no-boot recipe check.
   Port input, clocks, panel, audio and heap using typed APIs and the bounded
   heap adapter. Check both
   models, encoder polarity, input ordering, audio acknowledgement and static
   OLED behavior.
2. **Automate launch preparation.** Introduce the managed invocation and
   recipe discovery. Start with stock startup, then use the heap recipes
   to prove state and card isolation on both models. Keep the explicit launch
   path while verifying stable command and report behavior. Accept only the
   operations and inputs supported by the managed path at this point.
3. **Close the firmware identity and debugger gaps.** Move the effective-image
   check to host preparation or another point with equivalent guarantees.
   Add only the bounded operations actually needed. Exercise image mismatches,
   read bounds, successful write/readback and failed cleanup. Keep code that
   changes shared firmware declarations with its generated artifacts and
   required accounting verification.
4. **Port USB with one owner.** Verify all three descriptor modes, errors from
   optional requests, receive-only MIDI, detach, re-enumeration and later
   steps using the new endpoints. Have the menu-loader recipe prepare its
   patched firmware and SD module, then compare its evidence against the
   baseline. Record remaining packet-level needs separately.
5. **Replace or retire legacy workflows.** Prove coverage or evidence parity
   by workflow, then remove the corresponding legacy path. Update the
   [diagnostics guide](diagnostics.md), [command reference](tools/l6dbg.md),
   recipe comments, and any subsystem or agent docs that point to a replacement.
   At completion, `l6dbg` acquires guest operations through `OwnedControl`
   and uses the host's lifecycle, panel and artifact types where applicable.

Start with `cargo test --offline --locked -p l6dbg -p l6ctl` and
`cargo l6test list`. Add focused tests for distinct gaps, such as recipe report
compatibility or an image mismatch after preparation. Use stock and patched
disposable guests for the behavior that needs booting. For shared host changes,
run the smallest existing `l6test` case set exercising the affected path,
using [the qualification tiers](testing.md#test-strategy) for wider changes.
Inspect `diagnostic.json` and the actual recipe artifacts for observation
parity. Inspect `results.json` for case results and record the identities used.

| Gate | Evidence to land the change |
| --- | --- |
| CLI and fixture preparation | `list` and `check` with no local config. A managed run with only the selected model configured. Invalid overrides, an explicit executable, missing/stale QEMU, a failed build, and `--no-build`. Two simultaneous runs with distinct artifacts and no writes to supplied templates. |
| Recipe and process behavior | Compare schema-1 output and per-step artifacts for the starter and both heap recipes. Verify a startup error, a cleanup-only error, concurrent step and cleanup errors, interruption and a stalled child. Confirm both QEMU processes are reaped and the last completed evidence survives. |
| Firmware, debugger and USB | Check effective identity and bounds using the cases above. Compare descriptor files in all three USB modes, observe both detaches, and inspect recreated endpoints. The menu-loader baseline uses firmware menu-loader and knob-dialog with the Patch loader, a hosted midi-sync module, six OLED captures and 94 Control Change messages. |
| Legacy retirement | For each default workflow and selector group, show equivalent diagnostic evidence, a covering case for an assertion, or an explicit decision to retire the workflow. Run portable checks on Linux and macOS and preserve macOS-specific native MIDI coverage where retained. |
