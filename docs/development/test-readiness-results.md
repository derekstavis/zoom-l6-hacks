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
