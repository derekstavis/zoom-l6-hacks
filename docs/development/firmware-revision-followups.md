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

## L6max fixture capacity exposed by the deep suite

The Capela run reported a fixture-phase failure for
`patches-l6max_menu-loader.fw_config-loader.fw_dump-rom.fw_knob-dialog.fw_midi-sync.sd_midi-recorder.fw_rate-44k1hz.usb-host.fw`.
The native builder refused the USB-host rate patch because the resident image
would extend into the loader's L6max module region at `0x80110000`.
No guest was started for that row. The same native fixture build with stock
L6max package SHA-256 `4e20f92c9c5131ed082c0feec2b2d7d0445fb576296f11f6dace56a4fc0c9b47`
failed on both the `65535b3f` base and the current firmware branch.

Resolve and verify the advertised combination against the native build and
browser catalog. Follow the [matrix workflow](testing.md#generated-patch-matrix)
if the supported cases, build inputs, or workloads change.
