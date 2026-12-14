# CI and releases

[Documentation index](../README.md)

## Checks

`.github/workflows/ci.yml` runs for pull requests, pushes to `main`, and manual
dispatch. It also provides the reusable checks used by the release workflow.
A lightweight Linux job selects native checks from the full diff for each
pull request or push to `main`. For changes that span several areas, it runs
the union of their checks.

| Changed inputs | Native checks |
| --- | --- |
| Markdown and documentation images, or website-only files | None |
| Packaging notices and licenses | macOS bundle and Linux AppImage |
| Platform packager | Affected platform's package and Linux workspace checks |
| Checked-in QEMU profile | The affected platform |
| QEMU board test code | Linux AppImage |
| Standalone developer tools and scenario fixtures | Linux workspace checks, plus macOS checks for `l6dbg` or `l6test` |
| Published patch accounting report | Linux checks |
| Shared inputs, including shipped SD modules, or unfamiliar paths | All three jobs |

The three existing required job names stay stable. The macOS native checks can run
without building QEMU or assembling the app bundle. `NOTICE.md` is a packaging
input, and `docs/guides/install/models.json` is compiled into the patch catalog.
Manual runs, release builds, and runs without a usable diff run all native checks.

The Pages workflow deploys after changes to website files, patch manifests and
guides used by the site, and inputs to its patch catalog and WASM builds.
On pull requests, the standalone website capacity job runs when its parser,
tests, script configuration, or workflow changes.

The Apple silicon `macos-26` runner uses Xcode 26.3, a macOS 15.0 deployment
target and the repository's pinned
Rust toolchain. Official GitHub actions are pinned to commit IDs.

- Rust checks for the native GUI, host, MIDI and diagnostic tools, and macOS packager.
- Tests for the platform keyboard shortcut, POSIX shared memory, Unix debugger
  sockets, and APFS fixture cloning.
- A build of QEMU 11.1.2 with the custom board and minimal optional dependencies.
- A check that the built QEMU exposes CoreAudio.
- App assembly, recursive dependency relocation, signature verification, and
  execution of the relocated QEMU machine-list command.
- A downloadable debug app ZIP retained as a workflow artifact for 14 days.

The workflows use no manufacturer firmware. Guest execution, native controls,
and firmware update/patch diagnostics still require local firmware and remain
local checks driven by [the consolidated smoke workflow](testing.md).

QEMU is initialized as a non-recursive submodule. Its unrelated ROM submodules
are not needed for this board. The builder stages a copy before applying model
sources; the submodule stays at its pinned commit. QEMU's configure step fetches
its own pinned build dependencies. Builds are locked to `Cargo.lock`.

Each job caches Cargo sources and compiled dependencies under a key from
`Cargo.lock`, `Cargo.toml` and `rust-toolchain.toml`. Main looks up the exact
key without downloading the cache and always builds from an empty `target/`.
It saves on a miss after removing the workspace's own crates, so each cache
holds one clean build's dependency output. A pull request can restore the
exact cache or the newest one for its platform. Release builds run without caches.

The packaging jobs also cache the configured QEMU tree, including Ninja's
object files and dependency data. A compatible restore stages the current board
sources, preserving timestamps for identical files, then runs Ninja. The cache
key separates the two platforms and fingerprints the checkout path, QEMU pin,
patches, profile, builder, and native toolchain. A board-only edit can restore
the previous compatible tree and rebuild the affected objects. On a miss or a
failed restore, CI configures and builds a clean tree. Main always configures
from scratch and saves a new cache after successful packaging when the exact
key is missing. Pull requests only restore from the shared caches, and release
builds start clean.

Warnings are errors, through `[workspace.lints.rust]` in `Cargo.toml`, in every
build of a workspace crate. A new crate needs `[lints] workspace = true`. The
all-target check is what compiles binaries outside their test harness, so it also
catches warnings that only a normal build reports. For a local build that must
ignore them, set `RUSTFLAGS=--cap-lints=warn`.

