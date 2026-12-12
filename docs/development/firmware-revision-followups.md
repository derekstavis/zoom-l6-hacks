# L6 1.20 verification follow-ups

[Model compatibility](../guides/model-compatibility.md) ·
[Firmware changelog](../firmware/changelog.md) · [Testing](testing.md)

The documentation audit kept the running Capela qualification on tooling
`fd5a1f48` with its original runtime, workloads, and firmware. Resolve the
executable and fixture changes below in a separate qualification run.

| Item | Finding | Verify after the fix |
| --- | --- | --- |
| Firmware API Thumb-bit check | `functions_lose_the_thumb_bit_and_data_keeps_its_address` compares the aligned `midi_in` entry to the 1.10 value. The declared 1.20 call address is `0x8002f869`. The tooling symbol resolves to `0x8002f868`. The existing unit test fails. [Test](../../tools/firmware-api/src/lib.rs#L119) | Run `cargo test --offline --locked -p firmware-api`. Check prebuilt fingerprints if any generator inputs change. |
| Resident SD loader verification | `expect-sd-loader` compares MAIN bytes at two former L6 call sites. It can pass without comparing the current mount-hook bytes. Both current loader builds patch the mount entry at `0x80061358` and the startup hook at `0x80069144`. The 1.20 callers at `0x80009b90` and `0x80009bd0` retain their stock instructions. Moving the assertion to those callers would still miss the installed edits. Dynamic module and dispatch checks in the same cases are separate. [Assertion](../../tools/smoke-core/src/devices/sd.rs#L309) · [L6 hooks](../../patches/patch-loader/src/payload.rs#L691) | Derive the checked sites from the matching declarations or patch report. Show a mismatched expected hook fails the check. Rerun L6 `sd-matrix` (including `sd-warm-reset` and `patch-loader-only`) and the affected prebuilt workloads with accounting. A shared assertion change warrants a fresh deep run at the stack tip. |
| Standalone L6 input diagnostic | The Play probe still reads legacy volume and media flags and prints stale entry and guard addresses. The GPIO sound-pad probe still reads a legacy stream word. The old event-gate and stream-word meanings need renewed evidence before they can be asserted. Some typed values are also read at blanket 4-byte widths. The related L6max Record trace samples a former L6 lamp address. [Play probe](../../tools/l6dbg/src/input.rs#L649) · [Sound-pad probe](../../tools/l6dbg/src/input.rs#L3090) · [Record trace](../../tools/l6dbg/src/input.rs#L2362) | Use typed 1.20 addresses and exact field widths. Port or retire the unverified reads. Repeat the disposable recorder and pad diagnostics against current fixture hashes. |
| Standalone L6 MIDI diagnostic | The DIN and isolated encoder traces use relocated breakpoints, but their output strings still report old addresses. The old trace's inference about encoder-to-ring behavior has not been remeasured for L6 1.20. [Trace output](../../tools/l6dbg/src/midi.rs#L568) · [Sweep output](../../tools/l6dbg/src/midi.rs#L731) | Format addresses from the typed bindings. Confirm the six encoder reports and associated MAIN events from a disposable 1.20 guest. |
| L6 GUI PWM calibration | Ring and SIGNAL normalization constants come from L6 1.10 MAIN observations. The panel image stayed byte-identical. MAIN duty still needs remeasurement. [Renderer constants](../../emulator/gui/src/components/panel/l6.rs#L645) | Capture full-scale duty for all six rings plus quiet and clipping SIGNAL on 1.20. Retune only if the data requires it, then rerun GUI panel and lamp checks. |
| Legacy settings catalog and socket samples | `l6nor` retains an L6 1.10 catalog for existing offline state. Its default-payload test uses the 1.20 catalog by position but describes the old RAM location. The current 1.20 RAM image produces the same default digest. Four mock `l6ctl` responses still advertise old L6 guard labels; the mock tests exercise the socket transport. [Catalog](../../tools/l6nor/src/catalog.rs#L15) · [Defaults test](../../tools/l6nor/src/settings.rs#L365) · [Socket fixtures](../../tools/l6ctl/tests/control.rs) | Preserve offline inspection unless dropping it is an explicit compatibility change. Select test catalogs by revision and update the mock labels to the current wire values. Run `cargo test --offline --locked -p l6nor -p l6ctl`; rerun fixture and accounting coverage if catalog support or fixture bytes change. |
| Older QEMU startup mapping | The board profile retains the old high-RAM base as a fallback and switches only on the 1.20 startup-table identity. Existing saved state may still contain older MAIN bytes. [Board mapping](../../emulator/qemu/hw/arm/l6max.c#L4956) | Treat any removal as a separate compatibility change. Qualify fresh, persistent and SD-update boots. A board change requires deep qualification and fresh prebuilt measurements with the rebuilt executable. |

The isolated `l6ctl` control tests passed all 34 cases. The `l6nor` unit
tests had 19 passes and two firmware-input-dependent skips. The failed
`firmware-api` check is separate from the Capela guest outcomes.

## L6max fixtures and startup

Eight Capela deep cases failed before boot because the L6max resident image
would overlap the loader's module region at `0x80110000`. The shared
resident selection was Menu Loader, Config Loader, Dump ROM, Knob Dialog,
MIDI Recorder, and USB-host 44.1 kHz. The rows varied firmware MIDI Sync,
DIN Mixer Control, and the SD selections. Each of the four resident builds
also failed on the `65535b3f` base with the current stock L6max package.
The 11,104-byte USB-host payload extends 368–1,232 bytes into the reserve
in those four baseline builds.

Resolve and verify the advertised combination against the native build and
browser catalog. Follow the [matrix workflow](testing.md#generated-patch-matrix)
if the supported cases, build inputs, or workloads change.

One additional L6max case reached the guest and failed the recorder-home
reference check. The OLED still displayed Date/Time after the prepared
startup. The same case passed when rerun alone. The initial failure and
isolated pass used identical QEMU, runner, firmware, state, card and audio
digests. The case combines SD Knob Dialog and MIDI Recorder, firmware DIN
Mixer Control and USB-host 44.1 kHz, Config Example, and the Room effect
assignment identified by the case suffix `room.velvet_spring.plateau`. Patched
package SHA-256
`c1367c81d0a4362a814ad37cd3de9d871821cbaa19ef312c3557f8f7eff5a027`.
Investigate prepared-state loading and Date/Time entry under suite load
before changing the screen reference or its timeout.

## Linux packaged application sizing

The Capela AppDir imported stock L6 1.20 and started QEMU. Its separately
run `gui-bundle` check then failed on the L6 window shape (2.589 measured,
2.027 expected). This matches the earlier Linux failure with older L6 firmware.
Recheck model switching and window sizing with a freshly built AppDir after
a renderer fix.

The macOS `gui-bundle` and `gui-menu` cases passed using a locally built
bundle. GPUI logged a resize borrow error during window creation and the
cases completed. See [the packaged-app identities](test-readiness-results.md#packaged-application-checks).
