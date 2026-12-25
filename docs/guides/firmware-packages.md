# Firmware packages

[Documentation index](../README.md)

`l6fw` detects and extracts the observed L6 and L6max package layouts, then
repackages unchanged components without changing their offsets. Supply firmware
locally; neither packed nor extracted manufacturer firmware is distributed here.

## Supported input

| Model | Stock MAIN | Panel | Default patched update | Package size | Board mask |
| --- | --- | --- | --- | --- | --- |
| L6 | 1.20 (`0120`) | 1.00 (`0100`) | 1.25 (`0125`) | `0x395200` | `0x01` |
| L6max | 1.10 (`0110`) | 1.00 (`0100`) | 1.15 (`0115`) | `0x1a8200` | `0x40` |

| Model | Artifact | SHA-256 |
| --- | --- | --- |
| L6 | Stock update package | `0517813eca54f29f6bb70d2010d9b34642c16613bea3e7c8c9e6d73bf1c5ba60` |
| L6 | Stock MAIN | `23a81cc8b0a6bcf4497b50c95c6fcaa9fc9b4d4411b2faf08771029e7aada07d` |
| L6max | Stock update package | `4e20f92c9c5131ed082c0feec2b2d7d0445fb576296f11f6dace56a4fc0c9b47` |
| L6max | Stock MAIN | `980d92272c1f84bed200b4d2f83575202f6a00082c928d99b9e8b53af8d44461` |

The package tool validates the model header, observed package table, image
boundaries, trailers, Cortex-M vectors and MAIN payload byte-sum checksum for
these two layouts. L6 MAIN loads at `0x80001000` and L6max MAIN at `0x80000000`.

The emulator accepts either package, and its QEMU board detects the MAIN base
from the reset vector in the extracted image. The [compatibility guide](model-compatibility.md)
tracks the simulator, update, and patch support boundaries.

## Extract and verify a lossless round trip

From the repository root, use new output paths:

```sh
cargo run -p l6fw -- unpack /path/to/L6.BIN unpacked-l6
cargo run -p l6fw -- repack unpacked-l6 L6-repacked.BIN
cmp /path/to/L6.BIN L6-repacked.BIN

cargo run -p l6fw -- unpack /path/to/L6max.BIN unpacked-l6max
cargo run -p l6fw -- repack unpacked-l6max L6max-repacked.BIN
cmp /path/to/L6max.BIN L6max-repacked.BIN
```

A matching `cmp` exits successfully with no output. The extracted directory
contains executable main and panel images, headers, trailers, reserved bytes, and
`manifest.json` with original hashes. Repacking reports changed components;
the original input is never modified.

For unchanged stock components, adding `--recompute-checksum` should also
produce a byte-identical package. The `l6fw` test suite exercises synthetic
round trips for both models.

## Repack modified components

```sh
cargo run -p l6fw -- repack /path/to/modified-components L6max-modified.bin --recompute-checksum
```

The tool preserves component layout. Main firmware can grow within its
existing slot using the supported length records and padding rules; other
layout/length changes are rejected. See the
[package implementation](../../tools/l6fw/src/package.rs) for enforced constraints.

The big-endian word at file offset `0x1fc` is the MAIN payload byte-sum checksum.
Plain repacking preserves it; `--recompute-checksum` regenerates it after edits.
This is an integrity check and does not sign firmware. No signature check was
identified in the application routines; the missing main bootloader may apply
additional checks. See the [update map](../firmware/updates.md#checksum-and-signing).

The eight-byte panel trailer contains the little-endian image length and ASCII
version. For the inspected packages, L6 uses offset `0x2951f8` and length
`0x3480`; L6max uses offset `0x1a71f8` and length `0x3ad8`. Both report panel
version `0100`. The NOR comparison at `0x1f6ffc`, panel flash version at
`0x08003ffc`, and UART programming sequence below the
[update reference](../firmware/updates.md) are L6max findings.

## Limits

- The replacement installer handles the supported L6 and L6max layouts.
  Consult the [patch catalog](../../patches/README.md) for the native and
  browser patch selections for each model.
- A valid byte-sum checksum does not establish bootloader acceptance.
- Hardware installation of the corrected knob payload does not establish
  acceptance of arbitrary modifications or interrupted-update recovery.
- Generated binaries, manifests, and derived firmware contents stay local in
  ignored directories.

The L6 package's trailing resource bytes are written as `resource_region.bin`
and preserved as-is. The corresponding L6max reserved region remains in its
existing padding segment. The model field in each generated manifest is checked
against its format before repacking.
