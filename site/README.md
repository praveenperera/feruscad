# feruscad.com

Static pages with no framework. Build the converter before serving or deploying this folder.

| File | Made by |
| --- | --- |
| `index.html`, `style.css`, `app.js`, `llms.txt`, `demos/*/model.fcad` | hand |
| `demos/*/viewer.html`, `demos/*/check.txt`, `demos/*/preview.png`, `llms-full.txt` | `build.sh` |
| `convert/feruscad_wasm.wasm` | `build-convert.sh` (generated locally, excluded from Git) |
| `fonts/` | Archivo and IBM Plex Mono, under the SIL Open Font License in `fonts/LICENSE.txt` |

## Build the local converter

Run from the repository root with stable Rust and gzip.

```sh
rustup target add wasm32-unknown-unknown
site/build-convert.sh
```

The script prints raw and gzip sizes. Serve the resulting folder over HTTP and open `/convert/`.
Keep the worker, module, fonts and scripts on the same origin. No JavaScript build or WASM tools are needed.
To check [conversion](../docs/convert.md) against the CLI, build it with `cargo build -p feruscad-cli`,
then run `node crates/wasm/tests/parity.mjs` with Node 22.7 or newer.
For the browser checks, run `node crates/wasm/tests/browser.mjs` with `playwright-core` and Chromium installed.
Set `CHROMIUM` to the browser executable if it is outside the Playwright cache.

## Look at it

```sh
python3 -m http.server -d site
```

Then open <http://localhost:8000>. Opening `index.html` as a file shows the page and the viewers, but a browser loads no source and no check
answers that way.

## Rebuild the demos and the docs

```sh
site/build.sh                                               # builds feruscad first, which takes some minutes
FERUSCAD_BIN=target/release/feruscad site/build.sh     # with a program that is built already
```

It stops when a demo is not formatted, or fails or warns in `feruscad check --ends`. The viewers, pictures and `llms-full.txt` come out the same each
time. `check.txt` differs in its last line, which says how long the check took.

Rebuild whenever a demo, the documentation, or the CLI options change. For a new demo, make `demos/<slug>/model.fcad`, run the
script, and add a tab in `index.html` and its text in `app.js`.

## Deploy

Run `site/build-convert.sh` before deployment. A Git subtree push alone omits the generated module.
For GitHub Pages, publish the built folder as a Pages artifact instead of a subtree if you need the converter.

```sh
npx wrangler pages deploy site --project-name feruscad      # Cloudflare Pages
```

- **Cloudflare Pages:** `npx wrangler login` once. Then add `feruscad.com` under the custom domains of the project
- **GitHub Pages:** choose GitHub Actions under Pages. For the domain,
  include a file `site/CNAME` with the line `feruscad.com` in the deployment.

## When something is ready

- When FerusCAD 0.1.0 ships, verify each install command before removing the pre-release notes in `index.html`, `llms.txt`, and
  `docs/install.md`. Rebuild `llms-full.txt` after updating the installation guide.
- **The demo video:** replace the `iframe` at `HERO SLOT` in `index.html`. The comment there has the tag
