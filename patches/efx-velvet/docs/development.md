# Velvet Noise — development notes

[User guide](../README.md)

This package contains the Velvet Noise Decorrelator DSP implementation, its
parameter editor, and its effect metadata. The effect composer links it into an
SD bundle only when Velvet is assigned to the stock Room or Spring slot. It
exposes state initialization and sample processing to the shared effect router,
and owns its encoder map, ranges, display values, and DSP updates. It is a
build-time component and is not a separately installed SD file. The package
depends on `knob-dialog` for parameter display.

## DSP tests

Run the host-side DSP unit tests with:

```sh
cargo test --manifest-path patches/efx-velvet/tests/Cargo.toml
```

## Reference audio

The stereo test checks eleven one-second windows captured from the
[original Velvet VST3 processor](https://github.com/115dkk/Velvet-Noise-Decorrelator-VST3/tree/a391a12a0b96b190a05cd7cefa25becf4f31660c).
Separate left and right impulses exercise the full delay range. Independent
signals then span two dynamic filter changes at the default 48 kHz settings.
To compare every sample against a fresh render, run these commands from the
repository root on a little-endian host.

```sh
scratch=$(mktemp -d)
src="$scratch/velvet-src"
git clone https://github.com/115dkk/Velvet-Noise-Decorrelator-VST3.git "$src"
git -C "$src" checkout --detach a391a12a0b96b190a05cd7cefa25becf4f31660c
clang++ -std=c++17 -O2 -ffp-contract=off -I"$src/include" \
  patches/efx-velvet/tests/reference.cpp "$src/src/processor.cpp" -o "$scratch/velvet"
L6_VELVET_REFERENCE="$scratch/velvet" cargo test \
  --manifest-path patches/efx-velvet/tests/Cargo.toml velvet_stereo_render
```

For a captured effect send, include all frames from initialization to preserve
the renewal clock. Use interleaved stereo float32 files, or omit `--stereo`
to send a mono file to both inputs.

```sh
"$scratch/velvet" --stereo < send.f32 > expected.f32
cmp expected.f32 wet.f32
```

The upstream float processor accumulates in double precision and rounds at
output. Velvet uses the same precision and dry/wet amount control. It retains
the mixer's live edit ramps and incremental bank builds. The reference runs
with fixed controls.
