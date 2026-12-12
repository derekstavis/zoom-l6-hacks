# L6 1.20 verification follow-ups

[Model compatibility](../guides/model-compatibility.md) ·
[Firmware changelog](../firmware/changelog.md) · [Testing](testing.md)

## L6 1.20 fixes and focused checks

- The firmware API test checks the aligned MIDI entry at `0x8002f868`.
  The settings defaults test selects the catalog by model and revision.
  The socket mocks use current L6 guard labels.
- `expect-sd-loader` checks the live mount entry at `0x80061358` and
  scheduler call at `0x80069144` against the pinned patched MAIN. The
  fixture check requires both sites to differ from stock. A regression test
  restores each site's stock bytes separately and checks that both the fixture
  and the live comparison reject it. The mount callers at `0x80009b90`
  and `0x80009bd0` retain their stock instructions.
- The standalone Play and sound-pad probes use current firmware bindings and
  field widths. The Play probe verified the callback and nonzero audio on a
  prepared stock L6 1.20 guest. The pad probe confirmed the Editor assignment,
  GPIO event, MAIN dispatch, sound-pad trigger and active Pad 1 lamp.
  The DIN probe observed six encoder parameters (35–40), six corresponding
  ring changes, 128 MIDI handler hits and 67 submitter and queue-reader hits.
  It reads the firmware's CC map for the expected minimum number of submitter
  hits.
- Two stock L6 1.20 runs in Level mode measured full-scale duties of 65
  for most ring segments and 67–68 for three segment pairs. The renderer
  uses the rounded averages. Green SIGNAL reached 65 and quiet input left
  it off. The clipped source waveform did not light red in either capture.
  These observations describe the emulator's panel sampler.

Capela passed all 19 L6 SD cases selected for the change, including warm reset
and 15 SD prebuilt combinations. The L6max `patch-loader-only` control also
passed. Tooling `c930b80e` used runner SHA-256
`e048f1a4b3a63be9f838345551777924e429f7ea7f15cdf6ad0cc355a8b1c216`
and pinned external QEMU SHA-256
`4db7d80ffd4bc49d0d96241fb4d9e7d24b110cc7ec2e51738df7c08cc590f061`.
Build source was unattested. The case catalog and generated patch bytes
matched the earlier run. Regeneration updated the two source fingerprints,
and the prebuilt and published accounting checks passed.

On macOS, `ring-pwm` passed on both backends and `ui-input-l6-gui` passed.
Those cases ran against the same L6 1.20 stock package recorded in the
[changelog](../firmware/changelog.md), with tooling `5747d906` plus an in-progress
standalone MIDI probe edit. The QEMU SHA-256 was
`ada3a5ef0f155ce0631a531e83767d045fa8d89b94ddac4ab5f473478173e471`.
The headless runner SHA-256 was
`8de3e42acca7dcc18e41d3857e26e72d356889cf032d1db1659769f6c0026380`.
The GUI runner SHA-256 was
`ad1c95dd854b8d5678f3b33e509de3950257ff1b34d6e9809e4f5ff7e98861e7`.

## Older saved state

`l6nor` retains the L6 1.10 catalog for offline inspection. The QEMU board
retains the older high-RAM fallback because saved MAIN NOR can contain an older
firmware image. The board selects the L6 1.20 mapping when its startup table
matches the known revision. Any change to saved-state support needs fresh,
persistent and SD-update boot coverage and a rebuilt QEMU for qualification.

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
