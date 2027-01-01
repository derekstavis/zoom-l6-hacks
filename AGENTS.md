# Working in the tooling repository

For a guarded single-read sample of live allocator counters, use
`l6ctl heap-counters` or `OwnedControl::heap_counter_reader()`; `rtos heap`
also traverses and validates the full heap and has different costs and semantics.

This repository owns the simulator, package/patch tools and executable tests.
Keep changes on a feature branch until the user approves a merge.
Follow the [pull request conventions](CONTRIBUTING.md#pull-requests)
for squash messages and validation comments.

For new patches, use the [local patch-authoring skill](.agents/skills/l6-patch-authoring/SKILL.md)
and the [patch authoring guide](docs/development/creating-a-patch.md).

Read `docs/development/current-status.md`, then `docs/development/testing.md`
for where tests live, suites, and how to add a case or a patch's checks. Use the
suite driver: `cargo l6test list`, `cargo l6test run`. Paths in scenarios,
includes and specs are written from the repository root. Use Tombi's language
server (or `uvx tombi lint`) for fast feedback while editing case and fragment
files; `cargo l6test list` is the authoritative check and needs no firmware.
Write scenario behavior as named, independently reported steps and reuse existing
fragments. Use typed `l6ctl`/host APIs for emulator interactions; keep test
orchestration and assertions in `smoke-core`. Preserve shared deadlines, cleanup,
model scopes, and deliberate observation windows when splitting operations.
See `docs/development/tools/l6test.md#writing-declarative-scenarios`.
For focused runtime observations outside qualification, use
`docs/development/diagnostics.md`: `cargo l6ctl` inspects an already running
emulator started with `--control-socket`, while `l6dbg` starts a disposable
guest for scripted observations. Use `cargo l6ctl rtos` for the running guest's
guarded FreeRTOS snapshots; see `docs/development/tools/l6ctl.md` for the JSON
schema, supported revisions and live-sampling limits. Rust callers can use the
`l6ctl` crate for typed socket requests or borrow an existing host engine;
socket input receipts mean enqueue, not guest acknowledgement.
`cargo l6ctl input status main|panel` exposes aggregate per-channel counters;
they cannot attribute an acknowledgement to a particular caller.
Local firmware package and audio paths belong in ignored `config.toml`; never commit
firmware, SD cards, saved flash, generated analysis artifacts or runtime logs.
`--cache DIR` keeps built artifacts between runs; keep it local and ignored, and
run `--verify` without it so every artifact is rebuilt; see
`docs/development/testing.md#artifacts`.

Validate without booting a guest when practical. Prefer existing focused Rust
tests, build/artifact checks, and `cargo l6test list` for what they can prove.
Add a Rust test only for a distinct coverage gap; do not duplicate emulator
scenarios or mock firmware behavior just to avoid a boot.

For behavior that needs a guest, follow the tiers in
[Test strategy](docs/development/testing.md#test-strategy). For each PR, batch
the smallest case set that covers the change (`--case`, globs, `--rerun`); for a
change to one patch, its own cases and `--suite patches-pairwise --patch NAME`.
Run `--suite stack` once at the top of a stack, adding `--patch NAME` when the
stack changes only that patch. Run `--suite deep` (every patch combination)
instead when the stack changes a layer every patch shares: `patches/api/`, the
Patch loader, the patch tools, the case generator or a shared fragment. Do not
shrink a suite without an invariant test for what it stops running. Do not
separately rerun coverage already provided by the same qualification run. Fix
failures in the PR that owns the cause. Run one suite at a time; use the
default `--jobs`. Every run skips tests the committed
[baseline](docs/development/testing.md#the-baseline) holds as up to date and
writes back what it ran; commit that diff with the change, never edit it by
hand. Preview with `cargo l6test plan`, and `--explain` a surprising test. The
harness is not in a test's key: `--force` the tests a harness or QEMU change
affects. Pass `--verify` to every deep run.

Resolve source conflicts before regenerating prebuilt assets, scenario schemas,
or the case matrix snapshot. After a rebase, check the artifacts at each changed
PR tip from the bottom of the stack up. Do not hand-edit generated files or copy
the final tip's artifacts into a lower PR. See
[Regenerating after a rebase](docs/development/testing.md#regenerating-after-a-rebase)
for commands and when to use them.
Before pushing changes to shipped patch assets or measured workloads, run the
local accounting checks in [Generated patch matrix](docs/development/testing.md#generated-patch-matrix).
Refresh stale measurements by rerunning the prebuilt cases with `--records` of the
published report, not by editing the report.

When changing the accounting schema, prebuilt case IDs or manifest fields,
update the [website reader](web/src/lib/capacity-data.ts) and its
[capacity tests](web/tests/capacity-data.test.mjs) in the same PR. Run
`npm --prefix web run test:capacity` against the published report and manifest.

Read `results.json`, not the exit code alone: BLOCKED cases did not run, and
FLAKY is a timing flake to report, never a pass. Use short hashes from
`manifest.json` and each result's `identity` in validation comments, and say
how many results were up to date and from which runs (`recorded_in`).

Before suites, use execution permissions that allow POSIX shared memory and
inherited sockets. Shared Git worktrees need access to their parent Git metadata.
These requirements cannot be granted by this file; request the tool's required
execution permissions directly rather than repeatedly retrying a denied suite.
The user authorizes POSIX shared memory access for this project; this does not
override restrictions imposed by the execution environment.

Both GUI and headless scenarios use `smoke-core`, `PanelFeed` and `PanelData`.
Keep assertions out of GUI adapters. Prefer guest-time readiness/output checks
with bounded wall deadlines. A static OLED is valid. L6 has six rings and no screen;
L6max has eight rings. Do not substitute one model's persistent state for the other.
For UI behavior, compare rendered pixels with reviewed reference images using
`expect-display-image`; memory and state assertions can supplement these checks,
but do not prove that the UI rendered correctly. The 128×64 PNG references live
in `tests/emulator/references/` or a patch's `tests/emulator/references/`.
Record or refresh them with `--update-references`, review every image it lists
in the diff, then rerun without the flag before committing.

Use the reference manual for peripheral behavior. Preserve compatibility
exceptions with explicit model scope and evidence. Scope compatibility
behavior to the corresponding firmware revision. Declare each new firmware
address once, per model and revision, in `patches/api/firmware/`, and use it from host
tools and tests through `firmware-api` (`l6::name`, `l6max::name`) instead of a
literal; scenario files name them with `symbol`. Type declarations and keep
patch-owned state out of the firmware API, per
[firmware declarations](docs/development/patch-api.md#firmware-declarations).
`l6dbg` still contains literal addresses; move one to a declaration when you
touch it.

L6 and L6max scenarios also run on the high-level emulator; report its results apart
from QEMU's and never as qualification. Use them to find failures before a QEMU
suite or accounting refresh. Close an HLE-only failure or accounting difference in the HLE's
models, from behavior observed on QEMU, never in a patch or case. See
`docs/development/tools/l6-host-hle.md`.

A source commit or QEMU version string does not identify a QEMU executable.
The driver pins external QEMU binaries and explicitly marks their source as
unattested.

Read the existing working-tree status before editing. Preserve unrelated changes.
Never merge or squash history implicitly.

Follow [firmware revision maintenance](docs/development/firmware-revisions.md)
for L6 and L6max releases. Keep firmware facts in the subsystem docs and
release differences in [the firmware changelog](docs/firmware/changelog.md).
Record run-specific results and unresolved failures in PR comments.

Before finishing any change, sweep the related documentation, including README
files, user guides, tool references, and agent instructions. Check commands and
claims against the implementation, manifests, or test cases. Update stale text
in the same PR. Keep one authoritative home for each instruction or fact and
link to it from other pages. Link to generated data for measurements, and
verify links and anchors when moving content.

Keep this file to rules and pointers; details belong in `docs/`.
