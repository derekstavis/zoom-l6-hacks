# Contributing

Contributions to the emulator, firmware tools, and documentation are
welcome. Start with [getting started](docs/getting-started.md) and the
[architecture guide](docs/emulator/architecture.md). The
[documentation index](docs/README.md) links the detailed reference maps.

## Choose the right part of the project

| Change | Location |
| --- | --- |
| Device registers, interrupt behavior, UART, GPIO, DMA | `emulator/qemu/` |
| Engine lifecycle, IPC, display publication, persistence, USB services | `emulator/host/` |
| Native components, layout, gestures, visual indicators | `emulator/gui/` |
| Firmware payloads, bindings, linker placement, hook guards | `patches/` |
| Standalone CLI or diagnostic | `tools/<tool-name>/` |
| Guides, architecture, behavioral specifications | `docs/` |

The host library is independent of GPUI. Keep UI concerns in the GUI crate and
shared device behavior in the host or model. Input timing belongs to the guest
clock; indicator state should come from the modeled hardware outputs.

## Development workflow

1. Describe the behavior being changed and its current evidence. For a model
   change, identify the relevant registers, interrupt, or firmware path.
2. Make a focused change and update its guide/reference when behavior changes.
3. Run formatting and relevant checks from the repository root:

   ```sh
   cargo fmt --all --check
   cargo test -p l6max-host --lib
   ```

   The [testing guide](docs/development/testing.md) maps diagnostics to changes.
   Rebuild custom QEMU before testing model changes. GUI dispatch and framebuffer
   behavior require the corresponding integration check.
4. Open a [pull request](#pull-requests) and record validation in a comment.

## Pull requests

The repository uses squash merges. GitHub uses the PR title and description
as the squash commit subject and body, respectively.

- Use `<context>: <short description>` and keep the title to 50 characters
  or fewer. Examples include `l6test: add TUI watcher`, `tests: add mixer test`,
  and `ci: improve CI speed`.
- Describe what changed and why in one or two sections, with one to four
  short paragraphs per section. Write each paragraph on a single line and
  let GitHub wrap the squash commit message.
- Put validation details in PR comments. Use short hashes for relevant
  commits, firmware, and executables. Limit machine details in the PR
  and its comments to the operating system and parallel worker count.
- Commit the changes `cargo l6test run` makes to `tests/emulator/baseline/`
  with the PR: they show which tests the change affected. In the validation
  comment, say how many results were up to date and from which runs
  (`recorded_in`). See [the baseline](docs/development/testing.md#the-baseline).

For validation and failure reports, include the command, relevant versions
or short hashes, expected and actual behavior, and a minimal reproduction
where applicable. Share interpreted logs or screenshots when useful.
Keep raw firmware, RAM dumps, and derived binary exports local.

## Firmware and contribution conventions

- Supply firmware locally. Do not commit manufacturer firmware, extracted
  components, generated payloads/packages, RAM dumps, or vendor artwork.
- Put runtime output in `emulator/logs/` and persistent state in
  `emulator/state/`. Keep generated investigation artifacts local and ignored.
- Use new ignored `firmware-<patch-name>-<revision>/` output directories for
  patch builds; preserve input files and record source/output hashes.
- Follow the [patch authoring guide](docs/development/creating-a-patch.md) for
  supported revisions, guarded hooks, resource use, and validation.
- Keep public documentation and patch bindings consistent. Use reviewed
  upstream FreeRTOS names for established matches.
- Distinguish compatibility findings, emulator behavior, hardware observations, and
  hypotheses. A tested payload does not establish compatibility for every release.

Contributions must be independently written. Document observable hardware and
protocol behavior, compatibility addresses, and ABI definitions needed by the
emulator, patches, and probes. Include evidence and tests for modeled behavior;
do not submit manufacturer source code or extracted firmware resources.
Builds and tests must work using this repository and its public dependencies.

## Documentation conventions

Keep the README focused on purpose and getting started. Put practical guides in
`docs/guides/`, emulator behavior in `docs/emulator/`, firmware behavior in
`docs/firmware/`, and reproduction workflows in `docs/development/`.

Lead detailed pages with current behavior and its scope. Include relevant
compatibility addresses, hashes, validation, and unresolved limits. List
unsupported or unverified behavior as bullets. Use relative links and commands
without personal checkout paths.
Add new pages to the [documentation index](docs/README.md).

## Licensing

Original project contributions use [GPL-3.0-or-later](LICENSE). QEMU model changes retain
GPL-2.0-or-later, and bundled public assets retain their upstream licenses.
Preserve notices and consult [NOTICE.md](NOTICE.md) when adding dependencies
or assets.

For binary previews and release requirements, see the
[macOS packaging guide](docs/guides/macos-app.md).
