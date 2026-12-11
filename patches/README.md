# Firmware patches

Each patch lives in its own directory named for the feature. Commit source and
reproduction instructions here; firmware packages and generated payloads stay
in ignored output directories.

## Catalog

Each package's `package.toml` is the catalog record for its name, version,
GitHub author, user-facing copy, supported models, installation methods, and
web/emulator visibility. `patch-core::patch_catalog()` enumerates
those records; the web catalog is exported from that API when the site builds.

The emulator's **File → Firmware Patches…** list and the browser patcher read
the same package catalog. CLI and test tools also use it to check model support
and resolve dependencies. See [getting started](../docs/getting-started.md).

## Directory layout

```text
patches/
  README.md
  api/
    rust/              # Shared no_std patch runtime and macros
    firmware/          # L6 1.20 and L6max 1.10 declarations by subsystem
    linker/            # Shared SD module linker script
  <patch-name>/
    package.toml        # Identity, version, author, support and display metadata
    README.md            # User guide for website-listed patches
    docs/                # Implementation, build steps, and validation
    common/              # Optional code shared across model profiles
    l6/                  # Optional L6 profile
    l6max/               # Matching profile when L6 is also supported
      README.md          # Optional model-specific user notes
      src/               # Payload and helpers
      linker/            # Linker script when injecting compiled code
```

`midi-sync/l6/` and `midi-sync/l6max/` contain the separate firmware profiles,
including their payload and linker scripts. Shared firmware bindings and
hookable-site catalogs live under `api/firmware/<model>/` and are selected for the
matching MAIN image.

Create only the files the patch needs. A change to existing instructions may
not need a compiled payload or linker script. Keep patch-specific types and
helpers with that patch, and declare firmware addresses in the shared model
subsystems. Use the builder-generated continuation when hook metadata declares
one.
The builder mounts the [shared runtime](api/README.md). Payloads that use
it import `crate::rust::prelude::*`.
The [Rust patch payload API guide](../docs/development/patch-api.md) explains
the function attributes, shared hook catalog, and generated hook metadata.
The builder generates displaced-code continuations for entry hooks, a
register-preserving veneer for each static offset hook, and call dispatchers
for call-site hooks. Keep remaining hand-written assembly for loader dispatch
and other architecture-specific logic scoped to the matching model and
firmware revision.

## Heap headroom

