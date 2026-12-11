# Linux

[Documentation index](../README.md)

The emulator host, QEMU board, firmware tools and patch builder run on Linux in
addition to macOS. macOS remains the reference environment for the native UI
and the app bundle. This page lists what was exercised on Linux and what was
not.

Commands run from the repository root. Package names are for Debian and
Ubuntu; the build was exercised on Ubuntu 26.04 x86_64.

## Prerequisites

| Purpose | Debian/Ubuntu packages |
| --- | --- |
| QEMU build and PulseAudio output | `clang build-essential pkg-config ninja-build python3 libglib2.0-dev libpixman-1-dev libfdt-dev libpulse-dev` |
| ALSA MIDI bridge (needed to compile `l6max-host`) | `libasound2-dev` |
| Native UI build (GPUI Wayland backend: fonts, keyboard) | `libfontconfig-dev libxkbcommon-dev` |
| Native UI at run time (GPUI loads these dynamically) | `libwayland-client0 libxkbcommon0 libfontconfig1 libvulkan1`, plus a Vulkan driver such as `mesa-vulkan-drivers` |
| MIDI inspection | `alsa-utils` (`aconnect`, `amidi`) |

```sh
sudo apt install clang build-essential pkg-config ninja-build python3 \
  libglib2.0-dev libpixman-1-dev libfdt-dev libasound2-dev libpulse-dev \
  libfontconfig-dev libxkbcommon-dev alsa-utils
```

