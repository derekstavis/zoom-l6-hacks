# Create a firmware patch

Start with an observable change on a specific model and stock revision.
Describe the input, the expected output, and how you will tell whether
the patch caused it. Use the [model compatibility guide](../guides/model-compatibility.md)
to select stock firmware and the [subsystem references](../README.md#emulator-and-firmware-references)
to find existing evidence. Keep the locally supplied packages in
`config.toml`, using the [example](../../config.example.toml) for its layout.

## Scaffold the package

Run from the repository root. Replace the names and GitHub author in these
examples with your patch's identity.

```sh
cargo l6patch new channel-action --author YOUR_GITHUB_USER
cargo l6patch new card-action --delivery module --requires dialog
cargo l6patch new preferences-menu --requires config --requires menu
cargo l6patch new efx-room-demo --effect --author YOUR_GITHUB_USER
```

See the [scaffold command reference](tools/l6patch.md#scaffold-a-patch) for
the defaults and starter files. Supply a GitHub author before publishing.

Use firmware delivery for a firmware-only hook or a patch that needs to
change firmware layout. Use module delivery for a patch that fits the
loader's [dynamic hook and memory rules](patch-api.md). Choose both only
when the same behavior can work in both build modes. Effects use the shared
L6max router and the Room or Spring slots. Read the
[effect contract](effect-replacements.md) before choosing controls, allocating
workspace, or implementing callbacks.

## Observe the stock behavior

| Question | Tool |
| --- | --- |
| What does the currently running guest do when I use a control? | Start the emulator with `--control-socket` and inspect it with [`l6ctl`](tools/l6ctl.md). |
| What happens in a fresh guest when I replay a short sequence? | Run an [`l6dbg` recipe](tools/l6dbg.md) with disposable state and a new log directory. |
| Can I assert this behavior after every change? | Use a named [`l6test` scenario](tools/l6test.md) with a state spec, card spec, and typed assertions. |

Follow the diagnostic walkthrough to [inspect a running emulator](diagnostics.md#inspect-a-running-emulator)
or [record a fresh L6 startup](diagnostics.md#toml-observation-recipes).
Run the same observation before and after the change, using disposable state.

Use `--patch NAME` for a local static build when testing compatible stock
firmware. For unpublished SD work, build the module with `l6patch module`,
install the Patch loader with `l6patch firmware --loader`, then stage the
module under `PATCHES/` on a disposable card. The generated development notes
show the correct build command. For repeatable SD coverage, see the
[installation fixtures](testing.md#local-configuration-and-case-files)
and start from an existing case for that delivery path.

## Implement and qualify

1. Reuse the [Rust patch API](patch-api.md) and existing model-specific bindings.
   Declare newly verified firmware facts once in `patches/api/firmware/` for
   the applicable model and revision, typed as the
   [firmware declarations guide](patch-api.md#firmware-declarations) describes,
   and keep the patch's own state and choices in the patch. Record the
   evidence behind a hook and preserve the stock continuation where the hook
   contract calls for it.
2. Build the patch with [`l6patch`](tools/l6patch.md#firmware-and-sd-modules)
   and review `patch.json` for the selected members, firmware identity,
   placement, hook guards, and memory usage. Before combining patches, check
   shared resources such as RAM, heap, locks, and callbacks. For large fixed
   buffers in firmware-installed patches, use [`static_buffers!`](patch-api.md#boot-reserved-static-buffers).
   Measure heap use under the intended workload with the [patch resource checks](testing.md#patch-resource-checks).
3. Add a named case under the patch's `tests/emulator/cases/`. Reuse fragments,
   isolate persistent state, and use a meaningful assertion after readiness.
   If the feature changes the OLED, compare the rendered image with
   `expect-display-image` and review the reference. Confirm that the assertion
   can distinguish stock behavior from the intended feature.
4. Run `cargo l6test list`, then `cargo l6test run --case CASE --model MODEL` for
   each model the patch changes. Replace the uppercase placeholders with a case
   ID and `l6` or `l6max`. Follow the [test strategy](testing.md#test-strategy)
   for broader cases. Inspect `results.json` and record the artifact identities
   and outcomes in the PR validation comment. A diagnostic observation and an
   emulator pass carry different evidence from a physical-device check.

## Document and publish

Describe the patch's behavior, supported mixers, usage, and user-facing limits
in its `README.md`. Link to `docs/development.md` for the matching firmware
hashes, build steps, resource use, persistence, and validation. Record emulator
and physical-device results with their respective scope.

Review the scaffold against the final implementation. Remove unused starter
files, examples, and temporary generator output before submitting the patch.
Keep the source and linker scripts used by the supported build modes.

Review the [catalog metadata](../../patches/README.md#catalog-metadata) before
publishing. Registering an effect also adds it to the catalog's effect assignment
matrix. Follow the [prebuilt and accounting workflow](testing.md#generated-patch-matrix)
for changes to shipped artifacts or measured workloads.
