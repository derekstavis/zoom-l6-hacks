# Patch API layout design

Status: implementation in progress. Artifact verification and independent
guest probes complete; final qualification pending.
Branch `feature/patch-api-layout` (worktree `~/Workspace/zoom-l6-patch-api-layout`).
The layout baseline is `origin/main` at `622f682f`. One pull request into
`main`.

This document is self-contained: it records the current structure, the
problems, the agreed target and the plan to get there. File paths are from
the repository root and line numbers are from `e9d81a39`.

## Goals

1. Make `patches/api/` say what each part holds: the firmware's own
   functions, variables and hook sites per model and revision, separate from
   the Rust code patches build on.
2. Remove the boilerplate every payload repeats at the top of `payload.rs`
   (about 220 lines across 15 payloads) and the per-patch `firmware.rs`
   shims.
3. Give every hookable function-entry record one home per model, so any
   patch can refer to it.
4. Use idiomatic Rust modules: real `mod` declarations and names that match
   directories, no renaming indirection.
5. Provide the same zero-cost Rust file and task-context synchronization
   APIs on L6 and L6max, including the operations needed by midi-record
   (PR #235). Neither model gets a reduced API or lower qualification bar.

Non-goals: changing the patch package layout (`<patch>/src`,
`<patch>/<model>/src`, `common/`, `linker/`, `package.toml`), changing hook
semantics, the hook ABI, the patch identity record, or the SD module format.

## Current structure

```text
patches/api/
  README.md
  patchrt.rs          # runtime: hook ABI types, records, macros; mounts config
  config.rs           # config-loader service client; mounts config_key.rs
  config_key.rs
  composed/linker/link-dynamic.ld
  l6/    mod.rs + dsp fs hooks midi mixer panel rec rtos sys usb (.rs)
  l6max/ mod.rs + cfg dsp fs gui hooks menu midi mixer nor panel rec rtos sys usb (.rs)
```

- Each model's `mod.rs` flattens its subsystem files with `include!("fs.rs")`
  and so on, so every declaration lives in one namespace.
- Declarations use macros from `patchrt.rs`: `firmware_functions!` (a typed
  `unsafe fn` at an address, plus `mod <name> { type Abi; const ADDRESS }`),
  `firmware_variables!` and `firmware_symbols!`. `hooks.rs` uses
  `define_function_hooks!`, whose first argument names the declarations
  module (`firmware_bindings;`) and which resolves
  `super::$bindings::$function::ADDRESS`.
- Payloads compile with `rustc` directly, not Cargo (`tools/patch-compile`),
  with `opt-level=z`, `panic=immediate-abort`, an immediate-abort sysroot and
  an `ld.lld` executable link that discards unused sections.

### Two ways a payload is compiled

- **Firmware build** (`tools/patch-compile/src/lib.rs`, `compile_payload_pass`
  around line 981): `<patch>/src/payload.rs` is the crate root. The payload
  declares `#![no_std]`, mounts `patchrt.rs` as `patch_api` with `#[path]`,
  mounts a one-line `firmware.rs` (`include!("../../api/<model>/mod.rs")`) as
  `firmware`, aliases it `firmware_bindings`, and mounts
  `api/<model>/hooks.rs` as `hook_catalog`.
- **SD build** (`compile_sd_relocatable_composed`, line 440): the compiler
  writes a crate root with `#![no_std]`, `patch_api` (`patchrt.rs`),
  `firmware_bindings` (`api/<model>/mod.rs`) and `hook_catalog`
  (`api/<model>/hooks.rs`), then mounts each selected patch's `payload.rs`
  as `pub mod <patch_name>`. It compiles with `--cfg sd_composed` and links
  with `patches/api/composed/linker/link-dynamic.ld`.
- The standalone relocatable SD path (`compile_sd_relocatable`) can select
  a patch-local dynamic linker script. It needs a generated root too.

To compile both ways, each payload starts with `#[cfg(sd_composed)]` /
`#[cfg(not(sd_composed))]` pairs. From `patches/midi-sync/l6max/src/payload.rs`:

```rust
#![cfg_attr(not(sd_composed), no_std)]
#![cfg_attr(not(sd_composed), no_main)]
#[cfg(not(sd_composed))]
#[path = "../../../api/patchrt.rs"]
#[macro_use]
pub mod patch_api;
#[cfg(sd_composed)]
use crate::patch_api;
use patch_api::function_entry_hook;
#[cfg(not(sd_composed))]
mod firmware;
#[cfg(not(sd_composed))]
use firmware as firmware_bindings;
#[cfg(sd_composed)]
use crate::firmware_bindings;
#[path = "../../../api/l6max/hooks.rs"]
#[cfg(not(sd_composed))]
mod hook_catalog;
#[cfg(not(sd_composed))]
use firmware::*;
#[cfg(sd_composed)]
use crate::firmware_bindings::*;
```

Boilerplate lines per payload on `e9d81a39` (lines matching these
mechanisms): din-mixer-control 21, patch-loader 22, knob-dialog 20,
efx-loader 20, midi-sync l6 and l6max 21 each, config-example 13,
menu-loader 11, rate-44k1hz 10, config-loader 9, dump-rom 9; efx-plateau
and efx-velvet have none.

`firmware.rs` shims: din-mixer-control, dump-rom, knob-dialog, menu-loader,
midi-sync/l6, midi-sync/l6max.

### Hook catalogs outside `api/`

- `patches/rate-44k1hz/src/media.rs` declares its own `mod hook_catalog`
  with `#[cfg(sd_l6)]` sites (`native_audio_clock_select`,
  `usb_start_initializer`, `rec_file_rate`, `pad_mixer_rate`,
  `rec_scan_audio_track_files`, `pad_open_wave`, `pad_validate_wave`, …).
- `patches/rate-44k1hz/src/l6max_hooks.rs` wraps the L6max sites in a
  `l6max_native_rate_hooks!($extra)` macro, so the fixed and selectable
  profiles each build their own catalog; `payload.rs` adds a
  `l6max_hook_catalog` module.
- The selectable L6max profile adds sites in `selectable.rs`. The USB-host
  profile has a separate catalog in `usb_host/mod.rs` for both models.
- `patches/config-loader/src/hooks.rs` is config-loader's own catalog.

None of these sites are in `api/l6/hooks.rs` or `api/l6max/hooks.rs`.

`define_function_hooks!` emits a `#[used] #[no_mangle]` static
`__L6_FUNCTION_HOOK_SITE_METADATA` in `.patch_hooks`. `patch-compile` reads
that section from the ELF to place hooks and strips it from the binary
(`--remove-section=.patch_hooks`, around line 1114). The Patch loader also
reads `FUNCTION_HOOK_SITES` at runtime and filters on `dynamic_dispatch`.
Stripping metadata does not remove this separate runtime data.

### Host use of the declarations

`tools/firmware-api` compiles the same declaration files on the host with
its own `firmware_functions!`/`firmware_variables!`/`firmware_symbols!`, each
of which turns a name into a `u32` address constant and registers it with
`inventory`:

```rust
pub mod l6 {
    include!("../../../patches/api/l6/mod.rs");
    pub fn symbols() -> impl Iterator<Item = &'static crate::Symbol> {
        crate::declared(module_path!())
    }
    …
}
```

`declared(module)` keeps symbols whose `module_path!()` equals the model
module exactly. Host tests, `l6dbg`, `smoke-core` and scenario `symbol`
lookups depend on it.

### Other references to the current paths

`docs/development/patch-api.md`, `patches/api/README.md`,
`patches/README.md`, `patches/rate-44k1hz/docs/development.md`,
`tools/firmware-api/src/lib.rs`, `tools/patch-compile/src/lib.rs` (lines
458–466 and 606), comments in `tools/patch-abi/src/lib.rs` (line 647, 653),
`tools/patch-core/src/lib.rs` (line 211), and a test string in
`tools/smoke-core/src/requirements.rs` (line 691,
"system_mode is not declared in patches/api/l6"). `AGENTS.md` says to
declare addresses "in `patches/api/`".

`patchrt.rs` line 29 includes the generated identity record:
`include!(concat!(env!("OUT_DIR"), "/patch_identity.rs"))`.
`patch-compile` writes `patch_identity.rs` (`identity_source`, around line
771) for both builds.

### cfgs patches use

`sd_composed` (set for composed SD modules), `sd_dynamic_module` (set for
any relocatable SD module, `--emit-relocs`), `sd_l6` (the L6 variant of a
two-model source; patch-loader and rate-44k1hz select the L6 API with it),
and `patch_feature = "…"` for feature selections.

## Target

### Directory tree

```text
patches/api/
  README.md
  firmware/                    # what the firmware has; host- and target-visible
    l6/
      mod.rs                   # `mod fs; pub use fs::*;` per subsystem
      dsp.rs fs.rs hooks.rs midi.rs mixer.rs panel.rs rec.rs rtos.rs sys.rs usb.rs
    l6max/
      mod.rs
      cfg.rs dsp.rs fs.rs gui.rs hooks.rs menu.rs midi.rs mixer.rs nor.rs
      panel.rs rec.rs rtos.rs sys.rs usb.rs
  rust/                        # what patches build on; target-only, model-independent
    mod.rs                     # was patchrt.rs: hook ABI, records, macros
    prelude.rs                 # the one `use` every payload starts with
    config.rs                  # config-loader service client
    config/key.rs              # was config_key.rs
    file.rs                    # shared file I/O and explicit close
    sync.rs                    # task-context semaphores, critical sections, task creation
  linker/
    link-dynamic.ld            # was composed/linker/link-dynamic.ld
```

`tools/firmware-api` reads only `patches/api/firmware/`.

### Module names match directories

The crate root mounts `api/firmware/<model>/mod.rs` as `crate::firmware`
and `api/rust/mod.rs` as `crate::rust`. Every name that exists only to
rename something goes away:

- `patch_api` becomes `rust`. The proc macros in `tools/patch-hook-macros`
  (`crate::patch_api::…`, for example lines 178 and 285–400 of `lib.rs` and
  `config_value.rs` line 37) and the `macro_rules!` in `patchrt.rs`
  (`$crate::patch_api::…`) are updated to `crate::rust::…` /
  `$crate::rust::…`.
- `firmware_bindings` becomes `firmware`. `define_function_hooks!` takes no
  bindings argument in the final layout and resolves
  `$crate::firmware::$function::ADDRESS`.
- `hook_catalog` stays a crate-root module, mounted from
  `api/firmware/<model>/hooks.rs`.

### Firmware declarations as real modules

Each model's `mod.rs` becomes:

```rust
mod fs;
pub use fs::*;
mod midi;
pub use midi::*;
…
```

with `use super::*;` (or specific imports) in files that refer to another
subsystem's types or constants. `hooks.rs` stays out of `mod.rs`; the root
mounts it separately.

Known host breakages to solve in the same change:

1. `tools/firmware-api` `include!`s `mod.rs` into an inline module
   (`pub mod l6 { include!(…) }`). `mod fs;` inside an inline module looks
   for `tools/firmware-api/src/l6/fs.rs`. Mount it with
   a file-backed declaration module using `#[path]`. Re-export the
   declarations under the existing public `firmware_api::{l6,l6max}`
   modules and keep `symbols()` and `symbol()` at their existing paths.
2. `declared()` compares `module_path!()` exactly. Match the declaration
   module and its descendants at a `::` boundary, or register an explicit
   model. A bare prefix must not match L6max when selecting L6.
3. The host macros must still be in scope inside each submodule: define them
   before the `mod` declarations, as `macro_rules!` scoping is textual, or
   export and import them.

On the target side, `firmware_functions!` emits `mod <name>` next to
`fn <name>`; glob re-exports carry both, so `crate::firmware::fs_open` and
`crate::firmware::fs_open::ADDRESS` keep resolving. Check that the hook
macros' `<name>::Abi` and `<name>::ADDRESS` lookups resolve through the
`pub use` glob.

### One hook catalog per model

Move all `define_function_hooks!` records to `api/firmware/<model>/hooks.rs`, including the
fixed, selectable-native and USB-host rate-44k1hz profiles and
config-loader. Compare the address, displaced length, guard, continuation
and dispatch flag before deduplicating any same-model name. For example,
the native-rate and USB-host `usb_start_initializer` entries agree
within each model. Delete the profile macros and local catalogs.

Offset and call hooks still use these records to resolve the firmware
function. The offset registration retains its offset, displaced length
and guard for that window. The call registration retains the caller's
instruction address. Named offset windows and named call sites, with new
registration syntax or compiler resolution, are outside this PR. Existing
offset, call and entry registrations keep working.

Generate two views from the same declarations:

- Exactly one `__L6_FUNCTION_HOOK_SITE_METADATA` per build, in the
  build-only `.patch_hooks` section. A patch installs what its hook
  registrations request, regardless of the other entries in the catalog.
- A runtime table with only dynamic sites, in their original order.
  Preserve the firmware loader's and host module builder's site-to-index
  mapping. Static-only entries must not enter that table, change a registry
  index, or add loaded memory merely by joining the catalog.

### Generated crate roots for every build

`patch-compile` uses one helper to write roots for firmware, standalone
relocatable SD, and composed SD builds. Preserve the existing script
selection, including patch-local static and dynamic variants, relocations,
identity generation and SD effect configuration.

```rust
// generated by patch-compile into the build directory
#![no_std]
#![no_main]
#[path = "<repo>/patches/api/rust/mod.rs"]
#[macro_use]
pub mod rust;
#[path = "<repo>/patches/api/firmware/<model>/mod.rs"]
pub mod firmware;
#[path = "<repo>/patches/api/firmware/<model>/hooks.rs"]
mod hook_catalog;
#[path = "<repo>/patches/<patch>/<model>/src/payload.rs"]
pub mod <patch_name>;
// SD builds: one more `pub mod` per selected patch.
```

Keep the generated file next to the ELF so compiler errors point at a real
file. Select the model from stock MAIN. Check existing explicit model
inputs and test fixtures when wiring this through. Do not silently select
L6max when the build cannot identify a model.

Every payload starts with:

```rust
use crate::rust::prelude::*;
```

and declares its own modules (`#[path = "../../common/recorder.rs"] mod
recorder;` and the like) as before.

`rust/prelude.rs`:

```rust
pub use crate::firmware::*;
pub use super::{
    function_call_post_hook, function_call_pre_hook, function_entry_hook,
    function_offset_hook, /* … */
};
pub use super::file::File;
```

`rust/` depends on `crate::firmware` existing. That is a contract of the
generated root; state it in `rust/mod.rs`. `#[macro_use]` on `rust` keeps
`menu_items!` and the other `macro_rules!` global, so their call sites do
not change.

Deleted by this step: every payload's `#![no_std]`/`#![no_main]`, `patch_api`
and `firmware` mounts and aliases, `hook_catalog` mounts, and the
`firmware.rs` shims. `sd_composed` is no longer needed to choose a preamble;
review each remaining use and replace it with what it actually means
(usually `sd_dynamic_module`) or delete it. Two-model sources that pick the
API with `#[cfg(sd_l6)]` (patch-loader, rate-44k1hz) get the right
`crate::firmware` from the root and drop those cfgs; behavior cfgs stay.

### Rust abstractions, zero cost on both models

Bring over only the supporting file and RTOS declarations from PR #235
(`710fbd72`). The draft supplies L6 write, seek on both models and the
missing typed RTOS calls. Verify the declarations against stock 1.10 and
the draft's evidence. Promote existing `xTaskCreate` symbols to typed
functions without changing their normalized host addresses. Verify and add
the queue-deletion primitive separately for each stock model. Recorder
hooks, state and scenarios stay in #235.

**`rust/file.rs`.** Expose the same `File` operations on both models.
Open for reading, create or replace for writing, read with an actual
byte count, write an entire buffer or report a short write, seek from
start, and explicitly close with a status result. `write_all` makes one
firmware call and checks the count. It does not retry. Use the firmware's
verified seek origin (2 in the draft), not the POSIX constant. Document
path validity and UTF-16 termination, task context and handle ownership.

Migrate `dump-rom` and `patch-loader` here. Leave both midi-record writers
to the later #235 rebase. Preserve dump-rom's short-write code and first-error
precedence over close. Preserve the loader's original open arguments
`(0, 0x100)` and its EOF probe, which uses the byte count independently
of firmware status. Use a normal `Result<usize, i32>` read for the body
and retain a narrow internal status-and-count operation for that probe.
Preserve the recorder's existing writer error policy in the migration.

**`rust/sync.rs`.** Expose a task-context `Semaphore` that can create the
empty one-slot wake semaphore, give without waiting, and take with a
caller-specified tick timeout. Surface allocation and acquisition outcomes
without changing the recorder's coalescing behavior. Provide an inline
`critical_section` helper that brackets a statically dispatched closure
with one enter and one exit. Preserve protected regions, publication
ordering, and signals made outside the critical section. Provide
`spawn_task` over `xTaskCreate` with a `u16` stack depth in 32-bit words.
Preserve the firmware status, entry point, name, parameter, priority and
output-handle behavior. Do not use the L6max wrapper that halts on failure.

Provide explicit, consuming semaphore deletion on both models. It is valid
only when the caller owns the semaphore and no task or ISR can be using it or
waiting on it. Do not implement it as a raw heap free or add implicit cleanup.
A failed task spawn returns the firmware status and leaves ownership with the
caller, who can then delete the semaphore and free its state. ISR variants
and general task lifecycle management are out of scope.

Use transparent newtypes over firmware handles and always-inline thin
operations. Preserve firmware status codes and document fixed synthetic
codes such as short write. Do not introduce implicit cleanup, allocations
beyond the firmware calls, dynamic dispatch, per-model generics or panic
paths. Audit midi-record's zero-initialized state when storing typed
handles. Preserve its valid idle representation and measure the state and
heap footprint rather than assuming a new representation is equivalent.

## Plan

One layout/API PR into `main`. Keep midi-record's product changes in PR #235.
This session does not integrate or modify #235. Verify the shared APIs and
failed-spawn cleanup with a standalone test consumer on both models. Record
the supporting declarations, caller changes and test commands for #235's
rebase and later qualification.

1. **Capture the baseline.** Pin stock packages and toolchain. Identify
   comparable builds by model, patch/profile, link mode and placement,
   including shipped SD bundles. Save sorted host symbol maps, ordered
   dynamic-site maps, applied hook records, payload bytes, `llvm-size`
   output and SD loaded memory for the layout baseline. Capture equivalent
   #235 pre-migration measurements when doing its later rebase.
2. **Move and rename files.** Move the firmware declarations, Rust
   runtime and dynamic linker script and update references. Require
   byte-identical payloads. Source paths still change the prebuilt
   fingerprint.
3. **Use real firmware modules.** Preserve host API paths and compare
   sorted name/address maps for both models. Require byte-identical
   payloads.
4. **Consolidate hook catalogs.** Preserve applied hook records and the
   ordered dynamic mapping. Separate the loader's runtime table from
   build metadata. Keep the mechanical move byte-identical. If excluding
   the six existing static-only records changes loader codegen, isolate that
   delta for review, with identical applied hooks and site indexes and no
   increase in payload or loaded memory.
5. **Generate roots and adopt the prelude.** Preserve linker and identity
   behavior. Remove cfgs that only select API imports, and keep cfgs that
   select actual model or build behavior.
6. **Add the file and sync APIs.** Add supporting bindings for both models,
   migrate the in-tree file consumers, and verify semaphore rollback
   independently on L6 and L6max. This PR owns the cleanup API and its
   verification. Leave recorder adaptation and qualification to #235.
7. **Update docs and generated assets.** Update the API READMEs,
   `docs/development/patch-api.md`, `AGENTS.md`, and the rate-44k1hz docs.
   Regenerate prebuilt files and matching accounting, and check the scenario
   schema and case snapshot. Never hand-edit generated artifacts.

Report before/after ELF sizes with `.patch_hooks` shown separately. Gate on
payload bytes and SD loaded memory for each build, without offsetting
growth in one build against savings in another. For the abstraction changes
also check that the call paths and heap/state footprint do not grow.
Matching sizes alone do not prove byte identity or behavior.

### Validation without unnecessary guest boots

1. **Default to no-boot checks while editing.** Use formatting, focused
   Cargo checks and existing tests in the affected crates. Compare host
   symbol maps, ordered dynamic-site mappings, applied hook records,
   decoded identity and menu-group order, ELF size and payload hashes,
   and decoded SD loaded length directly from host build artifacts.
   Use `cargo l6test list` and existing schema, snapshot and prebuilt
   checks for catalog and publication work. These checks do not need
   `l6test run`. Compile with stock packages where a build requires them,
   without booting stock firmware.
2. **Add only tests that earn their maintenance.** Reuse existing artifact
   readers and fixtures. Add a small Rust regression test for a new
   invariant or unexercised build path if existing checks cannot cover it.
   Do not port the emulator matrix to Rust, duplicate existing coverage,
   or mock stock RTOS or filesystem behavior just to avoid a guest boot.
3. **Batch the smallest useful guest checks.** Run them only after the
   matching no-boot checks are green and only for runtime questions that
   remain, such as installing and dispatching an SD hook, file I/O through
   the real firmware, or task-failure rollback. Reuse existing scenarios
   and bundle compatible assertions into the same boot where that preserves
   isolation. Cover both models where their firmware behavior matters.
   Select affected cases together and use `--rerun` for relevant failures,
   not a repeat of the entire selection.
4. **Qualify the final tip once.** Run required browser/native parity and SD
   loading checks on both models. Let the final `--suite stack` run cover
   included cases rather than rerunning those cases as separate suites
   against the same inputs. Follow the documented accounting workflow
   where it needs separate measured runs. Run formatting, workspace tests,
   and the web build before qualification. Read `report.json`, distinguish
   BLOCKED and FLAKY from PASS, and quote manifest and result identities.
   See [testing.md](testing.md) for case selection and accounting.

## Risks and checks

- **Host build.** `tools/firmware-api` is the only host consumer of the
  declarations; its tests, `l6dbg` and scenario `symbol` resolution must
  produce the same symbol set.
- **`define_function_hooks!` path.** It resolves sites through `super::…`
  today; with `hook_catalog` at the crate root and `firmware` beside it,
  `crate::firmware::…` works in every build.
- **Identity record.** `rust/mod.rs` keeps the
  `include!(concat!(env!("OUT_DIR"), "/patch_identity.rs"))`; the generated
  root does not change how `OUT_DIR` is set.
- **Linker scripts.** Per-patch scripts `KEEP` exported sections such as
  `.text.<hook>`; hooks are exported unmangled, so module paths do not
  change those names. Check every script still finds its entry symbol.
- **rate-44k1hz.** Its fixed, selectable and USB-host profiles and both
  models are the most cfg-heavy sources. Validate every profile with
  `wasm-patch` and its matrix cases.
- **Browser patcher.** `tools/patch-wasm/templates` come from
  `cargo l6patch prebuilt`; regenerate, never hand-edit.

## Future rebase notes for midi-record (PR #235)

When #235 is rebased later, adapt the draft on top of the layout tip. Replace both payload preambles and remove
both firmware shims. Use shared file and sync operations in the common
recorder. Keep model-specific state roots, timing, project numbering
and file naming in the model payloads, and move directory copying to
shared code. Select the L6 writable SD state with `sd_dynamic_module`.
Move #235's own hooks to the new catalog paths during that rebase.

The current draft publishes recorder state before calling `xTaskCreate`.
On failure it clears the root and frees state but leaks the semaphore. A
clear alone also does not protect a producer that has already loaded the
pointer. When adapting the recorder, pass the initialized state directly as the
new task's parameter so it can start immediately without reading the root.
Publish the root to other tasks only after successful creation. If creation
fails, leave the root unpublished, delete the still-unshared semaphore and
free the state. Verify that the intended task priority and wake behavior
are unchanged.

Use a standalone test consumer for the layout PR. Force the real task
creation call to fail after successful semaphore allocation on each model.
Verify that the test state and semaphore are released and that a normal
retry succeeds. Check live heap or attributable allocations rather than
expecting a historical low-water mark to recover. One option is a test-only
oversized stack request, after checking the stock size arithmetic and
available heap. No production injection API or recorder integration is
required. Record the results and the recorder-specific publication and
cleanup steps for #235's rebase.

Check both models against their own pre-migration baselines. Run
`l6-midi-record`, `l6max-midi-record`, `sd-midi-record --model all` and
the generated `patches-l6_*midi-record*` and `patches-l6max_*midi-record*`
cases. Check the MIDI track-length backpatch, silent takes and cleanup.
Measure the heap/state and payload in firmware and SD modes on both
models. Once the layout lands, rebase #235 and regenerate and qualify
its own shipped assets.

## Verification checkpoints

- Against `622f682f`, the source moves and subsystem modules preserved
  31 payloads byte-for-byte and all 368 original host symbol entries.
  The isolated dynamic-table change reduced the L6 loader from 6,720 to
  6,300 bytes and the L6max loader from 10,344 to 8,896 bytes, preserving
  their one and sixteen dispatcher indexes. Catalog consolidation then
  preserved all 31 payloads against that checkpoint, including both
  standalone SD examples. The L6max MIDI Sync standalone link already
  rejected mutable RAM at baseline; its supported composed link passed.
- The generated roots preserved decoded patch identities and ordered menu
  groups, guarded entry records, installed hook sites, and loaded SD size
  across the same matrix. All 31 checked payloads stayed the same size.
  The later File migration removed four bytes from the L6 loader and did
  not grow the L6max loader or dump-rom. Unused sync helpers did not change
  either loader binary. All eleven shipped SD modules kept their exact
  payload and loaded-memory sizes. Ten stayed byte-identical, and L6max
  MIDI Sync changed bytes without changing its 676-byte payload or its
  hook address. None of the 128 matched browser placement entries grew.
- A disposable probe used the patched `midi_in` task path on mixer USB
  cable 1. It checked empty take, give, coalesced give, successful take,
  and then empty take. It allocated a state and semaphore, verified the
  requested `u16::MAX`-word stack exceeded the live free heap, and observed
  `xTaskCreate` return -1. It deleted the semaphore through the stock queue
  teardown and freed the state before measuring the heap again. The normal
  retry ran and used `File` to create, write, seek, close, reopen, and read
  back the SD result. This is independent of MIDI recorder code.

| Disposable guest | Free heap before and after rollback | Patched MAIN SHA-256 |
| --- | ---: | --- |
| L6 | 163,104 bytes | `a2af9c9a7e8aaf960d46d3bb3dd35f6562f1ed2b23ca15144e8c1a364b0f7e60` |
| L6max | 160,008 bytes | `cafe9d492f00a63fd92e8346bc696daba19128135a49f4b8ff2f7aaaf16fe2a1` |

The diagnostic QEMU binary was
`1dda08fdf094ee624e6d6827c7c6fe896512e992725f2e369b1c8db391ada4ef`
(external binary, source unattested). The `l6dbg` executable was
`63aec37d8b608764092e1a6b8652cfc778fe230d00e74e16e4b0944d5d10fdf1`.
These observations demonstrate the isolated API behavior, not stack
qualification or physical device behavior.

### Reproducing the no-boot comparison

Use baseline `622f682f0d8ba73635b3dc1fca8952500ef6a52c` and the feature
tip in separate worktrees with the committed lockfiles and
`nightly-2026-08-05` (`rustc 1ed2df61a19042f231709eb05d032ae9e2cb2084`).
Use the same stock 1.10 packages and split directories in both worktrees.

| Model | Stock package SHA-256 | Split MAIN SHA-256 |
| --- | --- | --- |
| L6 | `64f1f36b8383176b5d841911fbf3c16205139a313ee88be906f313b1a98a33fb` | `827c7c5cb2a43cc3a011d4556462b8cb9539242f817ebeed7727d66a36c03799` |
| L6max | `4e20f92c9c5131ed082c0feec2b2d7d0445fb576296f11f6dace56a4fc0c9b47` | `980d92272c1f84bed200b4d2f83575202f6a00082c928d99b9e8b53af8d44461` |

For each checkout, use these inputs and output a new directory for each build.

- Use `l6patch catalog --format json` to enumerate model-supported firmware
  patches and their profiles. Build each with
  `l6patch firmware STOCK OUT --patch PATCH[+PROFILE]`, and both loaders
  with `l6patch firmware STOCK OUT --loader`.
- Use `l6patch module STOCK OUT --patch PATCH` for each manifest module
  and also for the combined L6max knob-dialog plus MIDI Sync case (repeat
  `--patch`). Build each effect pair in the manifest with repeated
  `--effect SLOT=EFFECT` options, leaving stock slots unspecified. For the
  separate standalone build, use `patch_compile::compile_sd_relocatable`
  at placement offset zero for L6 MIDI Sync and L6max knob-dialog. Record
  the unsupported L6max MIDI Sync standalone link separately.
- Diff sorted name/address pairs from `firmware_api::l6::symbols()` and
  `firmware_api::l6max::symbols()`.
  Compare applied sites from `patch.json` and the dynamic subset of the
  loader ELF's `.patch_hooks` against the `dynamic-dispatch` site's ordered
  list. Decode the ELF's `__l6_patch_info` and compare the ordered patches,
  versions, menu parents, item titles, action presence and requirements.
- Compare payload bytes with SHA-256 and ELF sections with `llvm-size -A`.
  Decode the matching manifest modules using `patch_abi::dynamic::Module`
  and compare the payload, loaded memory and ordered hook addresses.
  Match browser groups by configuration and placement rather than by
  address, since unused loader bytes affect subsequent placement.

## Qualification evidence

After regenerating the templates, rebuild `l6test` even if the subsequent
run uses `--no-build`. The driver contains the templates, not just their
paths. An earlier runner still embedded baseline bytes, so its accounting
and interrupted stack run are not evidence for this layout. Preflight now
rejects a mismatch and records the embedded source fingerprint in the
run manifest.

The rebuilt driver passed host-only browser/native byte parity on both
models (74 successful firmware and loader comparisons). It then passed
all 273 headless prebuilt accounting cases with executed result identities.
The checked-in accounting comes from that run and matches the exact asset
fingerprint. The prebuilt verification, accounting matrix check and web
capacity tests passed.

| Corrected accounting identity | SHA-256 |
| --- | --- |
| Run manifest | `828ec60a8c2330608ce0a46487b3dc5a226b9d5c4a1b8fd780297e43e83d5af5` |
| Run report | `6b36c87bacb12e25bb31f4a2011d1736f176c21d07d26296254436e26535631d` |
| Driver | `d7973e55515ba8d48859b896da69aeeb2824d62ae746714f25ce275508ceacf7` |
| QEMU (external executable, source unattested) | `9a27d2cf885e7d2183d56506be0a933951e875c84236f1d34d145d23ee5c789e` |
| Accounting assets | `f310df9742e25dc93e46fd920245eb35b158474efef7c526ef49ae611f79b2fa` |

### Final stack

The final `stack` run on `b8ccb2b548e3f645e30171d3159b36225e64b6cc`
reported 2,288 PASS and four FAIL across 2,292 cases, with no FLAKY or
BLOCKED results. Both browser parity cases, all 24 SD matrix cases, all
273 prebuilt cases, and all ten GUI cases passed. The packaged
`gui-bundle` and `gui-menu` cases recorded invocation artifacts rather
than per-case identities. The signed GUI executable was
`dbb0ecbc6424b2d46779e303e66c186319ea5e0fcaa5fd4cc3ee8f806fa62dd0`.

The four failures all passed a separate sequential rerun with the same
per-case identities, including firmware package, card, state, audio inputs
and executables. They remain failures in the original stack report and
should be treated as intermittent qualification results, not as an
all-green stack.

| Case | Model | Original failure | Firmware package SHA-256 |
| --- | --- | --- | --- |
| `sound-pad-record` | L6 | The waveform comparison could not align the captured playback | `64f1f36b8383176b5d841911fbf3c16205139a313ee88be906f313b1a98a33fb` |
| `rate-44k1hz-pad-record` | L6 | The take was 6.339 seconds, above the six-second test limit | `e5b33fb6adc189da64b03aac370d413d8a9e3533b947601a13939fe31b14186f` |
| `rate-44k1hz-usb-record` | L6max | Recording did not leave record mode after Stop | `dbabb4099e5cf64ded7d1c72f8d32b21a45561479e2e0f121ee9a6880cce0fb8` |
| `patches-l6max_menu-loader.fw_knob-dialog.sd_rate-44k1hz.usb-host.fw_spring.plateau` | L6max | The Date/Time dialog appeared instead of recorder home | `22917fbc6d67172c424ede11b20f9e2390d805595bbdd754949df43c9f235257` |

The two L6 pad cases used packages byte-identical to the baseline. The
L6max USB recording case also passed with the baseline package
`25fa169c5697e921d26f4611840332a05641206f55aaec0f2c17a8c60286ddae`.
That comparison used the same settings recipe, audio, card and QEMU,
with MAIN NOR seeded from the corresponding package. An additional
no-boot comparison reconstructed all 11,104 bytes of the new USB-host
payload from the old layout by moving byte ranges and verifying seven
branch targets and three absolute pointers. No content changes remained
after accounting for those relocations.

| Stack evidence | Manifest SHA-256 | Report SHA-256 |
| --- | --- | --- |
| Full stack | `4587ee95f0a74d3493ecff752c6b295f97828b02f97b35bb2a0fbec490c26505` | `52be13879b811aa55ef46194bd3b3c52bfe48c6911fcc9dcbf8a668407f059ca` |
| Four focused reruns | `5f8d84029f10376057113f6637cf0a2ad4d9ef493b6dd9fe4fd144aca6448c61` | `8576d40b18b2046a911969b491bf429a0515fda2e4e5c8821c7fb69a27374670` |
| L6max USB baseline diagnostic | `9c2b6e5e775ce843c9f8b52de14cf4975e762c2ee6a2532d796908e37d9b460d` | `bf36938593b8d38676dd2c61e8a6489e5edf2e71c093a468d306da20c0737f28` |