## Linux jobs

Both Linux jobs use the `ubuntu-26.04` runner, and apt retries failed downloads.

`linux` (*Linux checks*) installs the build packages from the
[Linux guide](../guides/linux.md#prerequisites) that the Rust workspace needs,
then runs formatting, all-target workspace checks, and the full Rust workspace
suite. It also checks prebuilt patch assets and runs the effect and FIR tests.

`linux-appimage` (*Linux AppImage*) runs in an `ubuntu:22.04` container. An
AppImage needs the C library it was built against or a newer one, so building
in the oldest supported Ubuntu keeps it running on older distributions while
the runner itself stays current. The container starts bare: the job installs
the native packages, Clang 21 from apt.llvm.org (Jammy's own is too old to read
profiles from current LLVM) and the pinned Rust toolchain through rustup. Its
Cargo cache uses its own `rust-jammy` key, because build scripts compiled on
the newer runner cannot run in the older container. It runs the portable QEMU
board tests, including the standalone C checks and the panel and MAIN qtests,
and runs `linux-package` to produce `L6max-Emulator-x86_64.AppImage`.
The packager
verifies that the bundled QEMU starts with only bundled and host libraries and
provides `l6max-main`, before and after AppImage assembly. `appimagetool` 1.9.1
and the type 2 runtime 20251108 are downloaded by URL and verified against
pinned SHA-256 values; the runtime is passed explicitly so the build never
fetches a moving "continuous" build.

Release builds additionally enable `deb-src` and run
`.github/scripts/release-sources-linux.sh`, which publishes the project, QEMU,
vendored Rust crates, the Debian source package of every bundled library
(at the installed version), and the sources of the AppImage runtime and tool.
It fails if any bundled library lacks a Debian source package.

Run the workflow manually (`workflow_dispatch` with *release*) before tagging to
exercise the optimized build and source collection without publishing.

## Publish a release

After CI succeeds on the desired commit, create and push an emulator version tag:

```sh
git tag -a v0.1.0 -m 'L6max Emulator 0.1.0'
git push origin v0.1.0
```

`.github/workflows/release.yml` responds to `v*` tags. Use
`vMAJOR.MINOR.PATCH` or `vMAJOR.MINOR.PATCH-suffix`; suffixed tags publish
prereleases. These are app versions, separate from firmware markers.

The release calls the same CI checks, builds an optimized app, then publishes:

| Asset | Contents |
| --- | --- |
| `L6max-Emulator-macos-arm64.zip` | Firmware-free, ad-hoc signed app for Apple silicon |
| `L6max-Emulator-x86_64.AppImage` | Firmware-free Linux x86_64 AppImage |
| `L6max-Emulator-sources.tar.gz` | macOS: tagged project, patched QEMU, locked Rust dependencies, matching Homebrew sources and recipes |
| `L6max-Emulator-linux-sources.tar.gz` | Linux: the same, with Debian source packages and the AppImage tooling sources |
| `SHA256SUMS` | SHA-256 hashes of every download |

The tag supplies the app version. The bundle's minimum OS is calculated from
its actual Mach-O deployment targets and included in the release notes.
Source collection uses the installed Homebrew recipes to fetch matching source
archives, resources, and patches, rather than potentially newer upstream sources.
Unknown library origins or missing sources fail the release before publication.

Only the publication job has `contents: write`, through `GITHUB_TOKEN`; no
additional GitHub token is needed. A draft is published after all assets upload.
Re-running a failed upload can complete the draft, while an already published
release is not replaced. GitHub Actions must be enabled in the repository.

- The app is not Developer ID signed or notarized; no Apple signing secrets are
  configured. The release notes explain Gatekeeper behavior.
- Only Apple silicon (macOS) and x86_64 (Linux) builds are produced. Intel Mac,
  universal and Linux arm64 bundles are not built.
- The hosted runner's OS differs from local development. A successful package
  check verifies construction and loader relocation, not full guest/UI behavior.
