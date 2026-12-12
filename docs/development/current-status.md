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

- Capela deep qualification on tooling `fd5a1f48` completed with 6,545 PASS,
  nine FAIL, and two BLOCKED. All 112 L6 cases passed, including the
  dedicated GUI input case. Eight L6max failures occurred while building
  oversized fixtures, and one L6max Date/Time failure passed on an isolated
  rerun. All 819 [prebuilt accounting workloads](../../web/public/loadable-patches/accounting.json)
  passed with measured heap data. See [test identities](test-readiness-results.md)
  and the [follow-up catalog](firmware-revision-followups.md).
- The L6 1.20 renderer uses measured full-scale ring endpoints, and the
  L6 SD checks verify both installed loader hooks, including after warm reset.
  See the [focused run identities](firmware-revision-followups.md#l6-120-fixes-and-focused-checks).
  L6 scene-save GUI coverage, exact encoder reversal and startup-key parity
  still need validation.
- The dedicated Linux AppDir check reproduced the L6 window sizing
  failure. The deep run had no app bundle and reported both packaged GUI
  cases as BLOCKED. Both cases subsequently passed with a local macOS
  bundle.
- Recorder capture and playback use prepared media and state. Audio input
  comes from assigned files in the emulator. Physical wiring,
  ADC/DAC behavior, and MIDI timing remain unverified.
- The [firmware revision audit](firmware-revision-followups.md) records the
  focused fixes, remaining L6max suite failures and Linux packaged window sizing.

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
