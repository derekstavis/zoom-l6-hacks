# Testing workflow

Run commands from the tooling repository root. Start with [current status](current-status.md).
This guide covers executable checks for the emulator and its tools.

## One entry point

```sh
cargo l6test list
cp config.example.toml config.toml
# Edit config.toml: set the paths to your stock L6 and L6max update packages.
cargo l6test check --config config.toml
cargo l6test run --suite quick --backend both
```

`cargo l6test` is an alias for `cargo run --offline --locked -p l6test --`,
defined in `.cargo/config.toml`; the longer form works the same.

`check` validates the selected jobs and configuration and checks shared memory
without launching firmware. To inspect job selection without local firmware,
use [filtered `list`](tools/l6test.md#commands). `run` builds selected binaries
once, including QEMU when needed unless `--no-build` is given. It copies those
executables into the run so their hashes identify what ran, starts
each case with fresh state and card, and supervises every process group. Cases read
their scenarios from the repository in place; only the selected generated
scenarios are parsed and written, into the run's `generated/` directory. Run suites from a worktree that does not change
during the run. A supplied output directory must not exist. Paths in the local file
are relative to that file.

Each scenario declares what it runs from, so the local file only supplies firmware:

| Scenario key | Purpose |
| --- | --- |
| `state` | Boot from [`tests/emulator/fixtures/states`](../../tests/emulator/fixtures/states)`/<model>-<state>.toml`, an [`l6nor` state spec](tools/l6nor.md#state-specs). By default `setup-complete`; `"none"` starts from first boot. |
| `card` | Build [`tests/emulator/fixtures/cards`](../../tests/emulator/fixtures/cards)`/<card>.toml` for the case's model each run; `empty` by default, and `"none"` attaches no card. |
| `patches` | Apply named guarded patches to the model's package, using the same implementation as the browser patcher. |
| `installed_patches` | Have the engine install named patches on a device seeded with the stock firmware, as `--patch` does. |
| `installed_sd_patches` | Have the engine install the Patch loader and write the named patches' hosted modules to the case's card, as `--sd-patch` does. |
| `update_patches` | Build the case's update package from the model's package, per model, for example `{ l6 = ["midi-sync"] }`. |
| `update_fixture` | Stage an isolated stock L6, synthetic L6max valid or bad-checksum, one-byte checksum-corrupted stock L6max, or browser-built L6 MIDI, L6max MIDI, knob, or combined knob and MIDI update card. The update and actual card are hashed before execution; patched updates additionally pin the patch report and unpacked verification firmware. |
| `gdb` | Enable the case's debugger socket. |
| `audio_device` | QEMU audio-device syntax, with `{logs}` as the case's log directory. |
| `audio_input` | Audio assigned to input channels; see [audio input](../emulator/audio.md#input). |

A state spec seeds MAIN NOR from the case's firmware and commits the declared settings
with the firmware's bank protocol. It also writes the declared panel RTC calendar and,
for L6max, a pre-programmed panel. It boots without the startup prompts, so scenario
steps marked `setup_input` are skipped. No extra guest runs, and the spec hash and the
applied report are recorded in `inputs.json`.

Use saved pad assignments from a card spec unless the Editor or menu is what the case
tests. Use an empty card for cases that compare the home screen across reinsertion: a
card holding a recorder project shows a new project named from the guest clock.

The driver bypasses GUI demo-media and installer defaults. Headless and GUI runs receive
the same explicit firmware, card, state and audio backend. Inputs are never
modified. The factory-protocol scenario creates its own disposable jig card and state
under the case artifact directory, and their hashes are recorded in `inputs.json`.

## Local configuration and case files

`config.toml` is private machine configuration, shared with the emulator; the example is
[`config.example.toml`](../../config.example.toml). The driver reads only its `[firmware]`
table, with the stock update package of each model. Cases for a model without one are
BLOCKED. Input audio, the SD card and device state come from each case's scenario.

Options choose what a run tests, without editing files:

| Option | Purpose |
| --- | --- |
| `--config FILE` | Use another configuration instead of `config.toml` in the working directory. |
| `--qemu BINARY` | Test another QEMU. Without it, the driver uses the repository's, building it unless `--no-build` is given. The report records the hash of the binary used, and a run fails if it changes. |
| `--app PATH` | The macOS `.app` or Linux AppDir for the packaged application cases. Without it, those cases are BLOCKED. |

Card spec details:

- A card spec is a TOML file declaring a card's contents, like the ones in
  [`tests/emulator/fixtures/cards`](../../tests/emulator/fixtures/cards). It names `version = 1`,
  with optional `directory` (a list of paths). A spec without `model` serves both
  models; its `[l6]` and `[l6max]` tables replace top-level fields for one model,
  so `[[l6.sound_pad]]` gives the L6 its own pads. A spec naming `model` serves only
  that model.
  `system_file` defaults to `true`; `false` leaves the file out (see
  [card layout](../emulator/usb.md#card-layout)). `[[sound_pad]]` blocks take `pad` (1–4), `file` (a path on the card),
  optional `mode` (`one-shot`, `loop`, or `hold`; default `one-shot`), and optional
  `level` (0–59; default 49).
  Each `[[file]]` has a `path` from the card root, with parent directories created as
  needed, and one source: `tone` (`hz`, `seconds`, `amplitude`), `loop-tone` (`hz`, `seconds`, `amplitude`; no fade, so it loops cleanly when each loop holds whole cycles), `sweep` (`low_hz`,
  `high_hz`, `seconds`, `amplitude`), `levels` (`hz` and `steps`, each with `seconds`,
  `left`, and `right`), `copy` (a host path from the repository root), or `text`. Generated
  audio is 48 kHz stereo 32-bit float by default. For `tone`, set
  `sample_rate` to generate a WAV at a different rate. On L6max, each `[[project]]` (`name`, `hz`,
  `seconds`, `amplitude`, and optional `level`, the mixer level of every channel,
  default 0, which plays silently) writes a recorder project under `RECORDER`, with its settings
  file, eight tracks, and a master.

  ```toml
  version = 1
  model = "l6max"

  [[file]]
  path = "SOUND_PAD/PAD4/SWEEP.WAV"
  sweep = { low_hz = 100.0, high_hz = 8000.0, seconds = 6.0, amplitude = 0.7 }

  [[sound_pad]]
  pad = 4
  file = "SOUND_PAD/PAD4/SWEEP.WAV"
  level = 30
  ```

### Updating firmware

Use the [firmware revision workflow](firmware-revisions.md) for either model.

### Where tests live

| Path | Holds |
| --- | --- |
| `tests/emulator/cases/<area>/` | Device behavior cases, by area: `boot`, `panel`, `audio`, `midi`, `usb`, `storage`, `app`, and `patching` for cases that combine patches or exercise patch infrastructure. |
| `tests/emulator/cases/<model>/<area>/` | Cases that run on one model only. |
| `patches/<name>/tests/emulator/cases/`, `…/cases/<model>/` | A patch's own cases; the Patch loader's cases live in `patches/patch-loader/`. |
| `tests/emulator/fragments/`, `patches/<name>/tests/emulator/fragments/` | Step fragments shared by several cases, next to the cases that include them. |
| `tests/emulator/references/`, `patches/<name>/tests/emulator/references/` | Reviewed 128×64 display images, next to the cases that compare against them. |
| `tests/emulator/fixtures/states/`, `tests/emulator/fixtures/cards/` | State and card specs, shared by every case. |

A case that runs on both models lives once, in its area; a case that runs on
one model lives in that model's folder directly under `cases/`. `cargo l6test
list` refuses a case in the wrong place either way.

### Case ids

A case's id is its file's path below `cases/`, with `/` written as `.` and
without `.toml`; nothing in the file repeats it. A patch's own case starts
with `patches.<patch>`, and a single-model case starts with its model:

| File | Case id |
| --- | --- |
| `tests/emulator/cases/audio/audio-path.toml` | `audio.audio-path` |
| `tests/emulator/cases/l6max/boot/state-spec.toml` | `l6max.boot.state-spec` |
| `patches/patch-loader/tests/emulator/cases/sd-midi-absent.toml` | `patches.patch-loader.sd-midi-absent` |
| `patches/looper/tests/emulator/cases/l6max/looper-ui.toml` | `l6max.patches.looper.looper-ui` |
| generated | `<model>.matrix.…`; see [Generated patch matrix](#generated-patch-matrix) |

Ids use lowercase letters, digits and `-`, levels separated by `.`. A test,
one case on one model and backend, is named `test.<model>.<id>.<backend>`,
where a single-model case's model is not repeated:
`test.l6max.boot.state-spec.headless`, `test.l6.audio.audio-path.gui`. Two
cases may not name the same test.

### Addresses

Every test and artifact has an address, `<kind>.<model>.<subject>[.<backend>]`,
which `plan`, `--force`, `--explain` and `artifacts.json` use:

| Kind | What it names | Example |
| --- | --- | --- |
| `source` | a repository file, or the configured firmware of a model (no model level) | `source.firmware/l6max` |
| `package` | a patched update package | `package.l6max.fw-midi-sync` |
| `loader` | a package with the SD Patch loader; `hosted.` for the browser patcher's | `loader.l6max.hosted.stock` |
| `firmware` | an unpacked package; `.booted` adds its patch report | `firmware.l6max.fw-midi-sync.booted` |
| `modules` | SD modules; `hosted.` for the website's | `modules.l6max.sd-knob-dialog_fx-plateau@room` |
| `card` | a card image or a staged update | `card.l6max.update.patched-midi` |
| `flash` | NOR state built from a spec | `flash.l6max.factory` |
| `test` | one case on one model and backend | `test.l6max.boot.boot.headless` |

Patch sets use the [generated case](#generated-patch-matrix) notation, or
`stock`. The tool that built an artifact is recorded beside it, not in its
address. Addresses are labels: two artifacts built from different inputs may
share one, and `artifacts.json` tells them apart by key. A test's run directory
is its address without `test.`, shortened past 200 bytes with a digest.

### Case files

A case file is a scenario (see [the format](scenario-format.md)) with a
`[case]` table saying how the driver runs it:

```toml
version = 1
models = ["l6", "l6max"]
state = "setup-complete"
card = "empty"

[case]
suites = ["devices", "regression", "full"]
volatile = true
no_sd = true
environment = { L6_AUDIO_TRACE = "1" }

[[step]]
action = "wait"
until = "boot-ready"
```

A file with only a `[case]` table either runs another case's scenario
differently (`scenario`, such as `l6.panel.ui-input-gui` running
`l6.panel.ui-input` on the GUI backend) or, naming no scenario, drives the packaged application. Both
need `models`; a case with its own scenario takes them from the scenario.

| `[case]` field | Default | Purpose |
| --- | --- | --- |
| `suites` | `[]` | Suite names that include this case; an empty array means select it only with `--case`. |
| `scenario` | the file itself | Another case's scenario file, from the repository root, for a file without its own. |
| `models` | the scenario's | Models of a case without its own scenario (`l6`, `l6max`). |
| `environment` | none | Environment for the case process. `{logs}`, `{package}`, `{l6_package}` and `{app_qemu_sha256}` expand. |
| `gui` | `false` | Run on the GUI backend only. |
| `volatile` | `false` | Discard persistent-state templates for this case and run without persistent state, unless the scenario declares a `state`, which is rebuilt for the case. |
| `no_sd` | `false` | Do not attach the scenario's SD card. |
| `expected_failure` | none | Array of tables with `model`, `step`, `contains` and `reason`. Match a known failure only at the exact scenario step and when its error contains the specified text. A matching failure is XFAIL; an unexpected pass is XPASS. |
| `blocked` | none | Human-readable reason to report this case as BLOCKED. |
| `wall_timeout_s` | `900` | Per-case host wall limit. |

A case without a scenario runs the packaged application and is BLOCKED
without `--app`.

The local configuration, `[case]` tables, and scenario headers reject unknown
fields. Scenario action blocks are tagged by the required `action` value and
their action-specific fields are strict; use the documented common step fields
and action schema. Every `scenario`, `include` and reference image path is written from the
repository root.
`l6test`'s focused [command reference](tools/l6test.md) summarizes selection
flags and links to the full scenario schema.

Use the required execution permissions before starting suites: QEMU needs
POSIX shared memory and inherited sockets. Git operations on a worktree need
access to its parent repository's metadata. Repository instructions cannot
grant sandbox permissions; the calling environment must provide them.

## Suites and isolation

[`tests/emulator/suites.toml`](../../tests/emulator/suites.toml) declares every
suite with a description of what it covers; this page does not repeat them. A
case naming an undeclared suite fails to load. A suite's `includes` lists other
suites whose cases it also runs: `stack` runs `full`, `sd-matrix` and
`patches-stack` for the top of a stack, and `deep` runs `full`, `sd-matrix` and
`patches-deep`, a larger covering of the combinations. `l6test list` shows each case's suites. The generated
`patches` suites are described under [Patch combinations](#patch-combinations);
which suite to run when is under [Test strategy](#test-strategy).

Select single cases with `--case`, for example `--case boot.boot` for the shared
sweep/readiness gate only, `--case panel.encoder` or `--case panel.mute`.

Validation is tiered; see [Test strategy](#test-strategy). Runtime varies with
matrix size, host and backend.

Up to `--jobs N` cases boot a guest at once (by default a quarter of the
host's cores, at least 1). Planning artifacts and keying tests run on every
core, a little ahead of the guests, so a run whose tests are mostly
[up to date](#records) is not limited to N. Every execution holds a share of the cores
(cores divided by N): a guest holds one of the N slots and its share, and a
host-side case such as patch parity, which boots no guest, holds only its
share and uses that many threads. Host work therefore cannot slow the guests
running beside it. A case waiting to execute shows as such in `l6test watch`
and in its timings. Scenario waits and the headless boot
waits count guest time and fail only when the guest stops advancing, so
concurrency lengthens wall time. Many device operations that run the guest
under GDB still have fixed wall-clock limits; keep N well below the core count,
since an oversubscribed host can exceed them. GUI cases run alone. Native MIDI
endpoints are namespaced per guest; patch builds call the `l6patch` library API
and write into each case's artifact directory. Debugger sockets and other
scenario-generated files are isolated by case. Shared firmware-cache
publication uses unique staging directories and atomic rename. `--jobs 1` runs
cases sequentially.

Add `--model l6` or `--model l6max` to focus a run. `--backend both` runs
identical shared scenarios through headless and GPUI adapters on separate
copies of the same state and card. Legacy cases execute their declared backend only;
a low-level diagnostic pass does not qualify GUI parity.

GUI scenarios use the release-profile GUI executable; patch fixture builds use
the debug-profile procedural macro artifacts. `--no-build` reuses those
existing artifacts. `cargo l6test` still builds the driver when needed. If you
invoke the driver binary directly, rebuild it after regenerating prebuilt
templates. Preflight checks the embedded template fingerprint against the
checkout and records it in the run manifest. Recorded executable hashes
identify binaries but do not attest that they were built from current sources.
The driver pins QEMU by binary hash and records it for every run. A source checkout
hash alone never identifies that binary. An external binary is never rebuilt or
replaced.
When Git provenance cannot be read, `manifest.json` records
`git_provenance_error` and leaves the checkout identity fields null.

Boot readiness requires the model's six or eight rings to reach
all-lit and settle for one guest second; L6 also needs a lit editing-mode
lamp, and L6max needs display pixels. On template and fresh state, L6max also
waits for a 12 guest-second floor: its first-boot Date/Time editor appears at
about 9 s, after a card popup, with no lamp change. Spec-built state boots
straight to its home screen, so it skips the floor; L6max then also requires one
guest second without a new display frame. Both sweeps end within 5 guest
seconds. Shared control scenarios then wait until every visible ring holds a
restored value (on L6, also a lit mode lamp), select LEVEL unless it is already
lit, verify its lamp, and wait for stable panel outputs before capturing
per-control baselines. A static OLED
frame is valid and must not be treated as a stopped guest clock.

Steps marked `setup_input` confirm the L6max startup SD prompt or the startup prompts,
for cases that boot without a state spec. A case with a `state` boots straight to the
recorder, so the driver skips them and records `execution_spec_state` in `inputs.json`.

## Results and evidence

A passing case keeps only its evidence: JSON results and identities, logs,
text and display captures. Its card, NOR state, firmware copies and traces are
removed when it passes, because the guest's writes (recordings in particular)
would otherwise fill the disk across a large suite. Failed, blocked and flaky
cases keep everything. Pass `--keep-artifacts` to keep every file.

The printed artifact directory contains:

- `results.json` and, for completed suites, `summary.md`: matrix and outcome.
  See [Results](#results) below.
- `artifacts.json`: every artifact the run's tests depend on; see
  [Artifacts](#artifacts).
- `progress.jsonl`: live suite events and per-attempt progress streams, displayed with
  `cargo l6test watch /path/to/run` from another terminal. Closing the viewer
  does not stop the run; the report remains the authoritative result. The watcher shows
  wall time since the current step or runner startup phase started, including on late
  attachment. Failed steps show their names and error details, including after a late
  attachment. Deferred assertion failures remain visible while later steps collect
  evidence and are attributed to their original steps. The summary lists completed runner phases and steps for each case
  and attempt; steps are sorted by wall time.
  An interrupted step has no completed duration. These wall-clock measurements
  may be affected by host load or system clock changes; they are not guest time. File
  notifications wake a background progress reader, which also checks for missed
  notifications once per second. The terminal render loop remains independent.
- `manifest.json`: source revision, dirty diff/untracked hashes, scenario,
  generated-scenario and board/patch hashes, driver binary and pinned QEMU
  identity.
- `generated/`: the selected generated scenarios this run wrote, such as the
  `patches` suite's.
- `cache/`: the run's artifact cache, unless `--cache` keeps one elsewhere.
  See [Artifacts](#artifacts).
- Per-case `inputs.json` and `invocation.json`: selected fixture content hashes,
  execution options, executable hash, exact arguments and declared environment.
- `scenario.json`: shared assertions, failed step, last state and bounded events.
- `stdout.log`, `stderr.log`, QEMU trace, LCD PNG and ASCII preview; named checkpoints also retain PNG/ASCII.
  SD tracing selects `sdhci.trace`; other runs use `engine.trace`. Restart logs
  live under the case's `restart/` directory.

Mapping assertions wait for quiet visible rings and UART reports before advancing
(one guest second by default, three in the full-ring fragment); this prevents intermediate values being mistaken for
completed actions. L6 compares only its six physical rings.

Default artifact directories are short paths under `/tmp` so Unix socket paths
fit platform limits. Retain useful runs outside temporary storage before cleanup.
`--output /short/new/path` selects a retained location. Completed cases are written
incrementally. Exit 0 means PASS, explicitly matched XFAIL, or FLAKY
without `--strict`; 1 means FAIL or XPASS (or FLAKY with `--strict`); 2 means
BLOCKED. Read the outcome rather than inferring a clean pass from exit 0. Keep a
baseline with XFAIL labeled as incomplete.

Expected failures are optional catalog entries on a case, matching an exact
case/model/step and error substring, with a reason. A different failure remains
FAIL; an unexpected pass becomes XPASS and requires review. No current device
failure is hidden by a checked-in expected-failure rule.

The process supervisor bounds wall time, stops descendant processes on failure,
interruption or completion, and leaves the system mouse untouched. Scenario
waits and button timing use guest time, with independent wall-clock ceilings.

### Results

A test is one case on one model and backend, named by its address,
`test.<model>.<case>.<backend>` (see [Case ids](#case-ids)). `results.json`
(schema 3) has the run `outcome`, the `run` label (its tooling commit, `+`
when the working tree differs, and its UTC date), `counts` per outcome,
artifact `cache` statistics, `run_timings` for catalog loading, generation,
preflight, selection, optional build, staging and case execution,
`mismatches` (see [Artifacts](#artifacts)), and one result per test:

| Field | Meaning |
| --- | --- |
| `test`, `case`, `model`, `backend` | The test's address, and its case, model and backend |
| `outcome`, `detail`, `artifacts` | The outcome below, a message, and the test's directory |
| `phase` | Where the test stopped: `preflight`, `fixture` or `execute` |
| `duration_s`, `timings` | Wall seconds in total, building fixtures and executing; `timings.stages` breaks out driver operations per attempt |
| `identity` | Hashes of what the test ran on: QEMU, the runner executable, the firmware package and unpacked firmware, the card, the state and audio input; for an up-to-date test, those recorded where it ran |
| `key`, `inputs` | The test's [key](#records) and the inputs it digests, by role |
| `recorded_in` | For an up-to-date test, the run that produced the result |
| `attempts` | Every attempt, when the test was retried |

Stage times include cache waits and I/O, and are recorded even when an operation
fails. The fixture plan builds or finds the case's shared nodes, including
waits for another case building the same one; the later stages copy those
outputs into the case. Binary hashing and audio input preparation are included
in invocation; card hashing, on a volume without file clones, is included in
card preparation. These nested durations must not be
added to their parents. Runner shutdown is included in execution and is
measured from the scenario's completion event to child exit when available.
Parallel case durations also overlap.
Run preflight includes resolving and, when requested, building QEMU; the
separate build time covers the selected Cargo executables.
For an example and the scope of a local hash-stage comparison, see
[test timing results](test-timing-results.md).

Outcomes:

| Outcome | Meaning |
| --- | --- |
| PASS | Ran and passed |
| FAIL | Its fixture failed to build, the image our patch tools built is not the one they reported or a step needs the stock image the patches replaced, or it ran and failed |
| XFAIL, XPASS | Failed as expected; passed despite an expected failure |
| BLOCKED | Did not run, or its result is not valid: missing configuration or `--app`, unsupported backend, the configured package is for another model or not the supported stock image, the run was interrupted, or QEMU or the executable changed during the case |
| FLAKY | Failed, then passed on a retry. Never counted as a pass |

A broken patch build, or a patched image that differs from its build report,
is a FAIL in the `fixture` phase, not BLOCKED. Before a case runs, the driver
also checks that its fixture holds every file the scenario reads from the case
directory (`smoke_core::fixture_layout`); a missing one is a fixture FAIL.

### Selecting and rerunning cases

- `--case` takes comma-separated ids or globs: `--case 'l6max.matrix.*'`.
- `--shard I/N` runs the I-th of N parts. A case's shard depends only on its
  case, model and backend, so N machines can split a suite and each run
  `--jobs 1`.
- `--rerun RUN` reruns the results of an earlier run (its directory or
  `results.json`) that were FAIL, XPASS, BLOCKED or FLAKY. `--only PASS,FAIL`
  names other outcomes.
- `--retries N` reruns a case that failed while executing up to N more times.
  Each attempt keeps its artifacts (`<case>.attempt-2/`, ...). A failure followed
  by a pass is FLAKY, listed separately in `summary.md`. `--strict` makes a
  FLAKY case fail the run. BLOCKED cases and fixture failures are not retried.
  A failure followed by anything but a pass stays FAIL, so a later attempt
  never hides an earlier failure.
- A `--case` pattern that matches no case is an error.

### Records

Every test is keyed like an artifact: its key digests its model, backend and
inputs. A test whose key a record holds is **up to date**: its recorded result
stands and it does not run. A test is **stale** when its key changed and
**new** when nothing records it. The inputs name what the guest runs, never the
sources or tools that produced it, so a change that leaves every binary
identical runs nothing:

| Input | What is hashed |
| --- | --- |
| `definition` | The case's `definition` from the [case matrix](#case-matrix). |
| `firmware` | Every file of the firmware the guest boots, with the patch report beside it when patched. |
| `modules` | The SD modules the driver puts on the card. |
| `update`, `card_update` | For update tests, the update package and the bytes staged on the card. |
| `installed` | When the case child installs patches itself (`installed_patches`, `installed_sd_patches`): the patched package and SD modules it will install, which the driver composes ahead of time with the same host code. |
| `patch_assets` | Only for patch parity, which tests the composer itself: the prebuilt assets digest that also checks `accounting.json`. |

The case id is not an input: renaming a case runs nothing. Cards, NOR state
and audio input are built from specs in the definition and are not hashed
again. The harness is not an input either: the driver, `smoke-core`, the
emulator host and the QEMU executable. Each result's `identity` still records
the driver and QEMU hashes. Validate a harness change by forcing the tests it
affects to run, `--force 'test.l6max.panel.*'`; `--force` takes
comma-separated globs over test and artifact addresses and treats matching
ones as stale.

Records come from the [committed baseline](#the-baseline), which every run
reads, and from `--records RUN`: an earlier run directory, its
`results.json`, or a published `accounting.json` (repeat to add more). Only a
clean, single-attempt PASS that executed is recorded: FLAKY, XFAIL,
fixture-only and GUI results, campaign members and runs with
`--update-references` always execute. With `--resource-accounting`, only
results that carry measurements count, and their measurements are copied. An
up-to-date test is reported as PASS with `recorded_in` naming the run that
produced it and the `identity` recorded there, and `summary.md` counts them.

### Artifacts

Every test's fixture is planned as a graph of artifacts: the configured
packages (`source.firmware/<model>`), browser-patched and `l6patch` packages,
unpacked firmware, SD modules, the website's hosted modules, NOR states, card
images and staged update packages. Each is built once per run under the
artifact cache and shared by every test that needs it. Its key digests the
tool that built it, its recipe and its inputs' digests, so builds whose inputs
are byte-identical are shared however those inputs were produced.
`artifacts.json` lists every artifact the run's tests depend on by key, with
its address, the tool, recipe, inputs by role, output digest and secondary
outputs; addresses are labels, and several artifacts may share one.

A tool is identified by the sources it is compiled from, never by a binary:
the workspace crates it depends on, the registry crates by version, and the
pinned `rust-toolchain.toml` (see `tools/l6test/src/tools.rs`). An `l6patch`
build also covers the patch sources it reads: `patches/api`, every package
manifest, and the packages it compiles (its patches and their dependencies)
with the files they include. A patch change makes stale only the builds that
compile it. The same sources give the same keys on macOS and Linux. Because a key determines its output, a recorded artifact
predicts its digest: a test whose artifacts are all recorded is keyed without
building anything, and only a stale test builds what its fixture needs. Every
build is compared with any record of its key; a difference is a mismatch,
which means a build is not deterministic or reads an input its key does not
name. Mismatches are listed in `results.json`, fail the run and leave the
baseline untouched. `--verify` builds every artifact instead of predicting it,
to check them all.

A test copies the outputs it reads into its directory; stock firmware is
booted read-only from the shared unpack. When the run directory's volume
clones files (APFS), copies cost no data; otherwise card images are built per
test. Repository files an artifact reads are hashed once and pinned: one that
changes during the run makes the results that executed BLOCKED. By default
the cache lives only as long as its run; `summary.md` lists hits and builds per
kind. `--cache DIRECTORY` keeps it between runs. Keys make entries safe to
keep, and runs from any checkout may share one directory; builds of the same
key wait for each other. Clean it with:

```sh
cargo l6test cache clean --cache target/l6test-cache
```

Cleaning refuses while a run uses the cache. Its contents include firmware and
generated SD/NOR images: keep them local and ignored.

`--fixtures-only` builds every selected test's fixture and records its
identity without booting a guest; results are PASS in the `fixture` phase.
`--no-cache` builds every fixture per test. Comparing the identities of a
cached and an uncached `--fixtures-only` run shows the cache does not change
what tests boot.

### The baseline

`tests/emulator/baseline/` holds the current result of every headless test
the matrix can key (`results.jsonl`) and the artifacts they depend on
(`artifacts.jsonl`). It is committed so that anyone, on any machine, skips
the tests a change does not affect. Both files have one JSON value per line,
sorted, LF-terminated, and name runs by their label, never by a path or
machine. An entry holds the test's key and inputs, not measurements: a run
with `--resource-accounting` reads them from the published accounting or
`--records`.

`run` updates the baseline the way `terraform apply` updates its state:

- a test the run brought up to date, by passing or from a record, replaces
  its entry;
- a FAIL, FLAKY, XFAIL or BLOCKED test keeps its old entry;
- tests that left the matrix are removed, and so are artifacts no entry
  depends on.

`--no-record` leaves the baseline alone; `plan`, `check`, `--fixtures-only`,
`--update-references` and runs with mismatches never write it. Commit the
baseline diff with the change that caused it: it shows which tests the change
affected. Never edit it by hand.

`.gitattributes` merges both files line by line, so a rebase that touches them
seldom conflicts. A union merge can leave a test with two entries; running the
test keeps the one whose key matches. The `l6test` test
`the_committed_baseline_covers_the_matrix` runs on macOS and Linux CI and fails
when the files are unsorted or not LF, a keyed test has no entry or two, an
entry names a test outside the matrix or an artifact that is missing, or an
artifact is unused. Only tests the `deep` suite runs need an entry. See [Regenerating after a rebase](#regenerating-after-a-rebase).

### Planning

To see what a run would do before running it, use `plan` with the same
selection:

```sh
cargo l6test plan --suite stack
```

It boots nothing and builds only artifacts no record predicts. For each cause
it prints the stale tests it makes, then a summary:

```text
~ package.l6max.fw-midi-sync: patch-wasm changed (212 tests)
    test.l6max.matrix.fw-midi-sync.headless
    …
Plan: 0 new, 212 stale, 14571 up to date.
```

A cause is the deepest change on the way to a test: a source that changed, a
tool whose identity changed, or a recipe. `plan --explain GLOB` shows the
inputs of matching tests role by role, down through the artifacts that
produced them, marked `=` unchanged, `~` changed or `+` new. `plan` writes
`plan.json` with each test's state, cause, key and inputs, and `changes.mmd`,
a Mermaid flowchart of each cause and the tests it makes stale; render it
with any Mermaid viewer, for example
`npx @mermaid-js/mermaid-cli -i changes.mmd -o changes.pdf`.

### Reference images

`expect-display-image` waits, within the step's timeout, for the display to
match its reference; on a timeout the last frame is saved next to the case
logs as `<reference>.actual.png`. `--update-references` instead records the
display into the reference once it has held still for half a second, and
lists every rewritten path in `summary.md`, so the new images show in the
diff for review before they are committed. When two cases in the run record
different screens for the same reference, the later one fails rather than
overwriting it. Rerun without the flag to confirm the recorded images pass.

## Scenario format and extension

See [the version-1 format](scenario-format.md). New behavior belongs in a shared
scenario or a typed operation in `smoke-core`, not another one-off binary.
Each case file's `[case]` table gives its suites, environment and time limit. WASM patch parity runs as typed host-side steps. It compares the browser builder's Rust library and embedded templates against native output; it does not execute WebAssembly or boot a guest.
The focused panel cases compose reusable fragments rather
than copying setup or asserting results separately.

Packaged application tests use the same supervisor and report format. Pass the packaged
application with `--app`; the catalog gives each test an isolated `L6_APP_DATA`, and the
driver checks the QEMU inside it. Run them on macOS with:

```sh
cargo run --offline --locked -p l6test -- run --case l6max.app.gui-bundle --model l6max --backend gui --app "/path/to/L6max Emulator.app"
cargo run --offline --locked -p l6test -- run --case l6max.app.gui-menu --model l6max --backend gui --app "/path/to/L6max Emulator.app"
```

`gui-bundle` imports L6 then L6max firmware and checks isolated persisted state;
`gui-menu` checks both native picker actions while an L6max guest is running.

## Structured runtime logs

The driver, shared runner and GPUI scenario adapter
use `tracing`. Smoke execution writes one JSON event per line to stderr by
default. `list` and help retain ordinary stdout. Case child stderr is captured
in `stderr.log`; QEMU's device trace is a separate artifact.

```sh
RUST_LOG=warn,l6test=info,smoke_core=debug cargo run --offline --locked -p l6test -- run --suite quick
L6_LOG_FORMAT=text cargo run --offline --locked -p l6test -- run --case boot.boot
```

`L6_LOG_FORMAT=json|text` chooses JSON or compact text. `RUST_LOG` accepts normal
`tracing_subscriber::EnvFilter` directives. Invalid settings fail before boot.
The driver records and forwards the resolved logging settings. JSON events carry
levels, targets, timestamps, case/model/backend span context and numeric step/
guest-time fields. Debug events contain detailed runner observations; the default
filter limits output to progress, step boundaries and results. Report and manifest
JSON files remain the stable test-result interface.

The shared QMP client emits command names, elapsed milliseconds and outcomes at
DEBUG level, failed commands at WARN, and asynchronous event names at DEBUG. It
does not log command arguments or memory/register contents. Add
`l6max_host::qmp=debug` to `RUST_LOG` when investigating QEMU management traffic.

The regular GUI defaults to compact text and honors the same settings. Remaining
legacy diagnostic binaries may still print their own historical text output.

## Unit and build checks

```sh
cargo fmt --all --check
cargo check --offline --locked --workspace --all-targets
cargo test --offline --locked -p smoke-core -p l6test -p l6max-host -p l6max-gui
```

These firmware-free checks verify parsing, sequencing, deadlines, snapshots,
transport, gesture handling and process cleanup. They do not establish guest
firmware behavior. See [CI](ci.md) for hosted checks.

The panel register check uses the built QEMU test accelerator and a synthetic
image; it needs neither firmware nor an SD card:

```sh
python3 emulator/qemu/tests/panel-qtest.py emulator/qemu/build-source/build/qemu-system-arm
python3 emulator/qemu/tests/main-copy-qtest.py emulator/qemu/build-source/build/qemu-system-arm
```

It exercises both panel profiles, flash boundaries and existing 64 KiB saved
flash, plus GPIO and timer registers, pending interrupts and timer overflows.
It does not establish behavior on physical hardware. The smaller C tests in
`emulator/qemu/tests/panel-gpio.c` and `panel-timer.c` cover shared register
logic independently of QEMU.

The MAIN-copy check uses synthetic disposable images to exercise the L6max
package-slot boundary, writable SDRAM, reset recopy and old-state reset; it
also checks the unchanged L6 mapping and rejection of unknown corrupt state.
It does not establish physical update acceptance or safe runtime use of the
entire package slot.

### Case matrix

`cargo l6test list --format json` prints every case, model and backend the
catalog can run, sorted, with suite membership and a `definition` digest of
what the case runs on that model: the scenario's steps for the model after
includes, its reference images and the files its card and audio input copy,
by content, its state and card specs as data, and the behavioral catalog
fields. Moving files, rewriting includes or merging
per-model scenarios into one keeps the digest; changing what runs changes it.
`tools/l6test/snapshots/cases.json` holds the reviewed copy, and
`cargo test -p l6test` fails when the catalog no longer matches it. A change
that adds, removes or moves cases, or changes a generated scenario, must update
it deliberately:

```sh
L6TEST_UPDATE_SNAPSHOT=1 cargo test --offline --locked -p l6test case_matrix
```

Review the diff of `cases.json` with the change.

## Input, display, and LEDs

Use the shared `panel`, `l6-input-sweep`, and `l6max-input-smoke` scenarios.

## Integration setup

Use the local configuration above and each case file's `[case]` table for prerequisites.

## Patch combinations

The `patches` suite is generated by `l6test` from the package declarations in
`patches/*/package.toml` and each patch's checks; it has no case files. A run
writes each case's scenario into the run's `generated/`, and `l6test list`
shows every case.

Generated scenarios include the `patch-matrix-*` fragments in
`tests/emulator/fragments/` for their shared mixer and model-specific startup
checks. L6 SD combinations use the loader's completion check instead of the
L6 startup delay. The timeouts belong to the fragment steps themselves.
The generator derives typed effect-slot and menu-action plans before emitting
the dynamic checks; placement selection and case composition stay unchanged.

- **Combinations:** each patch is absent, installed in firmware, or loaded
  from the SD card, wherever its package declares that model. Each stock
  effect slot (Room, Spring) keeps its effect or runs a declared replacement.
  A replacement map is installed in the SD bundle or in firmware, wherever
  every effect package declares that model; case IDs name a firmware map's
  effects `fw-fx-EFFECT@SLOT` (`fw-fx-velvet@spring`).
- **Valid:** the firmware set and the SD set each include their own
  dependencies, and none is in both. Effect replacements therefore need
  knob-dialog on the card for an SD map and in firmware for a firmware map.
- **Builds:** firmware-only cases without effects use the browser patcher when
  it supports every patch, and `l6patch` otherwise. Cases with SD modules build
  the Patch loader with the firmware patches, and the SD module with `l6patch`.
  A firmware map is built into the firmware or the loader build with
  `effect_placement = "firmware"`.
- **Checks:** one boot per case, then a short check per installed patch. Each
  patch declares its check in `patches/<name>/tests/emulator/checks.toml`:
  `check`, a fragment run once the mixer is ready; `system_items`, the System
  menu items it adds; and `menu_action`, a fragment run after selecting one of
  them. A `menu_action` may also name an `after` fragment, or use
  `before_if_installed = [{ patch = "dump-rom", steps = "..." }]` to run a
  fragment before selection when another patch is present. Paths are relative
  to the repository root and conditional patch names must be in the catalog.
  Cases run the checks in the order `tests/emulator/patches.toml` lists,
  and include the fragments by path, so a generated scenario is ordinary
  composed steps:

  | Patch | Check |
  | --- | --- |
  | Any SD module | `sd-module-loaded.toml`: loader readiness, registry capture, allocation, chains, continuations, active hook-chain module images and the latest allocation image |
  | knob-dialog | `knob-popup-open`, `knob-popup-expect-open`, `knob-popup-expect-value` |
  | Effect replacements | `expect-heap`, then for each slot wait for and capture state, assert type and processor, and check the assigned effect name and nonzero output when applicable |
  | midi-sync | declarative direct MIDI round trip, then the MIDI state request fragment |
  | din-mixer-control | Declared mixer/DIN CC, ring and no-echo observations |
  | menu-loader | `capture-menu` and `expect-menu-items` for System and System > Patches, then System > Patches as drawn against `patches/menu-loader/tests/emulator/references/patches-suite/` (skipped with knob-dialog; see below) |
  | midi-sync with menu-loader | **Send MIDI State**, then the queued MIDI state reply fragment |
  | dump-rom | **Dump ROM**, then every file's size and the NOR file's contents |
  | midi-recorder | A take with MIDI from the MIDI IN jack, a USB host and the mixer, checked file by file, then a take that leaves no MIDI files |

  L6max cases boot from the `patch-matrix` state, which turns on Mixer
  Control via MIDI and selects Room with channel 1 sent to it.
  Combinations with Looper use its own main-menu framebuffer references
  because its menu entry changes the visible rows and scrollbar.
- **Delivery:** each patch the browser patcher supports is also installed by
  the engine on stock firmware (`installed_patches`, with the same checks)
  and through a firmware update (`update_patches`). After an update,
  The managed update campaign checks the installed image and runs knob-dialog's full
  check or the MIDI state request for the patches the update installs; for
  midi-recorder it checks that the patched image boots. Each
  hosted SD module is loaded as the website delivers it
  (`installed_sd_patches`).

A new placeable patch fails generation until it has a
`tests/emulator/checks.toml` and a place in `tests/emulator/patches.toml`.
The effect-slot checks and menu-loader's menu walk depend on the combination,
so the generator writes those steps itself. A Patches-screen reference is
named after the rows it shows and, when the list scrolls, its length
(`…__of-5.png`), so each name maps to one screen. `l6test list` shows the case count,
which grows with each placeable patch. No tier runs the whole suite;
`deep` runs its [`patches-deep` covering](#what-patches-deep-keeps). Adding, removing or changing a
generated case changes the reviewed case matrix in
`tools/l6test/snapshots/cases.json`; see [Case matrix](#case-matrix). Run one case at a time: the heaviest
takes under two minutes, and the suite takes hours:

```sh
cargo run --offline --locked -p l6test -- run --config config.toml \
  --suite patches --model all --backend headless --jobs 1
```

## Test strategy

Every emulator case boots a guest, so the cost of a run is its case count.
The exhaustive `patches` suite grows with the product of every patch's
placements and every effect assignment: each patch that can be absent, in
firmware or on the card triples it, and it reached 22,892 cases, about 160
guest-hours. Most of those cases repeat an interaction another case already
checks. Runs are therefore tiered by what a change can affect, every tier runs
a covering subset of the combinations, and invariant tests that need no guest
keep each subset honest.

### Tiers

| When | Run | Size |
| --- | --- | --- |
| While iterating, and for each PR in a stack | No-boot checks, then the smallest set of cases that covers the change | minutes |
| Once at the top of a stack | `--suite stack` | hundreds of cases |
| When a shared patch layer changes, and periodically | `--suite deep --verify` | about 900 cases |
| Periodically, on the current harness | `--suite deep --verify --force 'test.*'` | about 900 cases |
| When prebuilt assets or their workloads change | every `*.matrix.prebuilt.*` case with `--resource-accounting` | the changed prebuilt bundles |

**No-boot checks first.** `cargo test` (including the `l6test` invariants
below), `cargo l6test list`, `cargo l6patch prebuilt --check` and the
published accounting test prove what they can without firmware. Add a Rust
test only for a distinct coverage gap.

**For each PR, the smallest covering set.** Select with `--case` ids or globs,
`--rerun`, or a focused suite. For a change confined to one patch's directory,
run the patch's own cases and the pairwise combinations that install it:

```sh
cargo l6test run --case '<patch cases>' --model all
cargo l6test run --suite patches-pairwise --patch NAME --model all
```

`--patch NAME` keeps the generated cases that install `NAME`, directly or
because something they install requires it, and every case the generator did
not write. A combination without the patch runs what it ran before, so it
cannot catch a regression in the patch. A change to shared tooling runs the
suite that exercises it: `sd-matrix` for the Patch loader or SD modules,
`wasm-patch` for the browser patcher.

**At the top of a stack, `--suite stack`,** with both backends and a local app
bundle (see [Firmware patch](#firmware-patch)). Add `--patch NAME` when the
stack changes only one patch's directory. Fix what it finds in the PR that owns
the cause.

**`--suite deep`** runs `full`, `sd-matrix` and the
[`patches-deep` covering](#what-patches-deep-keeps), about 900 cases,
about six guest-hours. Run it periodically, and at the top of a stack that changes a layer every patch
shares: `patches/api/`, the Patch loader, the patch tools, the case generator,
a fragment other patches include, or the emulator board. Only the tests
whose inputs changed run; the rest are [up to date](#records) in the
baseline. Every deep run passes `--verify`, so it also checks that every
recorded artifact still builds to its digest. Recorded results were produced
by an earlier harness, so:

- A change to the harness (`l6test`, `smoke-core`, the emulator host or the
  QEMU build) forces the tests that exercise the changed code with `--force`,
  as part of its smallest covering set.
- A periodic deep run with `--force 'test.*'` runs every test on the current
  harness and refreshes the baseline. Run nothing else while it runs.

The exhaustive `patches` suite is opt-in: no tier requires it, and its results
in the baseline stay valid records for anyone who selects it.

### What `patches-stack` keeps

The generator selects `patches-stack` from the exhaustive suite:

- **A 3-way covering of the combinations.** Every three factor values that
  appear together in some valid combination appear together in a chosen case.
  The factors are each patch's placement, whether effects are replaced, and
  whether the case takes the legacy check path. The legacy path is a factor
  because its menu walk ends in the System menu, which changes what the next
  check starts from.
- **Every effect assignment**, on the combination with the most packages,
  where heap headroom is lowest.
- **Every reviewed Patches screen**, on the first combination that shows it.
- **The prebuilt bundles users download:** the pairwise covering of them and,
  for each effect assignment, the bundle with the most packages.
- **Every delivery case:** installed by the engine, by a firmware update and as
  a hosted SD module.

It gives up interactions among four or more patches and most effect
assignments combined with other placements; `deep` keeps four-factor
interactions. Nothing found so far needed more than three factors.

### What `patches-deep` keeps

The generator also selects `patches-deep` from the exhaustive suite:

- **Everything `patches-stack` keeps.**
- **A 4-way covering of the combinations.** Every four factor values that
  appear together in some valid combination appear together in a chosen case.
  The factors are each patch's placement, each stock slot's effect, where the
  effects are installed (card or firmware) and the check path. This is one
  factor more than anything found so far has needed, in about 3% of the
  combinations.
- **A 3-way covering of the prebuilt bundles,** over the same placement and
  effect factors. A bundle installs what some combination installs; booting
  it adds the bundle's build path, which `l6patch prebuilt --check` also
  checks byte for byte without a guest.

It gives up interactions among five or more factors. The last two complete
runs of the exhaustive suite, about 160 guest-hours, found no product
failure, only timing flakes and harness races.

### Invariants that protect the smaller tiers

These `l6test` unit tests run without firmware:

- **The stack covers every triple and effect assignment.** The selection is
  recomputed and checked against every valid combination.
- **Deep covers every four factor values and the stack.** Every 4-tuple of a
  valid combination and every 3-tuple of a prebuilt bundle appears in a
  `patches-deep` case, and every `patches-stack` case is in it.
- **The stack shows every reviewed Patches screen**, and every screen a
  generated case compares exists. A screen no case shows is stale.
- **Patch checks never start in the System menu.** A check that follows
  menu-loader's walk returns to the recorder home screen first.
- **Generated cases record what they install,** dependencies included, which
  is what `--patch` selects by.
- **The reviewed case matrix** (`tools/l6test/snapshots/cases.json`) records
  each case's suites, so a change to what a tier runs shows in review.

When a reduction drops a case kind, add an invariant for what that kind
uniquely checked, or keep it in `stack`.

## Regenerating after a rebase

Replay the stack from the bottom up. Resolve source conflicts first. If a
conflict is only in generated files, don't merge hashes, schema entries, case
rows or binary templates by hand. During replay, restore a coherent generated
version from one side to continue, then regenerate from the resolved source at
that PR's tip. Treat the temporary version as unverified until these checks pass.

- **Prebuilt patches.** Run `cargo l6patch prebuilt --check`. If it reports
  stale files, run `cargo l6patch prebuilt` using the stock packages from
  ignored `config.toml`, then rerun the check. This applies even if a rebase
  only changed the generator fingerprint or if the conflict was limited to the
  two manifests. Review the generated assets together. See [Firmware patch](#firmware-patch)
  for browser and SD validation. If the layer ships capacity measurements, use
  `cargo l6patch prebuilt --skip-accounting` for the local asset rebuild,
  refresh the report with `--resource-accounting DIRECTORY` and
  `--records DIRECTORY/accounting.json` on the matching prebuilt scenarios, then run `cargo l6patch prebuilt --check` without the skip.
- **Baseline.** Git merges `tests/emulator/baseline/*.jsonl` line by line. If
  `the_committed_baseline_covers_the_matrix` reports a test with two entries,
  run that test (`cargo l6test run --case ID`): when it is up to date this
  costs no boot, and it keeps the entry whose key matches. A test it reports
  without an entry is new at this tip; run it. Never resolve the files by
  hand.
- **Scenario schemas.** Run `cargo l6test schema` after merging changes to
  scenario actions, symbols, suite names, or other schema inputs.
- **Case matrix.** Run
  `cargo test --offline --locked -p l6test case_matrix_matches_the_reviewed_snapshot`
  when the case catalog, generator, or shared scenario fragments may have
  changed. If the result is stale because of an expected change, rerun with
  `L6TEST_UPDATE_SNAPSHOT=1`, review the diff, then rerun without that variable.
  Use `cargo l6test list` to check that the resolved scenarios still load.

Commit reviewed artifacts with the PR layer whose resolved sources produced
them. Repeat for later layers, since their inputs may differ. Run focused tests
on each changed tip before pushing. Keep the existing PR base relationships when
syncing the stack. Run `gh stack sync` from a worktree that can check out each
stack branch. A branch already checked out in another worktree can block the
sync. After pushing a rebase, verify that each PR points at the expected head
and base.

## Generated patch matrix

The `patches` suite exercises experimental combinations, patch features,
effect assignments and the prebuilt bundles shipped to users. Generated cases
compose the checks from each patch's test fragments. Hosted SD fixtures use the
shipped binary. Effect assertions use a symbol report only after verifying byte
identity with that binary.

Generated case ids name what the case installs. A patch set lists `fw-NAME`
for a patch built into firmware, `sd-NAME` for one on the card, then
`fx-EFFECT@SLOT` for an effect the SD bundle puts in a slot or
`fw-fx-EFFECT@SLOT` for one the firmware does, in package order, joined
with `_`:

| Case id | What it runs |
| --- | --- |
| `<model>.matrix.<patch set>` | a combination, e.g. `l6max.matrix.sd-knob-dialog_fw-midi-sync_fx-plateau@room` or `l6max.matrix.fw-knob-dialog_fw-fx-velvet@spring` |
| `<model>.matrix.prebuilt.<patch set>` | the same with the website's prebuilt modules |
| `<model>.matrix.installed.<patch>` | the patch installed by the engine on stock firmware |
| `<model>.matrix.update.<patch>` | the patch installed through a firmware update |
| `<model>.matrix.hosted.<patch>` | the website's hosted module on the card |

A combination with SD patches or SD effects needs the Patch loader. The
generator leaves out firmware selections that would end past the loader's
resident limit. It adds up the payload lengths `cargo l6patch prebuilt` records
in `tools/patch-wasm/templates/manifest.json`, so listing cases needs no
firmware. Effects in firmware are one composed unit with the effect router and
the packages they require, so each firmware effect map records one length,
under `effects` and its `slot=effect` assignments.

Prebuilt accounting includes `resident_free_bytes` from the firmware build.
This is the space from the next aligned payload address to the allowed end
of erased MAIN padding. The website uses the same field for builds composed
in the browser. Each boot also records the fixture image and package slot
sizes for diagnostics.

Run focused cases while editing the matrix. Before pushing a change to prebuilt
assets or workloads, reproduce both CI checks locally without booting a guest:

```sh
cargo l6patch prebuilt --check
cargo test --offline --locked -p l6test published_prebuilt_accounting_matches_matrix
```

The first check verifies the asset fingerprint. The second requires exactly
one passing, measured result per prebuilt case and compares each workload hash
with the current scenario, including expanded steps and reference images.
Changing the workload without rebuilding the assets can still require new
measurements.

If the assets are stale, first regenerate them with
`cargo l6patch prebuilt --skip-accounting`. If either check then reports stale
measurements, or if you changed a card or persistent-state fixture used by the
prebuilt workloads, regenerate the report from the complete prebuilt selection:

```sh
cargo l6test run --case '*.matrix.prebuilt.*' --model all --backend headless \
  --resource-accounting web/public/loadable-patches \
  --records web/public/loadable-patches/accounting.json
cargo l6patch prebuilt --check
cargo test --offline --locked -p l6test published_prebuilt_accounting_matches_matrix
```

`--records` keeps the published measurement of every test whose inputs did not
change and runs the rest; the report it writes is still complete. Rows kept
this way name the run that measured them in `recorded_in`. Review and commit the
generated accounting report with the matching changes.
Never hand-edit its hashes or measurements. Keep raw reports, firmware and
card images out of Git.

That measures the boot and the exercised workloads. It is not an upper bound
for workflows the scenarios do not run.

## Firmware patch

Patch, factory, and update cases need explicit local configuration and matching
firmware. Use `knob-dialog`, `patched-update`,
the managed update campaigns, and `wasm-patch` as appropriate.

### Patch resource checks

See [MAIN growth](../emulator/storage.md#l6max-110-main-growth) for static
firmware placement and the SD loader's heap allocation. The
[published accounting report](../../web/public/loadable-patches/accounting.json)
records observed usage and the firmware, fixture, and executable identities for
each measured workload.

- [`l6-patch-heap`](../../tests/emulator/cases/l6/patching/patch-heap.toml)
  and [`l6max-patch-heap`](../../tests/emulator/cases/l6max/patching/patch-heap.toml)
  qualify the patch selections and thresholds in those cases. Use
  [`expect-heap`](scenario-format.md#step-operations) to assert a minimum for
  another workload.
- The [`l6dbg` recipe reference](tools/l6dbg.md#recipe-command) links to idle,
  recording, and playback observations for each model. Run a recipe with
  `--patch NAME` to measure a static patch.
- Use [`l6ctl heap-counters`](tools/l6ctl.md#rust-api) to sample a running
  guest. Use the [FreeRTOS snapshots](tools/l6ctl.md#freertos-snapshots)
  for a heap block inventory and estimated task-stack headroom.

### Generated firmware and SD artifacts

The committed browser templates and the SD modules the web page and emulator
serve are generated, and their manifests record a fingerprint of the sources
that produced them: the payload sources under `patches/` outside `tests/`
(Rust, TOML, linker scripts, assembly, and the files they include),
`rust-toolchain.toml`, and the crates `l6patch` is built from. A change to any
of these, including a new `patches/api` declaration, makes them stale, and
`cargo l6patch prebuilt --check` and `cargo test -p l6patch` fail until they
are regenerated from the stock packages in `config.toml`:

```sh
cargo l6patch prebuilt
```

Prebuilt freshness hashes the build and publication fields of patch manifests,
not their raw text. A catalog-only title, description, or peer edit does not
invalidate the prebuilt files or their measurements. Changes to a dependency
or to an effect title compiled into the router still affect the artifact
identity.

The prebuilt check also validates any published `accounting.json` against the
asset fingerprint. It does not run emulator tests or require stock firmware.
Repository CI requires the report for the shipped prebuilt matrix.

Review the generated changes under `tools/patch-wasm/templates/` and
`web/public/loadable-patches/` and commit them with the source change. Do not edit the generated `.bin` or `.json`
files by hand. Run the browser/native parity case for both models and the SD
loading matrix:

```sh
cargo run --offline --locked -p l6test -- run --config config.toml \
  --case patching.wasm-patch --model all --backend headless
cargo run --offline --locked -p l6test -- run --config config.toml \
  --suite sd-matrix --model all --backend headless
```

Then run the full suite at the final stack tip. On macOS, build a local app
bundle and pass it with `--app` so packaged GUI cases execute instead of being
reported BLOCKED:

```sh
cargo run --offline --locked -p macos-package -- \
  emulator/qemu/build-source/build/qemu-system-arm \
  --debug --output /tmp/l6-app-package --version 0.1.0
cargo run --offline --locked -p l6test -- run --config config.toml \
  --suite full --model all --backend both \
  --app "/tmp/l6-app-package/L6max Emulator.app"
```

Configure the stock packages listed in
[model compatibility](../guides/model-compatibility.md). Cases that require
the maintained revision report BLOCKED if given another revision.
Read `results.json` and distinguish PASS,
FAIL and BLOCKED totals. Retry timing-sensitive failures with `--retries` or
`--rerun`: a failure that passes on retry is FLAKY, and both attempts are kept.

## Power, storage, and USB

Use the `lifecycle` or `devices` suite and the relevant individual cases.

## Runtime readiness

Use [Editor readiness](editor-readiness.md) for the boot and USB MIDI checks
on both models. Respect the observation windows when changing a readiness
predicate.

- On L6, the removable-card case uses the typed `sd_mount_status` byte and
  the SD trace to observe the firmware's volume state.
- On L6max, updater confirmation and recorder navigation use rendered-pixel
  checks. The knob-dialog first-use contention case waits for DisplayCycle2
  callback slot 5 to return, after it restores its borrowed descriptors.
- Audio recording waits for input transport to advance before recording.
  The timed windows collect samples for pitch and waveform assertions.
- The packaged `gui-bundle` and `gui-menu` cases require a local application
  bundle. Record the bundled executable identities with the run.

The full knob-dialog diagnostic owns an intrusive GDB session. On an ordinary
step error it stops the guest, restores outstanding debugger-written regions and
registers, removes outstanding breakpoints, and resumes only if cleanup succeeds.
A timed-out or failed GDB request can leave the protocol or an injected call's
internal state uncertain; an unacknowledged mailbox handoff is also uncertain. In
these cases the diagnostic leaves the guest stopped and reports the cleanup failure. A failed QMP stop leaves guest state unknown. This
cleanup is best effort and does not run after process termination or panic; it
does not roll back firmware activity that ran while the guest was resumed.

Each generated `l6max.matrix.update.midi-sync`, `l6max.matrix.update.knob-dialog`, and `l6max.matrix.update.din-mixer-control` case is an ordered campaign: it first
checks rejection of the stock package with one checksum byte flipped, then
installs and verifies the corresponding browser-patched package. The DIN update case verifies installation and first-boot setup; the installed-patch case covers DIN behavior. Each member gets its
own fixture, card, saved state and artifact directory. The case fails at the
first failing member; `campaign.json` and the case identity retain the results
and fixture identities of the members that ran. The watcher names the active
member and its step. The case wall limit covers both members.

### L6 DIN sweep supervision

The L6 DIN sweep requires a case launched under `l6test` process-group supervision.
The monitor first attempts bounded debugger cancellation and a bounded QMP stop.
If its worker still cannot exit, it retains the debugger lease and waits for the
case supervisor: the case has a 900-second wall limit, followed by up to three
seconds of termination grace before the process group is killed. This final
containment also terminates the guest; a forced termination may lose the child
report and its detailed error. The 600-second sweep budget does not bound that
final join. Running this monitor without the case supervisor is unsupported.
The private supervised entry point is a trusted internal contract, not a security
boundary: process-group leadership alone does not establish an active supervisor.

The `l6-din-sweep` case exercises the stock L6 mapped DIN path.
See the [model compatibility guide](../guides/model-compatibility.md) for
the stock revision and the case report for the tested binary and fixture.
