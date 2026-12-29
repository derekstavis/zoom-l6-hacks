# Patch loader — development notes

[User guide](../README.md)

Patch loader is a persistent firmware component for L6 1.20 and L6max 1.10 that
provides a safer way to load selected patches from an SD card. Install it
through the normal firmware update process once. It checks each patch file's
format, firmware compatibility, hook addresses, and CRC before registering the
patch, then loads its code into allocated RAM. Place one file per patch in the
card's `PATCHES/` directory. A loaded patch stays in RAM until reboot, including
across card removal. Firmware-installed patches continue to work alongside SD
modules.

The loader shares resident space with firmware patches and uses the heap
for SD modules. Installing it leaves the model's resident limit unchanged.
See the [L6 1.20](../../../docs/emulator/storage.md#l6-120-main-growth) and
[L6max 1.10](../../../docs/emulator/storage.md#l6max-110-main-growth) layouts.

The checks protect against unsupported or accidentally damaged patch files;
they do not make third-party patch code trustworthy or defend against a
deliberately crafted file.

The current per-file dynamic loader supports function-entry and function-call
hooks declared at cataloged sites. `midi-sync` uses an entry hook on both
models. `knob-dialog` uses a call-post hook on L6max and loads from
`PATCHES/10-knob-dialog-1.0.0.bin`. The call instruction at `0x80036c74` remains intact;
the resident dispatcher at `mixer_apply_channel_parameter` selects the wrapper
by the original caller return address. The wrapper calls the next registered
handler or stock continuation, then invokes the dialog handler only for that
call site. The dialog registers its DisplayCycle2 callback in slot 5 and
allocates its small state on first use. `din-mixer-control` uses an
instruction-offset hook and remains static-only. The loader itself is installed
through the ordinary firmware update.

A module can register zero to 1,024 hooks on the catalog's dynamic sites,
subject to its other format limits and available heap. The loader scans at most
64 patch files and stages at most 16 valid modules before resolving duplicates.
Multiple modules can hook the same function; their handlers are linked in
numeric filename-prefix order. The dynamic knob-dialog emulator case loads two ordered
modules for the same callee and exercises the recorder guard, dialog rendering,
timeout, cleanup, and task context.

A hook-free module needs a named identity record. This lets it contribute
menu entries without installing a placeholder hook. On L6max the registry
also shares the built-in identity ring anchor, so an SD module can connect
to the built-in config-loader if installed. These features require an
updated Patch loader.

**The listed emulator cases pass; physical hardware has not been tested.** QEMU
does not establish physical SDRAM permissions, cache behavior, stack headroom,
or task-interleaving safety.

## Build experimental artifacts

From the repository root, using locally unpacked stock firmware:

```sh
# One-time loader; optionally add --patch NAME to install a feature statically.
cargo run --offline --locked -p l6patch -- firmware STOCK_DIR LOADER_DIR --loader

# Build a separate SD set from the same stock firmware. Select only patches
# not already installed statically in LOADER_DIR.
cargo run --offline --locked -p l6patch -- module STOCK_DIR BUNDLE_DIR \
  --patch midi-sync
```

The builder emits one compact file at `BUNDLE_DIR/PATCHES/midi-sync-1.0.0.bin`. At mount,
the loader enumerates `A:\PATCHES\*.BIN` in numeric filename-prefix order. For
example, `2-EARLY.BIN` runs before `10-LATE.BIN`; unnumbered names follow numbered
names, with a stable case-insensitive filename tie-break. The loader repeats a
bounded directory scan to choose the next filename instead of retaining a large
filename array on the task stack. It streams each file independently and skips
corrupt or unsupported candidates.

Every module is read and relocated before any is hooked in, so the loader can
compare the packages each one names in its identity record. A package in two
single-package modules loads once, from the newest version; equal versions
keep the first in filename order. A package shared with a module that carries
more than one package has no safe choice, so no module carrying it loads. That
is the case when a `PATCHES` folder from an earlier download is merged with a
new one instead of replaced: both effect bundles carry efx-loader. The
`sd-duplicate-module`, `sd-older-module` and `sd-duplicate-bundle` cases cover
the three outcomes.

The loader has dynamic dispatch stubs for the catalog sites marked dynamic in
the model-specific function catalog, and its registry holds one record per
such site. A module's hook links live at the start of the module's own
allocation, so handlers on a site share the module and heap limits above;
there is no separate fixed per-site handler array. Adding a site needs a new loader, because each site needs its
dispatch stub in firmware. Each module carries a
`next` function-pointer slot. The loader connects modules in filename order and
preserves hook-record order within each module before pointing the tail at the
displaced stock handler. A hook keeps the target function's calling convention;
it calls `next` to continue, or returns without calling it to override the
remaining chain. A composed module can contain multiple handlers for one
function. DIN still requires a static firmware edit. Both commands also
generate an ordinary update package in their output directory; only the loader
update is installed persistently.

The file uses format version 1 with a 28-byte header: magic, format version,
loader ABI, code length, allocated memory length, hook count, relocation
count, a reserved word, and CRC-32. The current loader requires ABI 1. Its
body is code followed by 12-byte hook records (function address, entry offset,
and optional `next` slot offset), then fixed-size relocation records. The
loader reads the header, allocates the declared memory length, streams code
into that allocation while processing bounded metadata, validates the CRC and
hook address, performs load-time fixups, and publishes the handler only after
validation. It makes no whole-file staging allocation. The CRC covers the
header except its CRC field plus all declared code and records; trailing bytes
are rejected. It detects accidental damage, not malicious code.

The payload is linked at base zero and built as position-independent code, so
references within the module are PC-relative and need no fixup when the
complete module moves. The builder retains ARM relocation records only for
absolute addresses the code cannot compute, which are mostly constant tables
that hold pointers; the loader applies the allocation address as the load
delta. Firmware function and data bindings stay at supported firmware
addresses. External statics are addressed directly, so a module has no GOT and
needs no PIC base register. The builder refuses a module with more than 256
relocation records, the loader's limit.

The registry is allocated once from the FreeRTOS heap on the first card mount
and published in one root word. Dispatch stubs run at firmware function entries
before any patch code, so they need that root at a fixed address:

- **L6max:** `0x80205130`, the language 6 entry of the firmware's per-language
  text pointer table. Only language 0 has text; the reviewed table readers
  index it with `gui_current_language`, which returns 0 in the supported
  firmware. Unresolved indirect accesses are not excluded. It is initialized `.data`, so every reset
  restores its stock value `0x802069e4`.
- **L6:** `0x800e0000`, RAM below `.data` with no references found in the
  reviewed literal and `movw`/`movt` scan. Indirect accesses are not excluded.
  Its stock value is 0, and the loader's reset hook restores it.

Until the loader publishes a registry, the root holds its stock value, which
does not point at the registry magic, so dispatch stubs take the stock path.
Registering a hook allocates no more heap memory: each module gets one
allocation, its hook links followed by its code and state.

Registry layout 2 (magic `L6R2`):

| Offset | Contents |
| --- | --- |
| `0` | Magic, loader stage, claim word |
| `12` | Module count, then up to sixteen `(base, memory length)` pairs in load order, so tools and other patches can find each module |
| `160` | The most recently loaded module's base and length |
| `168` | Number of dispatch sites |
| `0x100` | One 16-byte record per dispatch site: handler, first link, last link, link count |

A dispatch stub loads its site's handler, the record's first word, with a
12-bit offset, which allows up to 240 sites. Each link records the handler's
entry, its module's continuation slot, its load order, its module and the next
link on the same site. A loader built with layout 1 must be reinstalled;
menu-loader and SD modules find only a layout 2 registry.

The registry root and layout, the SD module format and the duplicate-package
rule are defined once in `tools/patch-abi`. The loader and menu-loader include
it directly; `l6patch` and the test tools use it as a crate, with the module
writer next to the reader.

Functions must be added to the catalog and loader dispatch before dynamic
modules can use them.

## Emulator scenarios

These focused scenarios build disposable loader firmware and a card from the
configured stock package. They require the cross-compilation tools documented
for `l6patch` as well as the normal emulator prerequisites:

```sh
cargo run --offline --locked -p l6test -- run --case patches.midi-sync.sd-midi-sync --backend headless
cargo run --offline --locked -p l6test -- run --case l6max.patches.midi-sync.sd-midi-sync-recorder --backend headless
cargo run --offline --locked -p l6test -- run --case l6max.patches.din-mixer-control.sd-din-mixer-control --model l6max --backend headless
cargo run --offline --locked -p l6test -- run --case l6max.patches.knob-dialog.sd-knob-dialog --model l6max --backend headless
cargo run --offline --locked -p l6test -- run --case l6max.patches.knob-dialog.sd-knob-dialog-dynamic --model l6max --backend headless
cargo run --offline --locked -p l6test -- run --case l6max.patching.sd-all-patches --model l6max --backend headless
cargo run --offline --locked -p l6test -- run --case l6max.patching.sd-mixed-static --model l6max --backend headless
cargo run --offline --locked -p l6test -- run --case patches.patch-loader.sd-midi-absent --backend headless
cargo run --offline --locked -p l6test -- run --case patches.patch-loader.sd-midi-corrupt --backend headless
cargo run --offline --locked -p l6test -- run --case patches.patch-loader.sd-midi-volatile --backend headless
cargo run --offline --locked -p l6test -- run --case patches.patch-loader.sd-warm-reset --backend headless
```

They are registered as focused cases. The L6 `sd-midi-sync` case exercises the
allocated handler with a GDB-injected request and verifies its mapped CC sends.
The L6max MIDI case uses the host endpoint and verifies all 94 sync replies.
The serial L6max matrix passed all combinations of no static patch, DIN,
knob-dialog, or both, each with and without the dynamic MIDI module. It also
covers loader-only boot, static-plus-dynamic behavior across restart, and the
MIDI round-trip alongside the knob-dialog interaction. Run it with
`cargo run --offline --locked -p l6test -- run --suite sd-matrix --model l6max --backend headless --jobs 1 --config config.toml`.
Absent and corrupt bundle cases pass on both models. The volatile case passes
on both models: ejecting leaves a loaded set active, restarting without the
card clears it, and reinserting the card loads it again. QEMU's restart path
starts a fresh guest process. The `sd-warm-reset` case additionally ejects the
card and resets each guest in the same QEMU process, verifying both firmware
reset hooks clear published handlers while external RAM stays present.
`sd-knob-dialog-dynamic` additionally exercises a call-post hook loaded from
two ordered files at the same callee. Physical-device behavior remains
unverified.
Host-side checks are
`cargo test --offline --locked -p patch-compile -p l6patch -p patch-abi -p l6test -p smoke-core`.