Static firmware space and dynamic heap are separate budgets. The L6max
1.10 package layout and limits are described in [MAIN growth](../docs/emulator/storage.md#l6max-110-main-growth);
SD-loaded modules and their registry allocate from the firmware heap. Neither
package padding nor an emulator run proves safe physical RAM usage.

Both 1.10 MAIN images run a FreeRTOS heap_4 allocator: 511,984 usable bytes on
L6 and 511,992 on L6max. Emulator observations, from a setup-complete state:

| Model | Firmware and activity | Free | Lowest free | Allocations | Frees |
| --- | --- | --- | --- | --- | --- |
| L6 | Stock: idle, recording a take, playing it back | 163,104 | 163,104 | 203 → 205 | 1 → 3 |
| L6 | midi-sync: idle, recording, playback | 163,104 | 163,104 | 203 → 205 | 1 → 3 |
| L6 | midi-sync with encoder turns, recording and playback (`l6-patch-heap`) | 163,104 | 163,104 | 205 | 3 |
| L6 | midi-recorder: two takes, the first with MIDI on every source (`patches-l6_midi-recorder.fw.prebuilt`) | 148,736 | 148,736 | 211 | 5 |
| L6max | Stock: idle, recording a take, playing it back | 160,008 | 160,008 | 197 | 0 |
| L6max | Stock after switching to the USB card reader | 157,568 | 157,568 | — | — |
| L6max | knob-dialog, midi-sync and din-mixer-control: idle, recording, playback | 159,960 | 159,960 | 198 | 0 |
| L6max | Those three patches with knob popups, recording and playback (`l6max-patch-heap`) | 159,960 | 158,160 | 199 | 1 |
| L6max | midi-recorder: two takes, the first with MIDI on every source (`l6max-midi-recorder`) | 145,640 | 145,640 | 201 | 0 |

L6 allocates and frees one block each when recording starts and when playback
starts; L6max allocates only at start-up in these runs. A patch that allocates
from this heap shares it with the firmware, so measure its lowest point while
the patch is busy:

- `l6dbg`'s `heap` step reports the counters at any point in a recipe.
  [`heap-load-l6.toml`](../tools/l6dbg/recipes/heap-load-l6.toml) and
  [`heap-load-l6max.toml`](../tools/l6dbg/recipes/heap-load-l6max.toml) take
  them at idle, while recording and during playback; add `--patch NAME` to
  measure a patch.
- `l6test`'s `expect-heap` step fails a scenario whose lowest point falls below
  `minimum_free`. The `l6-patch-heap` case runs midi-sync; `l6max-patch-heap`
  runs knob-dialog, midi-sync and din-mixer-control. Both require 128 KiB to
  stay free. Other patches and SD-loaded modules need their own measurements.
- The Debug window and `cargo l6ctl rtos heap|tasks` inspect live heap blocks
  and estimated task-stack headroom on supported L6 1.20 and L6max 1.10 images.

Both read the counters only after checking that the model's `pvPortMalloc` and
`vPortFree` match their 1.10 code in guest memory (L6 `0x8006de78` and
`0x80073f48`, L6max `0x80085478` and `0x8008e588`), so they work on any patched
image that leaves the allocator alone. Sound-pad playback and card-reader
transfers have not been measured.

## Catalog metadata

Set the user-facing `title`, `category`, and `visible` flag in
`package.toml`. A visible patch still needs a direct browser firmware build or
a published SD module to get a standalone gallery card. Use the `system`
category for infrastructure patches that should be linkable but not offered
on their own. The build-facing `kind` is separate.

Use `requires` to bundle a dependency, either for a package or for one of
its features. Use `[[package.peers]]` for runtime relationships with already
installed patches. Each peer names its `package` and explains its `purpose`.
Omit `optional` for a required peer. Set `optional = true` when it only
enables extra behavior. A peer can apply to specified `models`. Peers never
change what the patch builder installs. The generated catalog adds dependency
links for SD loading and effect replacement automatically.

## Adding a patch

1. Create `patches/<patch-name>/package.toml` with its identity, version,
   GitHub author, supported models, and installation methods. Write a
   user-facing `README.md` explaining what the patch does, which mixers it
   supports, how to use it, and any limits that affect users. Only document
   installation requirements that are specific to the patch. Put firmware
   versions and hashes, implementation details, build steps, and testing
   (including emulator results) in `docs/development.md`, linked from the README.
2. Put payload code in `src/` and placement rules in `linker/`. Document space
   limits and any RAM allocation or persistence behavior. Check heap use as
   described in [heap headroom](#heap-headroom).
3. Build with the shared [`l6patch` tool](../docs/development/tools/l6patch.md).
   Use `firmware` for a patched update package or `module` for a composed SD
   module, as supported by the package. Use a new output directory.
4. Review the generated `patch.json` for the input and output identities,
   placement and hook edits. The builder checks firmware and hook guards
   and rejects incompatible writes.
5. Document emulator checks and hardware findings separately. List known
   limitations as bullets. The web and emulator catalogs update from
   `package.toml` automatically.

Run host commands from the repository root to use its pinned Rust toolchain.
Use a root output directory named `firmware-<patch-name>-<revision>/`, already
covered by `.gitignore`; never place extracted proprietary firmware in `patches/`.
Read any displaced instruction bytes from that local input during compilation;
commit the veneer logic and validation metadata instead of copied firmware bytes.

The builder checks each selected patch against the model and installation
support in `package.toml`. Patches that hook the same function can be
combined; compatible shared entry and call hooks run as an ordered chain.
If `--patch` is omitted, firmware detection selects
`knob-dialog` on L6max and `midi-sync` on L6. Explicit `--patch` values remain
model-checked, and the builder rejects an unsupported selection. `--patch` may
repeat for compatible profiles. L6max payloads start at `0x80108000`; the L6
payload starts aligned after the exact supported MAIN image and consumes erased
`padding_before_secondary` bytes. Each linker script takes its base from
`PAYLOAD_BASE`. The builder checks hook regions against the input and chains
compatible shared entry and call hooks. Overlapping offset hooks remain errors.
Before combining another patch, verify shared resources (RAM, heap, locks,
callbacks) and input hash expectations, and document the combination in each
patch's development notes.
