# Current development status

Use [`l6test`](testing.md) for repeatable emulator scenarios and
[`l6dbg`](diagnostics.md) for focused diagnostics. Results apply to the
firmware, QEMU binary, fixture, and backend used in each run; inspect the
artifacts for the configuration and result.

## Panel and audio

The L6 and L6max MASTER meters use model-specific panel outputs. The stereo
sound-pad scenarios check that each meter responds independently at multiple
levels, using a saved one-shot assignment and no USB setup. Encoder rings use
sampled PWM duty, normalized to their observed full-scale endpoints. The panel
sampler integrates pin activity over the last brightness cycle of the LED scan
(32 frames) and sends changed levels every 5 ms of guest time.

The L6 and L6max green SIGNAL indicators have a graded PWM path, and the GUI
shows them at their sampled brightness; red SIGNAL is a binary clip state. See
[controls and indicators](../emulator/controls.md#indicator-matrix). Sound-pad
and TAP lamps can blink; scan-window samples of a binary lamp do not establish
a separate brightness control. Physical LED brightness, meter calibration,
analog audio behavior, and physical jack routing remain unverified.

## Model coverage and limits

| Area | LiveTrak L6 | LiveTrak L6max |
| --- | --- | --- |
| Panel | Six encoder rings and transport lamps | Eight encoder rings, transport lamps, and an OLED |
| Boot readiness | Panel sweep and restored mixer indicators | Startup prompts and recorder-home screen |
| Saved state | Settings in resource NOR | Settings and calibration in MAIN NOR |
| Editor | USB pad assignment and assigned-file playback checks | USB pad assignment and rendered on-device navigation checks |
| USB audio | Stock 48 kHz stereo and patched sample-rate cases | Stock 48 kHz stereo and patched sample-rate cases |

Both models have recorder capture and playback cases with prepared media and
state. Emulator channel inputs come from assigned files. Direct USB tests use
a diagnostic host. See [audio emulation](../emulator/audio.md) for the
digital waveform and host-output checks. Physical wiring, ADC/DAC behavior,
and MIDI timing remain unverified.

See [model compatibility](../guides/model-compatibility.md) for supported
stock revisions and [firmware revision maintenance](firmware-revisions.md)
for release qualification. The [published accounting data](../../web/public/loadable-patches/accounting.json)
records measured prebuilt workloads.

## Test setup and execution

Each [case file](testing.md#case-files) under `tests/emulator/cases/` or a
patch's `tests/emulator/cases/` specifies its models, backends, and suites. Each scenario declares its state, card, and patches, and the local
configuration supplies the firmware packages. A state spec creates disposable settings
and panel state without running setup interactions, and a card spec builds the case's
SD card with its pad assignments. Scenario steps marked `setup_input` are skipped when
a state spec supplies that setup. See the
[testing workflow](testing.md) for configuration, permissions, suites, and reports.
L6 and L6max cases can also run on the [high-level emulator](tools/l6-host-hle.md),
which models the firmware instead of running it.
The driver records the binary hash; an externally supplied binary's build
source is not attested by that hash.
