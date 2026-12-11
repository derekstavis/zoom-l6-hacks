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

## Qualification and limits

- The [Capela checkpoint](test-readiness-results.md) records current stock
  L6 1.20 and L6max 1.10 headless passes for Editor, panel, MIDI, and audio
  scenarios. All 819 [prebuilt accounting workloads](../../web/public/loadable-patches/accounting.json)
  passed with measured heap data. Consult the final suite report for total
  qualification results.
- L6 renderer calibration and exact encoder reversal need new 1.20
  observations. L6 scene-save GUI coverage and startup-key parity also
  need further validation.
- Packaged GUI behavior needs a dedicated run with an app bundle. Menu
  coverage requires macOS.
- Recorder capture and playback use prepared media and state. Audio input
  comes from assigned files in the emulator. Physical wiring,
  ADC/DAC behavior, and MIDI timing remain unverified.
- The [firmware revision audit](firmware-revision-followups.md) lists
  executable probes, assertions and compatibility paths for a later change.

## Test setup and execution

Each [case file](testing.md#case-files) under `tests/emulator/cases/` or a
patch's `tests/emulator/cases/` specifies its models, backends, and suites. Each scenario declares its state, card, and patches, and the local
configuration supplies the firmware packages. A state spec creates disposable settings
and panel state without running setup interactions, and a card spec builds the case's
SD card with its pad assignments. Scenario steps marked `setup_input` are skipped when
a state spec supplies that setup. See the
[testing workflow](testing.md) for configuration, permissions, suites, and reports.
The driver records the binary hash; an externally supplied binary's build
source is not attested by that hash.
