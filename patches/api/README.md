# Shared patch API

The patch compiler generates a crate root for the matching stock MAIN.
Payloads use `crate::rust::prelude::*` for firmware declarations, hook
attributes and shared helpers. Keep the target runtime `no_std` and
dependency-free.

For hook selection, syntax, and examples, see the
[Rust patch payload API guide](../../docs/development/patch-api.md).

```text
api/
  firmware/
    l6/               # L6 1.20 declarations and entry catalog
    l6max/            # L6max 1.10 declarations and entry catalog
  rust/               # Payload runtime, prelude, File and sync
    config/key.rs     # Also used by the host catalog builder
  linker/             # Shared linker scripts: composed SD module, static composed unit
```

Host tools compile the same declarations through
[`tools/firmware-api`](../../tools/firmware-api), which turns each function,
variable and symbol into a `u32` address constant of the same name. Tests and
diagnostics name firmware addresses through it rather than repeating literals,
so a firmware address is declared once per revision. The
[firmware declarations guide](../../docs/development/patch-api.md#firmware-declarations)
says what belongs here rather than in a patch, which form an address takes and
how to type it.

Each model's `mod.rs` re-exports its subsystem modules, so payloads and
host consumers can still use the same flat names. `stored.rs` holds the types
both models share, such as `Ptr` and `Callback`. Check a revision-specific
address against the supported stock image before adding it.

FreeRTOS functions keep their upstream names and live in `rtos.rs`, including
the heap functions `pvPortMalloc` and `vPortFree`. Firmware-owned semaphore
wrappers use the `fw_` prefix, such as `fw_semaphore_create`.
Model startup routines live in `sys.rs`; recorder callbacks and state live in
`rec.rs`; configuration and settings bindings live in `cfg.rs`; DSP and effect
callback declarations live in `dsp.rs`. File-service functions use the `fs_`
prefix, matching their `fs.rs` module.

The [hook catalog reference](../../docs/development/patch-api.md#shared-hook-catalog)
covers the generated ELF metadata and the loader's dynamic site ordering.

Every payload, in firmware or on the SD card, is built with the immediate-abort
panic strategy against a `core` the builder compiles once from the `rust-src`
component. A panic is a single trap instruction, without message formatting,
and `-Zlocation-detail=none` leaves panic locations without file, line or
column. The trap, like any other Cortex-M fault, goes to the firmware's
exception vectors. The shared module still provides the `no_std` panic handler
that the language requires; it is never reached.

A payload carries only the text it displays or writes. The builder rejects one
that contains a panic message or a source file name. A `#[track_caller]` call
that is not inlined, such as `copy_from_slice` with a length known only at run
time, still passes a location record; copy element-wise or through a
fixed-size array instead.

See [firmware declarations](../../docs/development/patch-api.md#firmware-declarations)
for typed functions and volatile variables. Variable descriptors expose their
address for firmware APIs that accept a pointer.

The L6max GUI bindings include the widget/background descriptor tables, the
localized text pointer and capacity roots, the DisplayCycle2 callback table,
fixed table counts, and display dimensions. The descriptor arrays and callback
table are stored directly at their binding addresses; the localized text
bindings instead hold root pointers, so call `.read()` to obtain their
tables. These common bindings let GUI patches share the reviewed address
definitions without moving feature-specific descriptor layouts or state into
the common module.

The L6max menu bindings in `menu.rs` cover the main menu window entry, the
stock submenu and no-op actions, the 40-byte node layout and the context 0
nodes patches can extend. The language 0 entries of the text root bindings
belong to [menu-loader](../menu-loader/README.md) once it is installed,
because it moves the tables to add text IDs, and the language 6 pointer entry
holds the [Patch loader](../patch-loader/README.md)'s registry root.

The function-hook attributes are re-exported from `rust/mod.rs` and implemented
in the `patch-hook-macros` proc-macro crate.
