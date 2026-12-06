# Fixed native 44.1 kHz audio

An experimental MAIN 1.10 patch for L6 and L6max. It selects the stock
44.1 kHz audio PLL at boot and exposes only 44.1 kHz over USB. The mixer
and USB use stock handoffs with no added real-time sample-rate converter.
This is an alternative to the host-selectable USB patch, not a companion
to install with it.

New SD recordings use 44.1 kHz float WAVs. The recorder plays native
tracks and skips tracks at other rates. Sound pads assign and play
supported 44.1 kHz WAVs without rewriting or resampling the file. Use a
separate card or copies of your media while testing. The fixed-rate
profile does not migrate existing 48 kHz projects or convert non-native
pad files. Convert pad samples to 44.1 kHz before assigning them, or
use the host-selectable patch if you need stock SD media compatibility.

The recorder, pads and USB paths have emulator coverage only. Effects
timing, recorder editing workflows such as overdub and bounce, physical
analog I/O, and Akai MPC operation are not qualified.

## Build and check

Use an unpacked stock MAIN 1.10 update and an empty destination path.

```sh
cargo l6patch firmware "$stock" "$output" --patch native-44k1-audio
cargo l6test run --case 'native-44k1-*' --model all --backend headless
```

QEMU's direct MAIN boot uses the nominal SAI route with a 32× divide
from the programmed PLL in the stock MAIN PLL mode. This is an
emulator clock model, not a physical clock measurement.
