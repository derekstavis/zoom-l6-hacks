# Zoom LiveTrak L6 / L6max Toolkit

Build and install firmware patches, run the original firmware in an emulator,
and inspect how the Zoom LiveTrak L6 and L6max work. The toolkit includes a
browser patcher, Rust command-line tools, and a native mixer interface for
macOS and Linux.

| Start here | What you can do |
| --- | --- |
| [Browser patcher](https://l6-patches.stavis.me/) | Choose patches for your model and build an update or SD card bundle in your browser. The firmware stays on your computer. |
| [Patch catalog and developer guide](patches/README.md) | Explore available patches, author a patch with the shared Rust API, and build it into firmware or a loadable SD module. |
| [Emulator downloads](https://github.com/derekstavis/zoom-l6-hacks/releases) | Get the native app for macOS or Linux. |
| [Tool index](docs/development/tools.md) | Inspect and repack firmware, create SD card images, work with saved settings, and control or inspect a running emulator. |

## Firmware patching

The [patch catalog](patches/README.md) documents model support and installation
methods. Patches include [MIDI mixer state](patches/midi-sync/README.md),
[MIDI recording](patches/midi-recorder/README.md),
[44.1 kHz audio](patches/rate-44k1hz/README.md), and
[Knobs on display](patches/knob-dialog/README.md) for L6max. The
[Patch loader](patches/patch-loader/README.md) loads compatible modules from
the SD card. See [firmware packages](docs/guides/firmware-packages.md) for
supported stock versions and [`l6patch`](docs/development/tools/l6patch.md) for
the native build commands.

For a new patch, start with the [Rust patch API](docs/development/patch-api.md),
then use [`l6test`](docs/development/testing.md) to check it against the matching
firmware. The [firmware reference](docs/firmware/README.md) describes patch
contracts, update behavior, and MIDI protocols.

## Emulator

![Native emulator showing the firmware's Date/Time screen](docs/images/emulator.png)

The emulator runs both models' original firmware on a custom QEMU board, with
native panel controls, firmware-rendered OLED output on L6max, and modeled
indicators on both units. You can play assigned sound pads and SD recordings,
feed WAV files into mixer channels, and record to a virtual SD card. Both
models have direct USB audio tests with a diagnostic host. The app exposes
the firmware's MIDI ports through CoreMIDI or the ALSA sequencer. See the [audio reference](docs/emulator/audio.md)
and [USB coverage](docs/emulator/usb.md) for the supported paths and limits.

For a packaged build, open the app and choose your own **L6 1.20** or
**L6max 1.10** firmware update. The [macOS app guide](docs/guides/macos-app.md)
covers the Apple silicon bundle. The [Linux guide](docs/guides/linux.md) covers
the x86_64 AppImage, the Wayland UI, and headless operation.

For a source checkout, follow the [getting started guide](docs/getting-started.md).
Put `L6.BIN` or `L6max.bin` in the repository root, then run:

```sh
cargo run -p l6max-gui
```

For a disposable headless run, use `cargo run -p l6max-host -- --volatile --seconds 10`.
The first launch builds the pinned QEMU and unpacks the firmware. The
[model compatibility guide](docs/guides/model-compatibility.md) covers
differences in panel controls, firmware validation, and state.

## Diagnostics and development

- [`l6ctl`](docs/development/tools/l6ctl.md) controls a running emulator, reads FreeRTOS diagnostics, and can send or monitor native MIDI.
- [`l6dbg`](docs/development/diagnostics.md) starts a disposable guest for focused observations.
- [`l6test`](docs/development/testing.md) runs repeatable headless and GUI scenarios and records the firmware, binaries, and fixtures used.
- [`l6fw`](docs/development/tools/l6fw.md), [`l6nor`](docs/development/tools/l6nor.md), and [`l6fs`](docs/development/tools/l6fs.md) work with firmware packages, saved state, and SD card files.

See the [documentation index](docs/README.md), [current development status](docs/development/current-status.md),
and [contribution guide](CONTRIBUTING.md) for design, evidence, and repository
workflow.

## Firmware and licensing

No manufacturer firmware, product photographs, or manufacturer artwork is
bundled. Firmware packages, extracted images, storage files, and derived
analysis artifacts remain local and ignored by Git.

Original project code is licensed under [GPL-3.0-or-later](LICENSE). The QEMU model is GPL-2.0-or-later;
public icon assets retain their upstream licenses. See [NOTICE.md](NOTICE.md)
for the boundaries and attribution. This project is not affiliated with ZOOM.
