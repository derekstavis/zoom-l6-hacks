# Firmware patches

Browse the [patch gallery](https://l6-patches.stavis.me/) or run
[`cargo l6patch catalog`](../docs/development/tools/l6patch.md#catalog) for
model support and available installation methods. Each package directory has a
user guide and, where applicable, implementation and validation notes.

## Catalog metadata

The package's `package.toml` defines its identity, version, author, supported
models, installation methods, and publication settings. The CLI, web catalog,
emulator, and test driver consume the shared package catalog.

- Set `title`, `category`, and `visible` for the website. A gallery card
  requires `visible = true` and a category other than `system`. To offer installation,
  publish a browser firmware build or a website SD module. The build-facing
  `kind` is a separate field.
- Use `requires` for dependencies bundled by the builder. Requirements can
  apply to a package or to one of its features.
- Use `[[package.peers]]` to record relationships with separately installed
  patches. Each peer has a `package` and `purpose`, and may scope the
  relationship to `models`. Set `optional = true` for a peer that enables
  extra behavior. The catalog derives installer relationships for SD modules
  and effect replacements.

## Directory layout

```text
patches/
  api/                   # Shared runtime, firmware bindings, and SD linker script
  <patch-name>/
    package.toml
    README.md            # User-facing behavior and usage
    docs/development.md  # Implementation, builds, and validation
    common/              # Optional code shared across model profiles
    l6/                  # L6 profile when present
    l6max/               # L6max profile when present
      src/               # Payload and helpers
      linker/            # Placement rules for a compiled static payload
    tests/emulator/      # Patch-specific cases, fragments, and references
```

Some single-profile packages keep `src/` and `linker/` at the package root.
An instruction-only patch can omit a compiled payload.

## Adding a patch

Follow the [patch authoring guide](../docs/development/creating-a-patch.md)
from scaffold through validation. Use the [Rust patch API](../docs/development/patch-api.md)
for guarded hooks and the [shared runtime notes](api/README.md) for the API
directory's conventions.

## Heap headroom

See [patch resource checks](../docs/development/testing.md#patch-resource-checks)
for published measurements, the heap cases, and tools for inspecting a live guest.
