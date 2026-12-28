# Tool index

Run commands from the repository root unless the tool reference says otherwise.
Use `--help` on a command or subcommand to see its current syntax, options, and
defaults. For example, run `cargo l6test run --help` or `cargo l6ctl midi send --help`.

## Emulator and device tools

| Tool | Purpose | Reference |
| --- | --- | --- |
| `l6test` | Qualified scenarios, suites, GUI probes, and L6max screen GIF capture | [l6test](tools/l6test.md) |
| `l6dbg` | Disposable headless guests for TOML recipes and focused input, MIDI, and popup probes | [l6dbg](tools/l6dbg.md) |
| `l6ctl` | Control a running emulator and read FreeRTOS snapshots through its local Unix socket | [l6ctl](tools/l6ctl.md) |
| `l6fs` | Create SD images and access SD files through USB storage | [l6fs](tools/l6fs.md) |
| `l6fw` | Inspect, unpack and rebuild firmware packages | [l6fw](tools/l6fw.md) |
| `l6nor` | Inspect and edit MAIN NOR, settings banks, panel RTC and state specs | [l6nor](tools/l6nor.md) |
| `l6-host-hle` | High-level L6 and L6max emulator that runs scenarios in place of QEMU, with its ARM worker `l6-arm-exec` | [l6-host-hle](tools/l6-host-hle.md) |
| `qemu-run` | Low-level scripted QEMU input, memory probes and timed runs | [qemu-run](tools/qemu-run.md) |
| `cpu-profile` | Measure CPU use, guest clock, sampled PCs and exceptions | [cpu-profile](tools/cpu-profile.md) |

For the smoke driver’s TOML files, see [local configuration and case files](testing.md#local-configuration-and-case-files)
and the complete [scenario and state-recipe schema](scenario-format.md).
The diagnostic recipe schema is documented in the [l6dbg reference](tools/l6dbg.md#toml-recipe-schema).

## Build, patch and packaging tools

| Tool | Purpose | Reference |
| --- | --- | --- |
| `l6patch` | Build patched firmware and SD modules, list patches, regenerate prebuilt files | [l6patch](tools/l6patch.md) |
| `qemu-build` | Build the repository’s pinned QEMU fork | [qemu-build](tools/qemu-build.md) |
| `macos-package` | Package a macOS `.app` without firmware | [macos-package](tools/macos-package.md) |
| `linux-package` | Package a Linux AppDir/AppImage without firmware | [linux-package](tools/linux-package.md) |

`smoke-core`, `sd-image`, `l6max-diagnostics`, patch compiler crates, and media
libraries are workspace implementation crates, not standalone user commands.
Their owning command pages link to the subsystem guides and qualification cases
when more context is needed.
