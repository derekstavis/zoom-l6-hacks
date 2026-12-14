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
cargo l6patch new channel-action --model both --delivery firmware --author YOUR_GITHUB_USER
cargo l6patch new card-action --model l6max --delivery module
cargo l6patch new shared-action --model l6 --delivery both
cargo l6patch new efx-room-demo --effect --author YOUR_GITHUB_USER
```

The default is firmware delivery on both models. The effect option targets
an L6max SD module and uses the package name without the optional `efx-`
prefix as its effect ID. The scaffold creates `package.toml`, a README,
development notes with build commands, and separate payload directories for
the selected models. Firmware builds also get a linker script. Supply a
GitHub author before publishing. A normal scaffold has no hooks. An effect
scaffold has the required callbacks and emits a silent wet signal until you
implement its DSP.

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

For example, start stock or patched firmware with a disposable GUI session.
Pick a fresh socket path and run the second command from another process.

```sh
cargo run --offline --locked -p l6max-gui -- --volatile --model l6max --control-socket /tmp/l6-patch-dev.sock
cargo l6ctl --socket /tmp/l6-patch-dev.sock info
```

For a repeatable stock observation, the example recipe captures the L6
startup panel state and a short trace. Use the repository's QEMU build,
an unpacked L6 stock package, and a fresh log directory.

```sh
cargo run --offline --locked -p l6dbg -- tools/l6dbg/example.toml \
  --volatile --qemu /path/to/qemu-system-arm \
  --firmware-dir /path/to/unpacked-l6 --logs /tmp/l6-patch-stock
```

Use `--patch NAME` for a local static build when testing compatible stock
firmware. For unpublished SD work, build the module with `l6patch module`,
install the Patch loader with `l6patch firmware --loader`, then stage the
module under `PATCHES/` on a disposable card. The generated development notes
show the correct build command. For repeatable SD coverage, see the
[installation fixtures](testing.md#local-configuration-and-case-files)
and start from an existing case for that delivery path.

## Implement and qualify

1. Reuse the [Rust patch API](patch-api.md) and existing model-specific bindings.
   Declare newly verified addresses once in `patches/api/firmware/` for the
   applicable model and revision. Record the evidence behind a hook and
   preserve the stock continuation where the hook contract calls for it.
2. Build the patch with [`l6patch`](tools/l6patch.md) and review `patch.json` for
   the selected members, firmware identity, placement, hook guards, and memory
   usage. A successful build proves that the checked layout and guards matched.
3. Add a named case under the patch's `tests/emulator/cases/`. Reuse fragments,
   isolate persistent state, and use a meaningful assertion after readiness.
   If the feature changes the OLED, compare the rendered image with
   `expect-display-image` and review the reference. Confirm that the assertion
   can distinguish stock behavior from the intended feature.
4. Run `cargo l6test list`, then `cargo l6test run --case CASE --model MODEL` for
   each model the patch changes. Replace the uppercase placeholders with a case
   ID and `l6` or `l6max`. Follow the [test strategy](testing.md#test-strategy)
   for broader cases. Inspect `report.json` and record the artifact identities
   and outcomes in the PR validation comment. A diagnostic observation and an
   emulator pass carry different evidence from a physical-device check.

Scaffolds are experimental with firmware browser and package publication
disabled. Keep unfinished work local while collecting evidence. Registering an
effect also adds it to the catalog's effect assignment matrix.
Use the [prebuilt and accounting workflow](testing.md#generated-patch-matrix)
before publishing changes that affect shipped artifacts or measured workloads.
