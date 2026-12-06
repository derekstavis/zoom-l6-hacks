# Fixed native 44.1 kHz audio

An experimental MAIN 1.10 clock-path patch for L6 and L6max. It selects
the existing firmware's 44.1 kHz PLL preset when starting the audio engine
and reports only 44.1 kHz to the USB host. The mixer and USB use stock
audio handoffs with no added real-time sample-rate converter. This is an
alternative to the host-selectable USB patch, not a companion to install
with it.

This prototype covers the clock and USB path. Recorder file headers and
playback, pad import and playback, DSP timing, analog I/O on hardware and
Akai MPC operation are not qualified. Use disposable emulator media or
no SD card, and do not use this build to make or play back recordings.

## Build and check

Use an unpacked stock MAIN 1.10 update and an empty destination path.

```sh
cargo l6patch firmware "$stock" "$output" --patch native-44k1-audio
cargo l6test run --case native-44k1-audio --model all --backend headless
```

The smoke case checks boot and the in-memory USB clock state. It does not
test sustained streaming. The QEMU MAIN board uses its existing nominal
SAI route with a 32× divide from the programmed PLL when the stock PLL
configuration is present. This approximation leaves unrelated clocks
unchanged and is not a measurement of the physical board's clock routing.
