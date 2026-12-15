# Diagnostics

Use diagnostics to investigate a specific runtime behavior and collect
observations. Use the [l6test driver](testing.md) when you need repeatable
assertions, regression coverage, or a qualification result. A diagnostic command
can exit successfully after collecting its observations; that alone does not
mean the behavior passed a test.

Read [current status](current-status.md) first, then select a diagnostic that
matches the question. Keep firmware, state, SD cards, and generated logs local.
Use a fresh `--state-dir` or `--volatile` for experiments that may change guest
state, and choose a new output directory for every run.

## Inspect a running emulator

Start the GUI or headless host with an explicit local socket, then use
`cargo l6ctl` from another process. An existing emulator started without this
option cannot be attached through `l6ctl`.

```sh
cargo run --offline --locked -p l6max-gui -- --control-socket /tmp/l6-control.sock
cargo l6ctl --socket /tmp/l6-control.sock info
cargo l6ctl --socket /tmp/l6-control.sock rtos tasks --pretty
```

`l6ctl rtos` reads Heap, Tasks, Scheduler or known Objects from that guest as
JSON. It uses the same read-only, revision-guarded decoder as the Debug window,
without guest calls or guest heap allocation. Reads happen while the guest runs:
they are not atomic, the Objects list is partial, and stack headroom is an
estimate. Details, error behavior and schema are in the
[`l6ctl` reference](tools/l6ctl.md#freertos-snapshots).

Use `l6ctl` when investigating the user's current session. Use `l6dbg` below
when a fresh guest and a recorded sequence are needed; it does not attach to
an existing emulator. Neither observation alone qualifies a test case.

## TOML observation recipes

Use the [`l6dbg` recipe reference](tools/l6dbg.md#recipe-command) for a fresh
L6 startup capture and for the heap, USB modes and menu-loader workflows.
Use `cargo l6dbg list` to find a recipe and `cargo l6dbg run RECIPE` to
prepare and boot a fresh guest. Inspect `diagnostic.json` in the artifact
directory printed by the run.

## Focused input and MIDI probes

Use the [`l6dbg` focused probes](tools/l6dbg.md#focused-probes) for low-level
input, audio, debugger, and MIDI observations. Use the corresponding driver
cases for repeatable assertions. The [migration design](l6dbg-migration.md)
covers shared control APIs and proposed replacements for legacy probes.

## Other focused tools

The [tool index](tools.md) links to focused references for `qemu-run`,
`l6test probe gui`, `cpu-profile`, and `l6fs usb`. These tools are useful when a
focused probe is more convenient than a recipe. Keep regression assertions in
`l6test`.

For `l6test` cases that cover panel, MIDI, USB, update, storage, and patch
behavior, use the [test catalog and workflow](testing.md).

QEMU suites and probes use POSIX shared memory and inherited sockets. Ensure
the execution environment permits both before starting a guest.
