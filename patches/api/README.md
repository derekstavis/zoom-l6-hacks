# Shared patch API

Payloads include [`rust/mod.rs`](rust/mod.rs) because `l6patch` compiles each
payload directly with `rustc` rather than building a Cargo dependency graph.
Keep this runtime `no_std` and dependency-free.

For macro selection, syntax, hook flow, and examples, see the developer
[Rust patch payload API guide](../../docs/development/patch-api.md). This page
documents the shared implementation and address modules.

Bindings are grouped by model and subsystem:

```text
api/
  rust/mod.rs
  firmware/l6/
    dsp.rs
    fs.rs
    hooks.rs
    midi.rs
    mixer.rs
    panel.rs
    rec.rs
    rtos.rs
    sys.rs
    usb.rs
  firmware/l6max/
    cfg.rs
    dsp.rs
    fs.rs
    gui.rs
    hooks.rs
    menu.rs
    midi.rs
    mixer.rs
    nor.rs
    panel.rs
    rec.rs
    rtos.rs
    sys.rs
```

Host tools compile the same declarations through
[`tools/firmware-api`](../../tools/firmware-api), which turns each function,
variable and symbol into a `u32` address constant of the same name. Tests and
diagnostics name firmware addresses through it rather than repeating literals,
so a firmware address is declared once per revision. Entries without a known
signature use `firmware_symbols!`; keep ARM-only code such as `global_asm!`
behind `#[cfg(target_arch = "arm")]` so the host build still compiles.

Each model's `mod.rs` includes its subsystem declarations into one module, so
existing function and variable names remain available to payloads. Add a
binding there when another patch can use the same firmware API; keep feature
state and private helpers in the patch itself. Addresses are revision-specific
and must be checked against the supported image before reuse on another
firmware version.

FreeRTOS functions keep their upstream names and live in `rtos.rs`, including
the heap functions `pvPortMalloc` and `vPortFree`. Firmware-owned semaphore
wrappers use the `fw_` prefix, such as `fw_semaphore_create`.
Model startup routines live in `sys.rs`; recorder callbacks and state live in
`rec.rs`; configuration and settings bindings live in `cfg.rs`; DSP and effect
callback declarations live in `dsp.rs`. File-service functions use the `fs_`
prefix, matching their `fs.rs` module.

The `hooks.rs` files define hookable function entries and their guard,
continuation, and dynamic-dispatch metadata. Both the static builder and SD
loader use these model-specific catalogs. Loader implementation remains in
`patch-loader`; the hook catalog is shared API metadata.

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

`firmware_functions!` declares typed, unsafe calls. It adds the Thumb bit and
converts the address to the declared C ABI signature in one place:

```rust
firmware_functions! {
    pub unsafe fn mixer_get_level(channel: u32) -> u32, at 0x8000_b0b0;
    pub unsafe fn midi_send_cc(parameter: u32, value: u32) at 0x8003_f9b0;
}
```

The comma before `at` is required after a return type by the `macro_rules!`
grammar. Calls remain unsafe because the address, signature, firmware revision,
and task context must all be valid.

`firmware_variables!` creates typed volatile variable descriptors. Read-only
bindings use the default form; `mut` marks a binding writable:

```rust
firmware_variables! {
    pub message_length: u16, at 0x805e_5d4a;
    pub mut status_word: u32, at 0x805e_5d50;
}

let length = unsafe { message_length.read() };
unsafe { status_word.write(1) };
```

The descriptors expose their address for APIs that need a pointer rather than a
scalar read. Reads and writes remain unsafe and use volatile operations. A
`mut` binding means firmware memory may be written; it does not create a Rust
mutable reference or guarantee synchronization with firmware tasks.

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

The function-hook attributes are re-exported from `rust/mod.rs` and
implemented in the `patch-hook-macros` proc-macro crate. `define_function_hooks!`
uses model-specific `firmware_functions!` declarations for entry addresses and
types. Entry, offset, and call-site hook behavior is documented in the
[patch API guide](../../docs/development/patch-api.md).
