# Rust patch payload API

Patch payloads are `no_std` Rust modules, not Cargo crates. The
[`l6patch`](tools/l6patch.md) compiler selects the stock MAIN model and
generates the crate root for firmware and SD builds. A payload that uses the
patch API imports its prelude:

```rust
use crate::rust::prelude::*;
```

The root provides model-specific `crate::firmware`, shared `crate::rust`,
hook metadata, and the selected payload modules. Direct `#[path]` mounts for
the API and crate-level `no_std` or `no_main` flags do not belong in payload
files. Keep patch helpers close to their consumers and declare firmware
facts once in the matching model and subsystem under
[`patches/api/firmware`](../../patches/api/README.md); see
[what goes where](#what-goes-where).

## API at a glance

| Need | API | What it does |
| --- | --- | --- |
| Declare callable firmware functions | `firmware_functions!` | Creates typed unsafe wrappers at revision-specific addresses. |
| Describe firmware functions that can be patched | `define_function_hooks!` | References `firmware_functions!` declarations and adds guard, displaced-length, continuation, and dynamic-dispatch metadata. |
| Read or write firmware globals | `firmware_variables!` with `.read()` and `.write()` | Defines typed volatile descriptors; only `mut` declarations permit writes. |
| Name a place in firmware code | `firmware_symbols!` | Declares an untyped address: a call site, a return address, or a function whose ABI is not characterized. |
| Hook every function entry | `#[function_entry_hook(site)]` | Adds a handler to an entry hook chain; choose `hook_continue` or `hook_done` on each path. |
| Inject at a function instruction offset | `#[function_offset_hook(function, at = OFFSET)]` | Generates a register-preserving static veneer; `hook_continue()` replays displaced instructions and `hook_done()` skips them. |
| Add behavior around a call to a function | `#[function_call_pre_hook(function, at = ADDRESS)]`, `#[function_call_post_hook(...)]` | Adds typed handler calls selected by the caller return address; the original `BL` stays in place. |
| Call a generated stock continuation | `call_original!(function, args...)` | Calls the guarded stock path without requiring a repeated ABI signature. |
| Reserve large scratch or media buffers at boot | [`static_buffers!`](#boot-reserved-static-buffers) | Assigns fixed, aligned SDRAM addresses to firmware-installed patches. |
| Use the stock filesystem | `File` | Owns a handle, preserves firmware status codes, and closes explicitly. |
| Work with the stock scheduler | `Semaphore`, `critical_section`, `spawn_task` | Uses the model's task-context FreeRTOS calls, including explicit semaphore deletion. |
| Add L6max menu items | `menu_items! { PARENT => "Title" => action(function); }` | Records items that [menu-loader](../../patches/menu-loader/README.md) adds to a stock menu; needs no hook. |

All addresses and guards are specific to a firmware model and revision. The
builder validates hook metadata against the selected firmware before writing a
patched image.

## Firmware declarations

### What goes where

The firmware API under [`patches/api/firmware`](../../patches/api/README.md)
holds facts about a stock firmware: where its functions and data are, how its
records are laid out, what its stored values mean, and timings measured from
it. Declare each one once, in the matching model, revision and subsystem
module, with the evidence for it in its comment. Patches, host tools, the
HLE and test scenarios all read them from there. None of them repeats a
firmware address, offset or layout as a literal, or keeps a private copy of a
firmware record.

What a patch decides for itself stays in the patch: its own state and
statics, the free memory it chooses to use, the events or IDs it adds, its
configuration and its constants. The firmware API can describe what the
firmware leaves free; the patch claims it. Host models such as the HLE
follow the same split: a value the firmware stores or expects belongs in the
API, while a choice the model makes belongs in the model.

### Functions, variables and symbols

Pick the declaration form from what the address is:

| The address is | Declare it with | Example |
| --- | --- | --- |
| A function whose C ABI is known | `firmware_functions!` | `mixer_get_level(channel: u32) -> u32` |
| Data: a global, record, table or buffer | `firmware_variables!`, typed | `mixer_strips: [MixerStrip; 12]` |
| A place in code: a call site, a return address, a point inside a function, or a function whose ABI is not characterized | `firmware_symbols!` | `play_event_send_return` |

Offset and call-site hooks name their place with such a symbol in `at`.
A function that runs from a copy elsewhere, such as an OCRAM copy, is a
function at that address too. A symbol carries no type, so prefer a function
or a variable whenever the address has one.

`firmware_functions!` binds a firmware function's C ABI signature and address.
The wrapper sets the Thumb bit. Calls are unsafe because the signature,
firmware revision, and task context must all be valid. The comma before `at`
is part of the syntax when a return type is present:

```rust
firmware_functions! {
    pub unsafe fn mixer_get_level(channel: u32) -> u32, at 0x8000_b0b0;
    pub unsafe fn usb_midi_queue_send(data: *const u8, length: u32, cable: UsbMidiCable) at 0x8004_1f78;
}

let level = unsafe { mixer_get_level(channel) };
```

The macro also exposes a type-level `Abi`, `ADDRESS` and `pointer()` in the
function's namespace. Hook declarations use those so function names,
signatures, and addresses are not duplicated, and `pointer()` gives the
Thumb function pointer to compare with one the firmware stores.

`firmware_variables!` creates descriptors for volatile globals. A declaration
without `mut` is read-only; `mut` permits writes. It does not create a Rust
mutable reference or synchronize with firmware tasks:

```rust
firmware_variables! {
    pub rec_mode: RecMode, at 0x8020_a9ec;
    pub mut cfg_active_bank: ActiveBank, at 0x8020_a640;
}

if unsafe { rec_mode.read() } == RecMode::STOPPED { /* ... */ }
unsafe { cfg_active_bank.write(ActiveBank { slot: SettingsSlot::A, marker }) };
```

Both operations are unsafe because the address, alignment, access permission,
and concurrent firmware activity must be valid. A descriptor also gives its
address (`address()`, `as_ptr()`, `as_mut_ptr()`, and `end()` one past its
last byte), an array's element
(`element(i)`, which asserts `i` is in range, at compile time in a
constant, and `element_unchecked(i)`), and a struct's field
(`firmware_field!(variable, Type, field)`), each a descriptor with the same
access. Read a single field or element through these rather than copying a
large record. In a hot or size-bound path these small generic accessors can
stay as calls in an `opt-level = "z"` build; a pointer from `as_ptr()` reads
the same memory without them.

### Types

Type each declaration as precisely as the evidence allows:

- A record is a `#[repr(C)]` struct with a `size_of` assert and an
  `offset_of!` assert per field the evidence places. Name the fields the
  firmware is seen to use and keep the rest as `reserved_*` padding.
- A table is an array whose length is the firmware's count. Declare the
  count as a constant when other code needs it. When the length is unknown,
  say so in the comment rather than guessing.
- A pointer or callback the firmware stores inside a record is `Ptr<T>` or
  `Callback<F>`. They are the device's pointer on the target and a 4-byte
  address on the host, so records keep the device layout in both builds. A
  variable that holds a pointer can be a plain `*mut T`.
- A closed set of values that only patches produce is a `#[repr(u8)]` or
  `#[repr(u32)]` enum, such as `MenuCommand` or `BusyOverlay`.
- An ID or state the firmware produces, or that can hold values the API does
  not name, is a `#[repr(transparent)]` newtype with associated constants,
  such as `WidgetId`, `UiEventId` or `RecMode`. Reading an enum from
  firmware memory or a hook argument is undefined behavior when the firmware
  holds a value the enum lacks; a newtype accepts any value.
- A hooked function's parameters use newtypes, never enums, because the
  firmware supplies them. A newtype that crosses a function call wraps a
  `u32`, so the ABI stays the same as an integer parameter's.
- Keep sizes, offsets inside firmware formats, timings, levels and lookup
  tables as constants.

Scenarios name variables with `symbol =`, which has no offset. A field they
check can also be declared as its own variable, typed as the field, next to
the record it belongs to, such as `mixer_efx_delay_time` beside
`mixer_efx_params`.

### Host builds

Host tools compile the same files through
[`tools/firmware-api`](../../tools/firmware-api), where every declaration is a
`u32` address constant registered by name, with a function's Thumb bit clear.
The types still compile on the host, so host code can use them: the ID
newtypes, the enums, and `size_of` and `offset_of!` on the records, which
match the device. Keep ARM-only code such as `global_asm!` behind
`#[cfg(target_arch = "arm")]` so the host build still compiles.

## Files and task synchronization

`File::open_read` and `File::create` take a NUL-terminated UTF-16 path.
`read` returns the actual byte count on success. `write_all` makes one
firmware write and returns `crate::rust::file::SHORT_WRITE` if the firmware reports a
short success. `seek_from_start` uses the firmware's start origin, not the
POSIX value. Close explicitly even after an operation fails:

```rust
let mut output = unsafe { File::create(path) }?;
let written = unsafe { output.write_all(bytes) };
written.and(unsafe { output.close() })
```

The semaphore starts empty and keeps at most one pending wake. Use
`give` without waiting and `take` with a firmware tick timeout. Use
`critical_section` only for a short, nonblocking operation that returns to
its caller. These helpers are for task context, not interrupt handlers.

`spawn_task` takes stack depth in 32-bit words and returns the firmware
status on failure. The new task may run before the caller gets its handle.
Initialize the parameter first. When creation fails, the caller still owns
the parameter and its allocations. Consume the semaphore with `delete`
only when no task or interrupt can use or wait on it. After a successful
spawn, publish shared state to other callers only when it is safe to use.

## Shared hook catalog

The model-specific `hooks.rs` uses `define_function_hooks!` to describe
functions that the loader or patch builder can redirect. Addresses and ABIs
come from the model-specific `firmware_functions!` declarations; the catalog
adds guarded bytes and continuation behavior:

```rust
define_function_hooks! {
    midi_in {
        displaced_len: 4,
        guard_sha256: "...64 hex characters...",
        continuation: Linear,
        dynamic_dispatch: true,
    }
}
```

The guard covers the bytes replaced by a function-entry redirect. `Linear`
replays ordinary instructions and resumes after them. `Cbz` relocates a
displaced CBZ/CBNZ; `PushCbz` replays an initial PUSH and relocates the
following CBZ/CBNZ; `RelocatedBl` re-encodes displaced Thumb BL instructions.
`AbsoluteTail` redirects an aligned Thumb veneer ending in
`MOVW r12; MOVT r12; BX r12`. The fixed Thumb pointer survives when the
firmware copies the veneer to a different address at boot. The static builder
preserves the guarded tail in the stock continuation. These sites require
`dynamic_dispatch: false`. `AbsoluteLinear(runtime_address)` also uses an
absolute redirect. It replays a guarded, PC-independent prologue and resumes
at the corresponding address in the copied runtime code.
Use an explicit strategy when the displaced instructions contain PC-relative
control flow. `dynamic_dispatch` marks sites supported by the resident Patch
loader. The complete catalog stays in the build ELF; only the ordered
dynamic-site projection reaches the loader payload. Do not reorder dynamic
sites without an explicit compatibility change.

A function catalog entry does not identify each instruction inside it.
Offset hooks retain their own offset, displaced length and guard. Call hooks
retain the caller's instruction address. The builder uses the model catalog
for the enclosing function's entry metadata.

### Design decisions

- `define_function_hooks!` takes addresses from firmware declarations. Typed
  entry and call handlers require an ABI from `firmware_functions!`. A
  catalog entry used only to locate an offset window can refer to an
  address-only `firmware_symbols!` declaration.
- `function_offset_hook` is static-only. Its displaced instructions and live
  register context are specific to the exact firmware image, so it is not a
  dynamic SD registration type.
- In an entry hook, `hook_done` ends the chain and returns the supplied result
  (or `()` for a void function). In an offset hook, `hook_done()` skips the
  displaced instructions and resumes after them. Rust `return` remains an
  ordinary early return from the handler; it does not select either hook
  action.

Hook attributes and the shared catalog are the metadata source for static
patches, SD modules, and browser templates. Builders reject unknown sites,
invalid firmware call targets, and call handlers whose argument types do not
match the declared callee.

## Function-entry hooks

An entry hook has the same arguments and return type as the firmware function
it hooks. The attribute supplies the C ABI and emits registration metadata:

```rust
#[function_entry_hook(midi_in)]
pub unsafe fn midi_in_hook(message: *const u8) {
    if unsafe { is_sync_message(message) } {
        unsafe { broadcast_state() };
        hook_done()
    } else {
        hook_continue(message)
    }
}
```

Every path must finish with one of these actions:

- `hook_continue(args...)` calls the next hook in the chain, or the stock
  continuation after the last hook.
- `hook_done()` for a void function, or `hook_done(value)` for a function with
  a return value, ends the chain and returns without running later hooks or
  the stock body. It is not Rust's early `return`.

A static patch redirects the cataloged entry and generates its stock
continuation. The Patch loader can dispatch only catalog sites marked for dynamic
use. Entry attributes alone do not make arbitrary firmware functions
loadable.

## Function-offset hooks

An offset hook runs inside the original function at an instruction that `at`
names: a `firmware_symbols!` declaration of a point in that function, or the
function itself for its entry. The macro checks at compile time that the
point is not before the function's entry. Its helper takes no arguments: the generated veneer saves live
registers around the helper, then resumes the stock function. `hook_continue()`
replays the displaced instructions before resuming. `hook_done()` skips those
displaced instructions and resumes after them; use it only when the hook
replaces their behavior.
The static builder rejects overlapping offset hooks. Offset hooks are
static-only because their correctness depends on the exact
instruction sequence and live register state:

```rust
#[function_offset_hook(
    midi_uart_rcv_msg_task,
    at = midi_uart_message_ready,
    displaced_len = 4,
    guard_sha256 = "...64 hex characters..."
)]
pub unsafe fn din_mixer_forward() {
    unsafe { forward_complete_message() };
    hook_continue()
}
```

The attribute includes a guard over the displaced instructions, since the
same function can have different instruction bytes at an insertion offset.
For an offset hook, `hook_done()` skips the displaced instructions and resumes
at the next instruction. It does not return from the containing function.

## Function-call hooks

A call hook names the callee and, in `at`, the `firmware_symbols!`
declaration of a `BL` instruction that calls it. The builder verifies that the instruction calls the declared function. The
call instruction itself stays unchanged. A generated entry dispatcher checks
the caller return address and invokes matching handlers around the normal
callee path.

Pre and post handlers take the same typed arguments as the callee and return
`()`. A post handler does not receive or change the callee's return value. The
dispatcher preserves argument registers and stack arguments when it calls a
handler, and preserves the result registers across post handlers. Condition
flags are caller-clobbered by the C ABI. For example, the knob dialog reacts
after the stock mixer parameter update:

```rust
#[function_call_post_hook(mixer_apply_channel_parameter, at = encoder_apply_parameter_call)]
pub unsafe fn knob_changed(
    channel: u32,
    mode: u32,
    absolute: u32,
    delta: i32,
    value: u32,
) {
    unsafe { refresh_dialog(channel, mode, absolute, delta, value) };
}
```

Call-site hooks add behavior; they do not replace or skip the callee. Multiple
handlers may target a function or call site. The caller's `BL` remains
unchanged. A dispatcher redirects the callee's entry and compares the saved
caller return address with each declared `BL` site before invoking matching
handlers. Dynamic call hooks require the callee to be marked `dynamic_dispatch`
in the shared catalog. Offset hooks remain static-only.

Each attribute registers its hook as an absolute symbol whose name describes
the hook and whose value is the declared offset or call site, so `at` is a
firmware declaration rather than a literal. The builder reads both from the
symbol table and orders a payload's hooks by kind, hooked function, offset or
call site, then handler name.

For dynamic modules, files are loaded in numeric filename-prefix order. Entry
and pre-hook handlers run in that order. Post-hook handlers run while the
wrapper chain unwinds, so their callback order is the reverse of the filename
order. This filename ordering describes SD modules; static patch composition
is determined by the selected payloads and the static builder, not SD filenames.

### Build-time patch dependencies

Patches can list exact dependency versions in `requires` in
`patches/<patch>/package.toml`. The SD builder resolves the dependency closure,
checks for missing patches and cycles, then compiles the selected patches and
their dependencies into one loadable module. The source modules share one
patch runtime, firmware catalog, and allocation. Hook handlers for the same
function keep separate continuation slots and follow dependency order, then
the user's requested patch order.

See the [catalog metadata guide](../../patches/README.md#catalog-metadata) for
manifest fields and the [Plateau package](../../patches/efx-plateau/package.toml)
for a dependency declaration. The [effect replacement contract](effect-replacements.md)
describes how the builder selects effects for slots.

Every builder selects patches through `patch_core::Plan` (`src/plan.rs`). A plan
takes the model, the delivery (firmware, the browser patcher or an SD card
module), the requested patches and the effect map. It adds the effect packages,
resolves dependencies, and rejects any package the model does not support for
that delivery. `l6patch`, the browser patcher, the emulator and the scenario
checks all build one, so they accept and order patches the same way.

Composition is a build-time operation. It creates one BIN file named from the
requested patch names and versions followed by dependency-only patch names and
versions. A dependency shared
by multiple requested patches is included once in that combined file. Separate
builds each contain their own dependency copy. Removing the file removes all
included features together. No runtime patch registry, initializer, or
patch-to-patch function table is required.

## Patch identity and menu items

The builder generates an identity record (`crate::rust::PatchInfo`, exported as
`__l6_patch_info`) into every payload. It holds:

- the name and version of each patch in the payload, from `package.toml`.
  A static payload has one; a composed SD module lists its patches in
  dependency order;
- one group per patch that declares `menu_items!`;
- `next`, which links static records.

The record is how [menu-loader](../../patches/menu-loader/README.md) lists
patches and finds their menu items:

- **Static images:** `l6patch` and the browser patcher link the records of the
  Patch loader and every installed payload into a ring in placement order, so
  any record leads to all of them. Both call
  `patch_core::link_identity_ring`, and browser templates record each
  payload's `patch_info_offset`. A record's patch name comes from the payload
  root's package directory, not the builder's output name.
- **SD modules:** the composed linker script places the record at offset 0,
  where the loader's relocation fixes its pointers. The Patch loader records
  each module's base in its registry. A loader without registry layout 2
  still loads these modules and ignores the record.

`menu_items!` exports its item array as `__l6_menu_items_<module path>`.
The compiler's first pass finds those symbols with `nm`; the second pass
references them from the identity record. Both passes keep the record and the
arrays through section garbage collection with `--undefined` and
`--undefined-glob`, so payloads need no linker-script changes.

```rust
menu_items! {
    SYSTEM => "Send MIDI State" => action(send_state_from_menu);
    MIXER => "Knob Dialog" => info;
    PROJECT => "Export Take" => action(export_take), requires 0x01;
}
```

Declare the items once per patch, at the payload root. Parents are `MAIN`,
`PROJECT`, `SOUND_PAD`, `MIXER` and `SYSTEM`. Titles are printable ASCII of
up to 23 characters, checked at compile time. An action is an
`unsafe extern "C" fn() -> u32` that the stock menu calls on the UI task;
nonzero redraws the menu. `info` adds a read-only row. `requires` takes the
stock requirement bits. The record layout is `PATCH_INFO_LAYOUT` 1.

## Build-time patch features

`[package].requires` applies to all builds. A `[[package.features]]` entry
has an ID and label, and can specify additional `requires`, supported
`models`, conflicting feature IDs, and legacy selector aliases. A feature
with no group is optional and off by default. A `[[package.feature_groups]]`
entry with `selection = "one"` specifies an exclusive group and its default
feature. Members select the group by ID. The default must work on all models.

Users select a package by name or by appending feature IDs, for example
`--patch rate-44k1hz+selectable-native`. The planner validates features and
resolves their dependency edges before linking. Payloads use
`#[cfg(patch_feature = "selectable-native")]` so disabled code and hook
registrations are not compiled. Website and emulator firmware patching use
prebuilt units for the same plan. A browser dependency can be made
non-selectable with `wasm_dependency_only = true`. Feature selections are
currently for firmware patches, not SD bundles.

## Patch configuration

The experimental [config-loader](../../patches/config-loader/docs/development.md)
provides namespaced preferences to built-in L6max patches and loaded SD
modules. Declare typed keys with `config_keys!` using a package namespace,
stable ID, schema version and default. Unit enums can derive `ConfigValue`
with `#[repr(u32)]` and an explicit discriminant for every variant. The
discriminants are the stored values, and decoding rejects unknown values.
Implement the trait manually if the type needs custom decoding.
Use the package name as the namespace. The macro computes its 32-bit FNV-1a
identifier at compile time, and the package catalog rejects hash collisions
among known packages. No hash is computed when the module loads.

```rust
use crate::rust::config::ConfigValue;

#[derive(Clone, Copy, ConfigValue)]
#[repr(u32)]
enum SampleRate {
    Hz44100 = 44_100,
    Hz48000 = 48_000,
}

config_keys! {
    namespace "rate-select";
    RATE: SampleRate = { id: 1, schema: 1, default: SampleRate::Hz48000 };
}
```

`Config::connect` uses the built-in identity ring. An SD module reaches it
through the updated Patch loader's registry. The same typed `read`, `stage`
and `reset` methods work in both profiles. Declaring a key or reading its
default needs no table slot. Saving is asynchronous and separate from menu
presentation. Existing built-in clients can still use the raw
`crate::rust::config::find` and `ConfigKey` interface.

## Boot-reserved static buffers

Use `static_buffers!` for large, fixed-size scratch or media buffers that
a firmware-installed patch needs without taking space from the RTOS heap.
Each entry requests a byte count and a power-of-two byte alignment.

```rust
crate::static_buffers! {
    static CAPTURE { bytes: 16 * 1024, align: 16 }
    static PLAYBACK { bytes: 32 * 1024, align: 16 }
}
```

A handle exposes `.as_mut_ptr()` and `.len()`. Its address is fixed for the
firmware image. The stock startup routine zeroes the memory at boot. The
patch owns bounds, access synchronization, initialization of typed data,
and any clearing it needs between sessions. Use the existing image-backed
state convention for small control state or initialized data.

Put the address slots with the image-backed payload data, before non-runtime
metadata such as `.patch_hooks`. Keep the request metadata after the payload
data. The composer fills the address slots in the shipped payload. The compiler
reads the request metadata from the ELF and removes it from the flat binary.

```ld
.patch_workspace_slots : { KEEP(*(.patch_workspace_slots)) }
.patch_workspaces : { KEEP(*(.patch_workspaces)) }
```

The native and browser builders allocate in patch order and then linked
slot order within each patch. The composer accounts for alignment gaps
and extends the model's guarded stock zero-fill descriptor once. L6max
MAIN 1.10 allows up to 1 MiB beyond the stock startup region. QEMU checks
cover startup clearing and the upper guard. Exclusive use on hardware,
including DMA activity, remains unverified. The builder rejects configurations
that exceed this range, as well as requests on targets without an arena.
SD modules cannot reserve startup buffers. In `patch.json`, each patch’s
`workspaces` lists its buffer names, assigned addresses, sizes, and alignments.

## Calling an original continuation

Within an entry hook, use `hook_continue(...)` for that hook's own chain. Use
`call_original!` when code outside that hook needs the stock continuation of a
different function. The function must have a typed `firmware_functions!`
declaration:

```rust
unsafe { call_original!(notification_pop, 2) };
```

This is not a call to the patched firmware entry, which could re-enter the
hook. It calls the generated continuation and does not require writing
`extern "C"` or repeating its signature.

## Compiler-generated memory calls

Patch payloads use Rust's `core` normally. For L6 MAIN 1.20 and L6max MAIN 1.10, the patch linker redirects `memcpy`, `memset`, `memcmp`, and the ARM
copy, fill and clear variants to stock code. Each routine or group must
match its byte fingerprint in the source firmware. Unmatched helpers and
unmapped routines such as `memmove` retain the Rust implementation.

The linker emits a local Thumb veneer only when a payload needs one. Its
destination is a fixed stock address, so moving an SD module does not move
that address. C and ARM fill use different argument orders and have
separate entry points. This does not change the SD module format or ABI.


Hook registrations and the shared catalog are emitted into the payload ELF's
`.patch_hooks` metadata section. Builders read that section to validate and
create required continuations and trampolines. Browser patch templates are
prebuilt from the same metadata. Hook guards and registrations are sourced
from the shared catalog and hook attributes; there are no `hooks.tsv` files.

Build each affected profile with `l6patch` and run its focused emulator
scenario. A successful Rust compile checks syntax and symbol generation, but
does not prove firmware signatures, displaced-instruction behavior, hook
ordering, or runtime safety.