`qemu-build` compiles QEMU with `clang` on Linux, as on macOS; set `CC` and
`CXX` to choose a versioned Clang such as `clang-21`. Optimized builds also need
`lld`; see [optimized builds](../development/tools/qemu-build.md#optimized-builds).

Also needed, as on macOS: Rust through rustup (`rust-toolchain.toml` selects
the toolchain), the pinned QEMU submodule, and a locally obtained stock
package listed in [model compatibility](model-compatibility.md). Add the
Thumb target to build patches with `rustup target add thumbv7em-none-eabihf`.

`python3-venv` was not required: QEMU's configure installs its vendored Meson
wheel into a non-isolated environment.

## Build

`cargo run -p l6max-gui` (or any binary) builds QEMU and unpacks a supported
L6 or L6max package on first use; the steps below are for doing it explicitly.
`qemu-build` fetches the pinned QEMU submodule (shallow) when it is missing;
`git submodule update --init emulator/qemu/upstream` does the same by hand.

```sh
cargo run -p l6fw -- unpack /path/to/L6max.bin unpacked
# For L6 instead, use /path/to/L6.BIN as the package path.
cargo run -p qemu-build
cargo run -p l6max-host -- --qemu emulator/qemu/build-source/build/qemu-system-arm \
  --volatile --seconds 10
```

The first Cargo build needs the network: the workspace includes the GUI crate,
whose pinned GPUI Git dependency must be fetched (`cargo fetch --locked`)
before any `cargo` command, including ones for tools that do not use GPUI,
resolves. After the fetch, `--offline` works. The default QEMU lookup of
`l6max-host` also checks `emulator/qemu/build-source/build/qemu-system-arm`,
so `--qemu` may be omitted after `qemu-build`.

`cargo run -p l6max-gui -- emulator/qemu/build-source/build/qemu-system-arm`
starts the native UI. It compiles on Linux, but see the limits below.
The GUI uses QEMU's PulseAudio backend for output by default; PipeWire's
PulseAudio compatibility service is also supported. Set `L6_AUDIODEV` or pass
`--audio-device` to choose another backend, including `driver=none,id=l6-audio`
for silence. Headless runs do not select an audio backend automatically. QEMU
must have been built with PulseAudio support; rebuild it after installing
`libpulse-dev` if an older build lacks the `pa` driver.

## Patch builder

`l6patch` needs no LLVM installation or environment variables on Linux.
It links with `rust-lld` and extracts symbols and the flat binary with
`llvm-nm` and `llvm-objcopy`, all from the active Rust toolchain (the
`llvm-tools` component, which `rust-toolchain.toml` requests). Resolution order
for each tool is the `L6_LD_LLD`, `L6_LLVM_NM` or `L6_LLVM_OBJCOPY` variable, an
existing Homebrew LLVM path, then the toolchain's copy. The linker affects the
payload bytes: knob-dialog is 8,012 bytes with Homebrew LLVM and 8,004 with
`rust-lld`; both pass the same checks, but outputs are only byte-comparable
within one toolchain.

## MIDI ports

With `--usb`, the host creates one ALSA sequencer client with three duplex
ports for the USB MIDI cables. The detected MAIN firmware selects its client
and endpoint names:

- L6: client `L6 Emulator`; `L6 MIDI I/O Port (Emulator)`,
  `L6 Mixer Control Port (Emulator)`, and `for L6 Editor Port (Emulator)`.
- L6max: client `L6max Emulator`; `L6max MIDI I/O Port (Emulator)`,
  `L6max Mixer Control Port (Emulator)`, and `for L6 Editor Port (Emulator)`.

A separate client exposes a fourth port for the physical MIDI IN/OUT
(DIN/TRS) jacks, named `L6 MIDI In/Out Port (Emulator)` or
`L6max MIDI In/Out Port (Emulator)`; see
[the DIN MIDI section](../emulator/usb.md#physical-midi-inout-dintrs-jacks).
It exists regardless of USB mode, since it models a different peripheral.

The three USB cable ports exist while the guest is in normal (MIDI) USB mode
and are removed in USB File Transfer mode or on shutdown. Inspect and connect
them with:

```sh
aconnect -l
amidi -l          # raw MIDI devices only; sequencer ports appear in aconnect
aconnect 'L6 Emulator:1' 'Your Synth:0'   # L6
# For L6max, use: aconnect 'L6max Emulator:1' 'Your Synth:0'
```

Opening `/dev/snd/seq` requires membership of the `audio` group on many
distributions (`sudo usermod -aG audio "$USER"`, then log in again).

## Checks

```sh
cargo run -p l6patch -- firmware unpacked firmware-knob-midi --patch knob-dialog --patch midi-sync
cargo run --offline --locked -p l6test -- run --case knob-dialog --model l6max --config config.toml
```

These cases use the QEMU binary and patched firmware pinned in
`config.toml`. The direct USB case runs without the host MIDI service; the
native case exercises ALSA and checks the model's configured MIDI-sync reply
map.

## AppImage

CI builds `L6max-Emulator-x86_64.AppImage` (see [CI and releases](../development/ci.md)).
Locally, after `qemu-build`:

```sh
cargo run -p linux-package -- emulator/qemu/build-source/build/qemu-system-arm \
  --debug --appimagetool /path/to/appimagetool --runtime /path/to/runtime-x86_64
```

Without `--appimagetool` it only assembles `emulator/dist/L6max-Emulator.AppDir`.
The AppImage bundles the GUI, the custom QEMU and the few libraries a typical
system may lack (GLib, PCRE2, libfdt, libatomic on Ubuntu). It leaves the C
library, graphics (Vulkan, GL, DRM), display-server and ALSA libraries to the
host, so it needs a Wayland desktop session (the X11 backend is not enabled), a Vulkan driver, PulseAudio client libraries, and a C library
at least as new as the build image's. Firmware is never bundled; select your
package at first launch. User data lives in `$XDG_DATA_HOME/l6max-emulator`
(default `~/.local/share/l6max-emulator`). Every bundled library is traced to a
Debian package and listed in `usr/share/l6max-emulator/native-dependencies.json`;
packaging fails for a library of unknown origin.

## Native UI

`cargo run -p l6max-gui` needs a Wayland session (`WAYLAND_DISPLAY`, or
`$XDG_RUNTIME_DIR/wayland-0`) and exits with a message when there is none; the
X11 backend is not enabled. GPUI also requires the compositor to advertise a
`wl_seat`, so Weston's headless backend (no input devices) crashes it, while sway
with `WLR_BACKENDS=headless` works for automated checks. The build needs
`libfontconfig-dev` and `libxkbcommon-dev`, as GPUI does everywhere.

## Verified and not verified

Verified on Ubuntu 26.04 x86_64 unless otherwise noted:

- QEMU 11.1.2 builds from the pinned submodule with the custom board.
- `l6fw`, `l6patch`, `l6max-host` and the GUI crate build; the host test
  suite, including the MIDI bridge and FAT-volume tests, passes.
- The macOS back end and shared smoke MIDI client type-check for `aarch64-apple-darwin`
  from Linux (`cargo check`; not linked or run).
- The headless host boots the stock firmware; the `knob-dialog` smoke case passes on a
  patched image.
- On CachyOS x86_64, the GUI connected a 48 kHz stereo stream to PipeWire's
  PulseAudio service. This checked the connection, not audible playback, waveform
  fidelity or underruns.
- The `l6test` driver through live ALSA ports passes on a knob+midi-sync image: knob CC,
  host CC to the LED ring, 80 replies to CC 127, and the ports disappear on
  shutdown. The same check passes in direct USB mode, and on the stock image
  the sync check receives 0 replies.
- `linux-package` builds the AppDir and an AppImage with pinned tools. Its checks
  show the bundled QEMU runs with only bundled and host libraries and lists
  `l6max-main`, in the AppDir and in the extracted AppImage.

Not verified:

- The native UI opens under a headless sway (wlroots) compositor with software
  Vulkan, and shows the firmware screen on a real Wayland desktop. Not
  exercised: mouse and keyboard input, scaling, the aspect-ratio constraint
  (macOS-only code) and firmware import dialogs, and none of it from the
  AppImage.
- Publishing a release (the tag-triggered upload) has not run for the Linux
  artifact; the build, AppImage and source collection have run on a hosted
  runner.
- Running the AppImage on other distributions, and X11-only sessions, which the Wayland-only build does not support.
- macOS regressions: macOS code paths were only type-checked, not run.
