# `l6patch`

`l6patch` is the patch tool. It builds patched firmware and SD modules from an
unpacked stock update package (`l6fw unpack`), lists the patch catalog, and
regenerates the prebuilt files. It never edits its input.

```sh
cargo l6patch firmware STOCK_DIR OUTPUT_DIR [--patch NAME]... [--effect SLOT=ID]... [--version DIGITS]
cargo l6patch firmware STOCK_DIR OUTPUT_DIR --loader [--patch NAME]... [--effect SLOT=ID]...
cargo l6patch module STOCK_DIR OUTPUT_DIR [--patch NAME]... [--effect SLOT=ID]...
cargo l6patch catalog [--model l6|l6max] [--format text|json]
cargo l6patch new NAME [--model l6|l6max|both] [--delivery firmware|module|both] [--effect] [--requires PACKAGE]...
cargo l6patch prebuilt [--config PATH | --l6max DIR --l6 DIR] [--check]
```

`cargo l6patch` runs the workspace build offline and locked; outside a
prepared checkout, use `cargo run -p l6patch -- …`.

## Build prerequisites

The repository pins the Rust toolchain, `rust-src`, and `llvm-tools`.
Install the firmware target with `rustup target add thumbv7em-none-eabihf`.
For the linker, symbol reader, and object copier, the builder checks the
`L6_LD_LLD`, `L6_LLVM_NM`, and `L6_LLVM_OBJCOPY` overrides, then Homebrew LLVM
when available, then the active Rust toolchain. Use the same toolchain when
comparing payload bytes.

## Scaffold a patch

`cargo l6patch new NAME` creates an experimental package under `patches/` with
a manifest, README, build notes, and a payload directory per selected model.
The default is a regular firmware patch with no hooks. Firmware delivery gets
a linker script. Without `--model`, the scaffold targets every model that
supports the selected delivery and dependencies.

`--effect` creates an L6max SD module in the `effects` category. It removes an
optional `efx-` prefix from the effect ID and supplies callbacks with silent wet
output. The effect router's dialog dependency is included automatically.

Repeat `--requires PACKAGE` to pin and bundle patches from the local catalog.
Use the full package name or one of these library aliases.

| Alias | Package | Supported delivery |
| --- | --- | --- |
| `dialog` | [Knobs on display](../../../patches/knob-dialog/README.md) (`knob-dialog`) | L6max firmware and SD module |
| `config` | [Config loader](../../../patches/config-loader/README.md) (`config-loader`) | L6max firmware |
| `menu` | [Custom menus](../../../patches/menu-loader/README.md) (`menu-loader`) | L6max firmware |

The command checks transitive library requirements before creating files.
An explicit model must support every selected dependency for every requested
delivery mode.

`--author` sets the GitHub author, and `--category` selects `display`,
`midi`, `effects`, `audio`, or `system`. Existing directories are preserved. The
[patch authoring guide](../creating-a-patch.md) describes the workflow from
scaffold through emulator qualification.

## Firmware and SD modules

`firmware` writes an update package with the patches applied. With `--loader`
it also installs the experimental Patch loader, which loads SD modules at
startup. `module` writes one composed SD module under `PATCHES/`. Both write a
`patch.json` report. A firmware build's report also records the payloads'
`layout`, which the [high-level emulator](l6-host-hle.md#patches-run-as-themselves) reads.

On L6max, `--effect room=velvet` assigns a custom effect to a stock effect
slot, in either command. A firmware build compiles the effect router, the
assigned effects and `knob-dialog` into one resident unit named
`effect-replacements`; its report entry lists the `members`, the assignments,
the exports and the writable range. See
[effect replacements](../effect-replacements.md#composition-and-runtime).
Effect packages are installed only through `--effect`, not by name with
`--patch`.

A plain `firmware` build without `--patch` or `--effect` selects
`knob-dialog` on L6max and `midi-sync` on L6. A `firmware --loader` build without `--patch` selects
only the loader. Repeat `--patch` to combine compatible patches. Use a new
output directory. The firmware package version defaults to `0125` on L6 and
`0115` on L6max. Override it with `--version` and exactly four digits. For
manual repacking after a payload edit, see [`l6fw repack`](l6fw.md).

The tool checks package model and revision guards before writing. Read the
individual patch guide for model support, behavior, and validation commands.

Payloads are compiled `no_std` Rust using the shared firmware bindings and
hook macros. See the [Rust patch payload API guide](../patch-api.md) for the
function attributes and shared hook catalog used by the static builder and the
Patch loader.

`l6patch` compiles each payload and the browser patcher fills a template, but
both hand the results to `patch_core::compose`. It chains hooks that share a
site in patch order, ending in the Patch loader's handler when there is one;
places each payload; links the identity ring; and grows the image to the
loader's reserve when present. Static payloads take `PAYLOAD_BASE` from the
builder. On [L6](../../emulator/storage.md#l6-120-main-growth), placement starts at the stock MAIN end rounded up to a 16-byte
boundary and consumes erased package padding. See the [L6max layout](../../emulator/storage.md#l6max-110-main-growth)
for its fixed starting address. `l6fw::replace_main` writes the longer MAIN
into the package.

## Catalog

`cargo l6patch catalog` lists packages and installation methods. The kind
column marks the effect router and effect implementations as `effect`; they
are installed with `--effect SLOT=ID`, not `--patch`. Use
`--model l6` or `--model l6max` to filter packages and profiles.
`--format json` exports the catalog used by the website.

## Prebuilt files

The browser patcher's templates (`tools/patch-wasm/templates/`) and the
SD modules the website and the emulator serve (`web/public/loadable-patches/`)
are committed, generated files. `cargo l6patch prebuilt` regenerates both from
the stock packages in `config.toml` `[firmware]`, which it unpacks itself; pass
`--l6max DIR --l6 DIR` to use folders you already unpacked. Do not edit the
generated files by hand.

Each template is a payload with every byte copied from the firmware removed;
its metadata records which firmware addresses fill them. The browser fills them
from the package the user uploads. For every template, `prebuilt` checks that
filling it from the real firmware rebuilds the native payload byte for byte, so
no Zoom bytes are committed.

The templates manifest also records `payload_lengths`: the native payload
length of every selection each model can install in firmware. A payload's
length does not depend on its base, and `prebuilt` fails if any template
disagrees. The case generator uses these lengths to leave out combinations
that exceed the model's resident limit after including the Patch loader.

See the [prebuilt artifact workflow](../testing.md#generated-firmware-and-sd-artifacts)
for source fingerprints and validation.
