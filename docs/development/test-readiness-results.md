# Current test readiness evidence

These observations apply to the [maintained firmware revisions](../guides/model-compatibility.md).
Historical L6 experiments can be recovered from Git through the
[firmware changelog](../firmware/changelog.md).

## Capela checkpoint

The following headless cases completed with PASS during `--suite deep`
on tooling `fd5a1f4876cb1f887f1f08e50eaecca7e7d66865`. The checkpoint
contains only the named cases.

| Coverage | Cases | Models |
| --- | --- | --- |
| Editor prepared and fresh-state assignment | `editor-pad-assignments`, `editor-pad-assignments-fresh` | Both |
| Editor-assigned playback | `l6-editor-pad-playback` | L6 |
| Panel input and decoded event routing | `l6-input-sweep`, `l6-panel-event-map`, `l6-event-dispatch` | L6 |
| Mapped DIN and USB forwarding | `l6-din-sweep`, `l6-din-usb-forwarding` | L6 |
| Pad sampling and waveform comparison | `sound-pad-record` | Both |

- Runner SHA-256 `fc5f7d4af3b4f7c34ecb552aa4515684e8e096262bf3a66e594adfab152080be`
- QEMU SHA-256 `4db7d80ffd4bc49d0d96241fb4d9e7d24b110cc7ec2e51738df7c08cc590f061` (externally pinned, build source unattested)
- L6 stock package SHA-256 `0517813eca54f29f6bb70d2010d9b34642c16613bea3e7c8c9e6d73bf1c5ba60`
- L6max stock package SHA-256 `4e20f92c9c5131ed082c0feec2b2d7d0445fb576296f11f6dace56a4fc0c9b47`

Use each result's identity for its fixture, card and audio-input hashes. The
same runner and QEMU binary were used for the complete
[prebuilt accounting report](../../web/public/loadable-patches/accounting.json).

## What current readiness checks observe

- Editor startup checks boot readiness, controller readiness and the protocol
  responses separately. See [Editor readiness](editor-readiness-investigation.md).
- On L6 1.20 the removable-card scenario uses the typed `sd_mount_status`
  byte at `0x800e5f6a` alongside the SD trace. The bit state describes the
  firmware's volume, including the absent and mounted states.
- The L6max updater confirmation and on-device recorder navigation compare
  rendered pixels. Startup or menu state can supplement those checks.
- Audio recording waits for input transport to advance before recording.
  Its timed windows collect samples for pitch and waveform checks.
- The L6max knob-dialog first-use contention check waits for DisplayCycle2
  callback slot 5 to return. The mailbox and scene ticks may change before
  the callback restores its borrowed descriptors.

Follow the [test strategy](testing.md#test-strategy) when changing one of
these predicates. Retain the full positive or negative observation window
where it contributes to the assertion.

## Packaged application checks

The Capela deep run had no packaged application, so `gui-bundle` and
`gui-menu` were BLOCKED. The separate Capela Linux AppDir check reached
the L6 window resize and failed its aspect-ratio assertion. It used the
same runner and pinned QEMU as the deep run.

A separate macOS run on tooling `837bc711` passed both packaged cases
with the maintained stock packages listed above. These legacy case reports
omit the scenario identity rows. The manifest and built application provide
the following executable digests.

| Executable | SHA-256 |
| --- | --- |
| macOS test driver | `a1539ac66d04d7db3241938fa0291abd718629b6250523028faf1cecd29cf02c` |
| macOS manifest's external QEMU | `ada3a5ef0f155ce0631a531e83767d045fa8d89b94ddac4ab5f473478173e471` |
| macOS QEMU inside the tested bundle | `4b38796dde5f76233f87c6aab3e20f5775e5955155d2cdeb410b40b6f1e73db2` |
| macOS GUI inside the tested bundle | `17b12a7ca4edb4bcd49172f6dc8ca0a01f85bd92c492d13b3b2ffe5d2b3b376d` |
