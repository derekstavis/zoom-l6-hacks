# Maintaining L6 and L6max firmware support

[Supported packages](../guides/firmware-packages.md) ·
[Firmware changelog](../firmware/changelog.md) · [Testing](testing.md)

Maintain one qualified stock MAIN revision per model. Use this workflow
when either L6 or L6max gets a firmware update. Keep the other model on its
supported package as a control when changing shared code.

## Compare and port a release

1. Obtain the official package and release notes for the model. Unpack the
   supported package and the candidate locally. Compare the package and
   component hashes, MAIN and panel versions, load addresses, startup
   copy/zero tables, resource regions, and installed NOR layout. Verify a
   lossless round trip for the candidate package.
2. Recheck the model's firmware declarations, hook windows, RAM fields,
   settings catalog, diagnostic guards, and Editor session against the
   new MAIN. Reuse verified byte-identical components. When an observation
   depends on the previous revision, recheck it before carrying it forward.
3. Update the supported MAIN identity and generated update version in
   [`l6fw`](../../tools/l6fw/src/package.rs). Keep the generated version above
   stock. Update the matching
   [bindings](../../patches/api/firmware/),
   [settings catalog](../../tools/l6nor/catalog/), and any affected cases
   or fixture specs. Rebuild QEMU when the board or mapping changes.
4. Update the [supported package table](../guides/firmware-packages.md) and
   [changelog](../firmware/changelog.md) for that model. Record release
   differences and compatibility changes in the changelog. Keep active
   subsystem docs scoped by model, with a revision where a value or
   behavior depends on it. Keep superseded observations in Git history.

## Qualify the affected paths

Configure both stock packages in the ignored `config.toml`. Use disposable
media and state to exercise fresh boot and to test from a prepared configuration.
When retaining older saved states, also verify what boots from an existing
state and what the installer preserves on upgrade.

| Coverage | LiveTrak L6 | LiveTrak L6max |
| --- | --- | --- |
| Startup and panel | Panel sweep, mode and recorder lamps, six encoder rings | First-boot OLED prompts, recorder screen, eight encoder rings |
| Persisted settings | Resource NOR, including both settings banks beyond the packaged payload | MAIN NOR, including calibration and settings banks beyond the application region |
| Firmware installation | Matching stock package through the replacement installer and the patched MIDI update | Update confirmation, package rejection, valid installation, and the patched knob and MIDI updates |
| Host and patch behavior | Editor session, mapped DIN input, recorder and pads, native and browser builds, and SD loading | Editor session, OLED menu and popup checks, recorder and pads, native and browser builds, and SD loading |

The model-specific installer paths are documented in
[firmware update behavior](../firmware/updates.md). Use the test catalog and
the [test strategy](testing.md#test-strategy) to select the affected
behavior. The existing `firmware-update` and `patched-update` campaigns
exercise each model's update path. `wasm-patch` covers browser/native parity,
and `sd-matrix` covers SD module delivery.

Regenerate the browser templates and hosted SD modules. Run the accounting
checks and refresh measurements when the published assets or workloads
change. Follow the [generated patch matrix](testing.md#generated-patch-matrix)
for the commands. A change to a shared patch layer or the emulator board
requires the [deep tier](testing.md#tiers).

Include the validation results, firmware and executable identities, and
remaining failures in the PR. Keep raw artifacts local. Use the checked-in
cases and the published accounting data for repeatable coverage.
