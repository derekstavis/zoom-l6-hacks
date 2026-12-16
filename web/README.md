# L6 / L6max firmware patcher (web)

A static site that detects an uploaded L6 or L6max firmware package and applies
compatible firmware patches from [`../patches`](../patches) entirely client-side, via
WebAssembly. No server, no upload — see [`../tools/patch-wasm`](../tools/patch-wasm)
for how that's possible without ever shipping any of Zoom's firmware.

## Development

```sh
npm install
npm run dev
```

`predev`/`prebuild` run `npm run wasm:build` automatically, which compiles
[`patch-wasm`](../tools/patch-wasm) to `wasm32-unknown-unknown`
and runs `wasm-bindgen` to generate `src/wasm/generated/` — not committed,
since it's a build artifact of already-committed Rust source, not source
itself. Requires the `wasm32-unknown-unknown` Rust target and a `wasm-bindgen`
CLI matching the `wasm-bindgen` crate version in `../Cargo.lock`:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version <version from Cargo.lock> --locked
```

## Build

```sh
npm run build
```

Output goes to `dist/`, rooted at `/` (see `vite.config.ts`) for GitHub
Pages, served from the custom domain `l6-patches.stavis.me`.

The build gives each catalog patch and effect a `/patch/<id>/` page with
Open Graph and Twitter Card metadata and a PNG made from its demo or category
icon. These pages load the same patcher and open the linked dialog. Older
`/?patch=<id>` links still open the dialog in the browser. Use the dialog's copy
link action for the URL that supports social previews.

Set `package.visible` to show a patch in the gallery. The card opens its
manual when the catalog has no published installation method for it.
Set `package.demo_image` to an asset in [public/demos](public/demos) to show
it on the card. For a GIF, include a PNG with the same basename for the
still shown when motion is reduced or the preview is stopped.

## Loading patches from an SD card

The site also distributes individual version-8 dynamic modules under
`public/loadable-patches/`. These are patch code only; no Zoom firmware image
is included. `manifest.json` records each module's model, format version,
loader ABI, and SHA-256. The website offers SD installation only for patch
and model combinations it can supply. The download's numeric filename prefix
sets the module's position in the loader's order.

Choose **Temporary** as the installation method for each patch you want on the
SD card. The site creates one ZIP containing the model-named firmware update
and selected modules inside a `PATCHES/` folder. If any temporary patches are
selected, the update also installs Patch loader, a persistent component that
checks patch files for compatibility and integrity before loading them into
RAM. Extract the ZIP to the SD card's main folder and follow the model-specific
update instructions. The modules clear from RAM when the mixer restarts.
Patches without an SD module can only be included as built-in firmware patches.

The hosted modules in `public/loadable-patches/` and the browser patcher's
templates are generated together from the stock packages in the repository's
`config.toml`:

```sh
cargo l6patch prebuilt
```

See [`l6patch`](../docs/development/tools/l6patch.md#prebuilt-files).

## Stack

Vite + React + TypeScript, Tailwind CSS v4, [shadcn/ui](https://ui.shadcn.com)
(`radix-nova` preset).
