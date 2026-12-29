# feruscad.com

Static pages with no framework. Build the converter before serving or deploying this folder.

| File | Made by |
| --- | --- |
| `index.html`, `style.css`, `app.js`, `demos/playground.js`, `demos/model-client.js`, `demos/model-worker.js`, `llms.txt`, `demos/*/model.fcad` | hand |
| `demos/feruscad_model.wasm`, `demos/feruscad_model.wasm.gz` | `build-showcase-wasm.sh` (generated locally, excluded from Git) |
| `demos/*/viewer.html`, `demos/*/check.txt`, `demos/*/preview.png`, `demos/*/<slug>.3mf`, `llms-full.txt` | `build.sh` |
| `demos/*/render.webp` | Studio render of the assembled mesh from the corresponding viewer, with the enclosure lid raised |
| `demos/*/downloads/` | Verified multi-format CAD downloads (`downloads.json` + STEP/FCStd/F3D/SLDPRT/IPT/Parasolid/STL), made by `build-downloads.sh` (generated locally, excluded from Git) |
| `convert/feruscad_wasm.wasm`, `convert/feruscad_wasm_cadmpeg.wasm` and their gzip archives | `build-convert.sh` (generated locally, excluded from Git) |
| `fonts/` | Archivo and IBM Plex Mono, under the SIL Open Font License in `fonts/LICENSE.txt` |

## Build the local converter

Run from the repository root with stable Rust and gzip.

```sh
rustup target add wasm32-unknown-unknown
site/build-convert.sh
```

Native and cadmpeg release builds use thin LTO with `opt-level = 1` on `cadmpeg-codec-f3d`, `cadmpeg-ir`, and `cadmpeg-codec-step`, while core `feruscad_wasm` pins fat LTO (`codegen-units = 1`) and `feruscad_wasm_cadmpeg` uses thin LTO. The script prints raw and gzip sizes. Serve the resulting folder over HTTP and open `/convert/`.
Keep the worker, modules, fonts and scripts on the same origin. No JavaScript build or WASM tools are needed.
Serve both `.wasm.gz` files as gzip archives without an HTTP `Content-Encoding` header.
The worker uses `DecompressionStream` to unpack them. It loads the core module on startup for open formats
and SOLIDWORKS. It loads the second module for Inventor and Fusion 360 input or Inventor IPT output.
The raw `.wasm` files are for local checks. When dependencies change, check both modules' imports
against the exact names in `convert/wasm-loader.js`. The loader rejects unknown imports.
To check [conversion](../docs/convert.md) against the CLI, build it with `cargo build -p feruscad-cli`,
then run `node crates/wasm/tests/parity.mjs` with Node 22.7 or newer and `zip` installed.
Run `node crates/wasm/tests/abi.mjs` to check the core converter directly. If the JSON length
given to `dispatch_v1` exceeds the size set by `reserve_v1`, `read_v1(0)` returns a JSON error.
The same instance can accept the next request.
For the browser checks, run `node crates/wasm/tests/browser.mjs` with `playwright-core` and Chromium installed.
Set `CHROMIUM` to the browser executable if it is outside the Playwright cache.
The parity and browser tests generate F3D and F3Z samples locally. Set `FUSION_CORPUS_DIR` to the cadmpeg
`corpus/f3d` directory to also check the CC0 files `box_edited.f3d` and `F30a.f3z` against their recorded hashes.

## Preview the site

Run `npx http-server site -c-1` from the repository root. Open the network URL printed by the server.
The model tabs fetch their source and check results over HTTP.

Use **View in 3D** to open the gear assembly. Try **Explode**, **Cross-section** and the build plate.
On a touch screen, tap the viewer to enable rotation. Scroll it out of view to restore page scrolling over the model.
Switch between models with the arrow keys or the top-left model dropdown inside the 3D view. On mobile, the 3D view stays pinned above the sliders while you customize a model and unsticks once you scroll past it. Use the **Customize**, **Code**, and **Checks** tabs beside the 3D view to drag parameter sliders, edit the `.fcad` program directly, and run it locally with **Run** or `Cmd/Ctrl+Enter` (rebuilds geometry, printability checks, synced sliders, and matching `.3mf`/`.fcad` downloads in WebAssembly, loaded lazily on first edit or run; requires `site/build-showcase-wasm.sh` for local preview). Selecting the adjustable phone stand also shows its live width-matched M6 hardware list and illustrated assembly steps. Use **Reset to example** to restore the default model.
Download the model and run the export command below it from the download folder.

## Rebuild the demos and the docs

```sh
site/build.sh
# to use an existing build
FERUSCAD_BIN=target/release/feruscad site/build.sh
```

The script checks formatting, runs `feruscad check --ends` and rejects warnings. It rebuilds the viewers,
drawings, `<slug>.3mf` downloads, check results and agent guide. Timings in the check results vary between runs.
The guide includes the public command options and links back to the repository for related pages.

After a geometry change, refresh the corresponding WebP image from the exported mesh.
The gear annotations in `index.html` use the same camera angle and 25:18 frame as the image.
For a new example, add a model tab in `index.html` and its description, example parameter, sample prompt,
print/material `guide` (`filament`, `orientation`, `constraints`), and `inputs` metadata to `PARTS` in `app.js`.

To run the desktop and mobile homepage showcase verification suite (with `playwright-core` and Chromium installed):

```sh
node site/tests/showcase.mjs
```

Set `CHROMIUM` if the browser executable is outside the Playwright cache, and `SCREENSHOT_DIR` to save viewport screenshots.

## Deploy

Production uses Cloudflare Workers static assets on `feruscad.com` and `www.feruscad.com`.
Build the converter from the same revision as the site. Stage the committed HTML, CSS, JavaScript,
icon, fonts with their license, agent guides and demos together with `convert/feruscad_wasm.wasm.gz`,
`convert/feruscad_wasm_cadmpeg.wasm.gz`, and `demos/feruscad_model.wasm.gz`.
Exclude raw `.wasm` files. The build checks the [25 MiB limit per static asset](https://developers.cloudflare.com/workers/platform/limits/#static-assets).
Keep the directory layout and leave out build scripts, dotfiles and this README.

Run `wrangler deploy` with the existing worker configuration pointing at the staged directory.
Compare the responses on both domains with the staged files. Try the sample drawing at `/convert/`
and check that it downloads as SVG.
