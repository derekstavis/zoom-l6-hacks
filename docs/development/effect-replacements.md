# Effect replacements

Effect replacements are selected at build time and delivered as one composed
payload: an SD module, or a resident unit in L6max firmware built with
`l6patch firmware --effect`. The selected effect's DSP implementation is kept
in its own patch package, so the composer links only the router and the
implementations used by the chosen stock slots.

## Packages

- `efx-loader` owns the firmware hooks, callback lifecycle, and
  dispatch from a stock effect slot to its configured implementation.
- `efx-plateau` owns the Plateau reverb DSP, parameter editor, and its state
  initialization/sample processing entry points.
- `efx-velvet` owns the Velvet decorrelator DSP, parameter editor, and its state
  initialization/sample processing entry points.

The effect packages declare their implementation IDs and optional controls in
`package.toml`. Any implementation can be assigned to any supported stock
slot. The assignable slots are Room and Spring; AINR is not a replaceable slot.
The loader dispatches input according to the selected effect's control
declaration; it does not require every effect to expose the same controls. The
first two effect packages declare encoder
parameter editing and use TAP to toggle the editor. A future tempo effect can
declare a TAP tempo action without exposing the parameter editor.

```toml
[[effects]]
id = "velvet"
title = "Velvet Noise"
based_on = { title = "Velvet Noise Decorrelator VST3", url = "https://github.com/115dkk/Velvet-Noise-Decorrelator-VST3" }
learn_more = { title = "Velvet-noise decorrelation", url = "https://research.aalto.fi/en/publications/velvet-noise-decorrelator/" }
controls = ["encoder-parameters"]
tap_action = "toggle-editor"
```

`based_on` and `learn_more` are optional HTTPS links. The web patcher displays
them in the patch’s Docs tab when an effect provides them.

An effect without encoder controls can leave `controls` empty and use stock TAP
behavior, or declare `controls = ["tap-tempo"]` and `tap_action = "tempo"` to
receive TAP events through its own callback.

The composition request chooses one implementation per slot:

```toml
[effect_replacements]
room = "plateau"
spring = "velvet"
```

The same map, as repeated `--effect SLOT=ID` options, builds an SD module with
`l6patch module` or firmware with `l6patch firmware`. Effect packages are
installed only through the map, never by name as a patch.

The stock mixer still selects and runs only one effect at a time. A slot left
as stock keeps its original implementation. The web patcher builds/selects the
matching SD bundle; removing its SD file disables the replacements. The browser
patcher and the emulator's patch window do not build firmware replacements.

The emulator's **File → Firmware Patches…** window has separate Room and Spring
selectors on L6max. Choose Stock, Plateau Plate, or Velvet Noise for each slot,
then apply and restart. The emulator writes the matching combined bundle to the
configured SD card and saves the assignments in `config.toml` under
`[emulator.l6max.effect_replacements]`. These assignments require an SD card;
the window's Firmware installation method for effects stays disabled.

## Composition and runtime

The resolver validates that each assignment uses a supported stock slot, then
includes `efx-loader` and each distinct selected effect package. Every effect
implementation is available for both Room and Spring. AINR is outside the
assignable slot list. For
example, `room = "velvet", spring = "stock"` links the router and `efx-velvet`
only; it does not link `efx-plateau`. Assigning
Velvet to both slots still links its code once. The selected-slot registry is generated
by the composer and compiled into the payload; there is no runtime plugin ABI.

An SD module composes every selected patch into one crate. A firmware build
keeps each other patch as its own unit and composes the router, the selected
effects and the packages they require, including `knob-dialog`, into one unit
named `effect-replacements`. The unit takes the place of its first member in
placement order, so its hooks keep `knob-dialog`'s position in each shared
hook chain, and menu-loader lists its members together. The router calls the
dialog API inside the same unit, as it does in an SD module. The unit is
linked with `patches/api/linker/link-static.ld`, which places initialized and
zeroed writable statics in the image. L6max copies MAIN into SDRAM on every
reset, so this state starts from the image at each boot. The build compiles the
unit with the `static_composed` configuration, which enables the dialog's
external-text mailbox as `sd_dynamic_module` does in a module.

