# feruscad.com

Static pages with no framework. Build the converter before serving or deploying this folder.

| File | Made by |
| --- | --- |
| `index.html`, `style.css`, `app.js`, `llms.txt`, `demos/*/model.fcad` | hand |
| `demos/*/viewer.html`, `demos/*/check.txt`, `demos/*/preview.png`, `llms-full.txt` | `build.sh` |
| `demos/*/render.webp` | Studio render of the assembled mesh from the corresponding viewer, with the enclosure lid raised |
| `convert/feruscad_wasm.wasm` and `convert/feruscad_wasm.wasm.gz` | `build-convert.sh` (generated locally, excluded from Git) |
| `fonts/` | Archivo and IBM Plex Mono, under the SIL Open Font License in `fonts/LICENSE.txt` |

## Build the local converter

Run from the repository root with stable Rust and gzip.

```sh
rustup target add wasm32-unknown-unknown
site/build-convert.sh
```

The converter uses release optimization level 3 to shorten STEP open time. The script prints raw and gzip sizes. Serve the resulting folder over HTTP and open `/convert/`.
Keep the worker, module, fonts and scripts on the same origin. No JavaScript build or WASM tools are needed.
Serve the `.wasm.gz` file as a gzip archive. The worker uses `DecompressionStream` to unpack it.
The raw `.wasm` file is for local checks. When dependencies change, check the module imports
against the exact names in `convert/wasm-loader.js`. The loader rejects unknown imports.
To check [conversion](../docs/convert.md) against the CLI, build it with `cargo build -p feruscad-cli`,
then run `node crates/wasm/tests/parity.mjs` with Node 22.7 or newer.
For the browser checks, run `node crates/wasm/tests/browser.mjs` with `playwright-core` and Chromium installed.
Set `CHROMIUM` to the browser executable if it is outside the Playwright cache.

## Preview the site

Run `npx http-server site -c-1` from the repository root. Open the network URL printed by the server.
The model tabs fetch their source and check results over HTTP.

Use **View in 3D** to open the gear assembly. Try **Explode**, **Cross-section** and the build plate.
On a touch screen, tap the viewer to enable rotation. Scroll it out of view to restore page scrolling over the model.
Switch between models with the arrow keys. For each model, compare **Source** and **Check results** with the files in its demo folder.
Download the model and run the export command below it from the download folder.

## Rebuild the demos and the docs

```sh
site/build.sh
# to use an existing build
FERUSCAD_BIN=target/release/feruscad site/build.sh
```

The script checks formatting, runs `feruscad check --ends` and rejects warnings. It rebuilds the viewers,
drawings, check results and agent guide. Timings in the check results vary between runs.
The guide includes the public command options and links back to the repository for related pages.

After a geometry change, refresh the corresponding WebP image from the exported mesh.
The gear annotations in `index.html` use the same camera angle and 25:18 frame as the image.
For a new example, add a model tab in `index.html` and its description and example parameter to `PARTS` in `app.js`.

## Deploy

Production uses Cloudflare Workers static assets on `feruscad.com` and `www.feruscad.com`.
Build the converter from the same revision as the site. Stage the committed HTML, CSS, JavaScript,
icon, fonts with their license, agent guides and demos together with `convert/feruscad_wasm.wasm.gz`.
Exclude the raw `.wasm` file. It exceeds the [25 MiB limit per static asset](https://developers.cloudflare.com/workers/platform/limits/#static-assets).
Keep the directory layout and leave out build scripts, dotfiles and this README.

Run `wrangler deploy` with the existing worker configuration pointing at the staged directory.
Compare the responses on both domains with the staged files. Try the sample drawing at `/convert/`
and check that it downloads as SVG.
