# Plateau Plate — development notes

[User guide](../README.md)

This package contains the Plateau Plate Reverb DSP implementation, its
parameter editor, and its effect metadata. The effect composer links it into an
SD bundle or an L6max firmware effect unit only when Plateau is assigned to the
stock Room or Spring slot. It
exposes state initialization and sample processing to the shared effect router,
and owns its encoder map, ranges, display values, and DSP updates. It is a
build-time component and is not a separately installed SD file or patch. The package
depends on `knob-dialog` for parameter display.

## DSP tests

Run the host-side DSP unit tests with:

```sh
cargo test --manifest-path patches/efx-plateau/tests/Cargo.toml
```

## Reference audio

The stereo regression renders two seconds of separate impulses, a broadband
burst and the reverb tail. It checks four half-second fingerprints from
[PlateauNEVersio](https://github.com/digitalartifactmusic/PlateauNEVersio/tree/4218b072e7420dd788cd3c98c36b3eba445f8886).
The live Predelay regression advances the control from 10 ms to 12 ms
during silence and compares the stereo response after the crossfade.
To compare every sample against a fresh render, run these commands from the
repository root with Clang installed.

```sh
scratch=$(mktemp -d)
src="$scratch/PlateauNEVersio"
git clone https://github.com/digitalartifactmusic/PlateauNEVersio.git "$src"
git -C "$src" checkout --detach 4218b072e7420dd788cd3c98c36b3eba445f8886
printf '#define DSY_SDRAM_BSS\n' > "$scratch/daisy_versio.h"
touch "$scratch/daisysp.h"
clang++ -std=c++17 -O2 -ffp-contract=off -I"$src" -I"$scratch" \
  patches/efx-plateau/tests/reference.cpp "$src/Dattorro.cpp" \
  "$src/dsp/delays/InterpDelay.cpp" -o "$scratch/plateau"
L6_PLATEAU_REFERENCE="$scratch/plateau" cargo test \
  --manifest-path patches/efx-plateau/tests/Cargo.toml plateau_stereo_render
```

The host adapter runs the original Dattorro engine at the L6max defaults.
It sets the tank, filters and modulation clocks to 48 kHz, uses the mixer's
9,121-sample predelay ring, and opens the Versio startup mute on cleared
memory. Its wet output includes the engine's 0.5 gain. The mixer handles
the dry signal and return level. The port retains the mixer's live control
ramps and freeze behavior.

For a captured send, replay the blocks the DSP processed from initialization,
including leading silence, to preserve the modulation phase. Restart the
reference after every effect reinitialization. The renderer reads and writes
raw little-endian float32 audio on a little-endian host. Use `--stereo` for
interleaved left and right inputs or omit it to feed one mono signal to both
inputs. Output is interleaved stereo.

```sh
"$scratch/plateau" --stereo < send.f32 > expected.f32
cmp expected.f32 wet.f32
```

For a live Predelay comparison, leave the send silent from initialization
through the knob turn and the 64-frame crossfade. Use the applied value
for the full upstream render to preserve the modulation phase.

```sh
"$scratch/plateau" --stereo --predelay-ms 12 < send.f32 > expected.f32
cmp expected.f32 wet.f32
```