At runtime, the router observes effect selection and workspace-clear events.
It drains an active custom callback before the firmware reuses the shared DSP
workspace, initializes the selected implementation, then routes its audio
callback in place of the stock one. With no configured replacement for the
selected slot, stock processing continues.

Every effect module provides `EFFECT_STATE_BYTES`, `initialize_effect`, and
`process_sample`. On L6max MAIN 1.10, the mixer prepares 64 frames of
stereo send audio in a planar float buffer. The router reads both inputs
for each frame and writes the effect's finite wet outputs into the same
buffer. The optional `controls` entries declare the following interfaces.

- `encoder-parameters` requires `CONTROLS`, an
  `efx_loader::controls::Effect`: a table of the effect's parameters (title,
  step, range, unit, ring range, or toggle labels) and functions to read and
  apply one. efx-loader steps and clamps each encoder turn, shows the value in
  the Knob Dialog, remembers it across effect changes and draws the rings.
- `tap-tempo` requires `tap_tempo`, called from the effect's audio callback.

`tap_action = "toggle-editor"` routes TAP to the shared editor and requires
`encoder-parameters`. `tap_action = "tempo"` routes TAP events to `tap_tempo`.
`tap_action = "stock"` leaves the firmware's TAP behavior in place. An effect
can opt into encoder editing, TAP tempo, or no additional controls. TAP has one
action at a time, so the editor and tempo modes are alternatives in this first
interface. The generated composer only links the control calls that the
selected effect declares.

Parameter values persist across stock workspace clears in each loaded effect
module. Each module owns its encoder map, parameter ranges, display formatting,
and DSP updates. For the editor, the effect supplies the label and formatted
value through the knob-dialog API; knob-dialog renders that text. The router
owns editor visibility, input routing, and ring feedback, and does not interpret
parameter names, units, or values. Velvet exposes seven controls.

## Validation

- The [Velvet](../../patches/efx-velvet/docs/development.md#reference-audio)
  and [Plateau](../../patches/efx-plateau/docs/development.md#reference-audio)
  DSP tests compare stereo renders with their upstream implementations at
  the L6max defaults. For an emulator comparison, capture the stereo buffer
  at callback entry and again at return. Start a fresh reference render at
  the first callback after each processor initialization, with leading
  silence included, to match the clock and delay history.
- Catalog tests validate effect IDs, supported slots, AINR exclusion, package
  deduplication, and generated filenames.
- The `sd-effect-replacement-map` smoke case composes and loads a Velvet-only
  bundle, checks the router and selected implementation members, and observes
  custom DSP output while the mixer selects the matching slot.
  `fw-effect-replacement-map` runs the same steps with the map installed in
  firmware: Velvet output, the parameter editor, the dialog image and the
  stock rings after leaving the slot. Its effect observations bind to the
  firmware unit at its address and hash its code in the booted image.
- The generated `patches` suite covers all eight non-stock Room/Spring maps,
  alone and combined with every patch placement, in the SD bundle and in
  firmware (`patches-pairwise` covers each map and placement at least once).
  Each such case boots its composed SD bundle or patched firmware, checks
  the heap left with the effects loaded, selects Room and Spring in turn, and
  checks that each slot runs its assigned effect with output, or stock
  processing when unassigned; see
  [Patch combinations](testing.md#patch-combinations). A firmware map needs
  `knob-dialog` in firmware and an SD map needs it on the card. Stock/Stock
  has no replacement and remains the default firmware behavior.
- `sd-effect-replacement-plateau`, `sd-effect-editor-mode-restore` and
  `sd-effect-velvet-ring-scale` check the effects' editor behavior. Run them
  with:

  ```sh
  cargo l6test run --config config.toml --suite effect-replacement-matrix --model l6max --backend headless
  ```
- The packaged `gui-menu` case selects a Room and Spring implementation in the
  emulator workflow, checks the saved assignments and generated SD bundle, then
  removes the effect selection and verifies that the card and firmware are restored.

Memory ownership, callback timing, signal mapping, and audio quality are based
on L6max MAIN 1.10 emulator observations and still need hardware qualification.
Firmware-installed replacements have been run only in the emulator.
