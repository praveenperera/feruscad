# feruscad.com

Static pages with no framework. Build the converter before serving or deploying this folder.

| File | Made by |
| --- | --- |
| `index.html`, `style.css`, `app.js`, `nav.js`, `convert/**/index.html`, `tools/index.html`, `tools/style.css`, `tools/generator.css`, `tools/generator.js`, `tools/viewer.js`, `tools/verdicts.js`, `tools/copy.js`, `tools/dock.js`, `agents/index.html`, `agents/style.css`, `demos/playground.js`, `demos/viewer-picker.js`, `demos/model-client.js`, `demos/model-worker.js`, `tools/organizer/`, `tools/drill-guide/`, `tools/hose-adapter/`, `tools/project-box/`, `llms.txt`, `demos/*/model.fcad` | hand |
| `tools/*/starter.fcad` | `UPDATE_STARTERS=1 node site/tests/<tool>.mjs`, from the defaults of the page |
| `demos/feruscad_model.wasm`, `demos/feruscad_model.wasm.gz` | `build-showcase-wasm.sh` (generated locally, excluded from Git) |
| `demos/*/viewer.html`, `demos/*/check.txt`, `demos/*/preview.png`, `demos/*/<slug>.3mf`, `llms-full.txt` | `build.sh` |
| `demos/*/render.webp` | Studio render of the assembled mesh from the corresponding viewer, with the enclosure lid raised |
| `tools/convert.webp`, `tools/organizer.webp`, `tools/hose-adapter.webp`, `tools/project-box.webp`, `tools/drill-guide/render.webp` | Transparent renders of meshes from `demos/feruscad_model.wasm` used on `/tools/` and the homepage Tools section |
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
The four featured models are **Drawer organizer** (selected on load), **Cable organizer**,
**Battery tray**, and **Plant pot & tray**. **More examples** lists **Adjustable phone stand**,
**Snap enclosure**, **Planetary gearbox**, **Wall bracket**, **Barrel hinge**, and **Spur gears**.
Use the arrow keys on the model tabs or the dropdown in the top left of the 3D view.
The dropdown uses the same two groups in the same order in both the embedded and full-screen viewers,
letting you switch among all ten models without leaving full screen and keeping the main page in sync when you return.
After **Back**, the main page also keeps the model you had picked in that tab, and corrects the viewer if the browser restores another one.
On mobile the viewer stays above the controls until you scroll past the model.

Zoom, pan and orbit stay while you change sliders, run code or return to the example. The build plate,
the cross-section and the rest of the view stay too. **Reset view** in the viewer or `R` frames the model again,
and so does a change of model.

- **Customize** has sliders for numbers and buttons for choices. Battery size defaults to AA.
  The **18650** button sets `battery=Li18650` in the export command and `.Li18650` in the source.
- **Code** lets you edit the program. **Run** or `Cmd/Ctrl+Enter` updates the model and controls.
  For known choices the editor also accepts a bare variant such as `input battery: Battery = Li18650;`
  and adds the dot for the downloaded file.
- **Checks** shows problems first, then dimensions and geometry results. Expand **Show technical details**
  to read the check log.
- A change shows the new model first and checks it afterwards, on the same evaluated build. Downloads
  and **Full screen** stay disabled until the checks pass. If they fail or cannot finish, the last model
  that passed returns to the 3D view, the error appears above the controls and in **Checks**, and your
  edit stays.
- A newer change drops older previews and checks. The last model that passed returns until the new one is
  ready. The gearbox updates only when you release a slider.
- The new `.3mf` and `.fcad` files replace the original ones after the checks pass. The extra CAD
  formats are for the original model. Return to the default values or use **Reset to example**
  to restore those files. Run the export command from the download folder.
- The plant pot guide shows how to seat the pot on the tray. The phone stand guide shows
  the hinge parts and assembly steps. The M6 bolt length varies from 80 to 110 mm with the stand width.

The page loads the model module and starts its worker only on a control change or **Run**.
`model-client.js` sends a `preview` request, which evaluates the model and returns the viewer page with a
build number. It then sends `finish` with that number for the checks and the `.3mf`. The module keeps one
build at a time and refuses `finish` for any other. If a newer change arrives, the client sends `discard`
instead of `finish`. Checks that are already running get 100 ms to end before the client replaces the
worker, which reuses the compiled module.
Build it with `site/build-showcase-wasm.sh` for live local previews. Browsing models or editing
text alone does not load it.

### How the view stays through a rebuild

A rebuild does not load a page. `app.js` and `tools/viewer.js` pass the new `viewer.html` to
`window.fcadViewer.updateHtml(html)` of the page that is open. That page swaps the parts, plates, sizes and motions in
its own canvas, so nothing flashes and a drag goes on through the swap. **Reset to example** does the same with the page of the example.
**Full screen** still opens the new page on its own.

On a touch screen a shield over the iframe lets a finger scroll the page. The first press takes the shield away and goes
on to `window.fcadViewer.tap(x, y)`, which presses the button, slider or cube at that place in the viewer, so none of them needs two presses.

The iframe loads a page only for another model, or when the open page has no `updateHtml` or returns `false`. Then `app.js`
reads the view of the old page with `window.fcadViewer.view()` and puts that text in `data-fcad-view` on the iframe, again at the
moment the old page goes. The new page starts from the text, so its first frame already
has the right camera. A change of model removes the attribute.
Treat the text as opaque: `crates/view/src/viewer/template.html` both writes and reads it.

`demos/viewer-picker.js` runs in the head of each viewer page, so the model menu has its place before the first paint.
The downloads turn off as soon as a change starts, but fade only when a rebuild takes longer than about 0.3 seconds.

A new model may lack some of the view, such as the chosen build plate. The page then shows what it can and hands over
the view that it was given, until somebody changes it. While the checks of a preview run, `app.js` passes `true` as the
second argument of `updateHtml`, or asks with `view(true)`. A preview that lacks some of the view then always hands over the given one, so a refused model
cannot replace the view of the last checked model.

Viewer pages from an older template have none of this and open with the default view. After a change
of the template, rebuild `demos/*/viewer.html` and `demos/feruscad_model.wasm.gz` and deploy them together.

## Tools menu and gallery

Every page has the same **Tools** menu in its header, written out in the HTML. `nav.js` closes it on `Escape`, on a press outside
and when the focus leaves. It opens without JavaScript. Keep `nav.js` the last script, so it does not delay those of the page. The link of the current page has `aria-current="page"`,
also on the pages below `/convert/`.

`/tools/` shows a card for each live tool. To add a tool, put its link in the menu of every page and in `TOOLS` in the test, and
add a card and a `sitemap.xml` entry.

```sh
node site/tests/tools.mjs
```

The test compares the menu of all pages, then checks the menu and the gallery in Chromium on desktop and phone sizes.
`CHROMIUM` and `SCREENSHOT_DIR` work as for the homepage test below.

The four design tools share `tools/generator.css`, whose classes start with `gen-`. The `style.css` of a tool holds only what
that tool alone needs. One card holds the settings most people change. The rest are plain rows (`gen-row`), and rarely used
sizes stay in a closed drawer (`gen-more`). A card or row with `is-late` follows the results on a narrow screen. Only the main
download is orange. Spacing, text sizes, radii and state colors are tokens in `:root` of the main `style.css`, for every page.

### Prompts for coding agents

Each design tool ends its form with **Use with an AI agent**, a prompt to copy. The default state links the FerusCAD skill
and the tool's `starter.fcad` (the default model of the page); when the user customizes a supported tool (such as
`/tools/organizer/`, `/tools/hose-adapter/`, or `/tools/drill-guide/`), the prompt embeds the live `.fcad` source directly.
After a change to the defaults or to `fcad.js`, write the starter again:

```sh
UPDATE_STARTERS=1 node site/tests/hose-adapter.mjs
feruscad check site/tools/hose-adapter/starter.fcad
```

The test of each tool fails when its starter differs from the default model. `tests/agent-prompt.mjs` holds the shared checks.

## Drawer organizer

`/tools/organizer/` turns a drawer and a list of objects into a program, and builds it with the same module and worker
as the homepage. It needs `demos/feruscad_model.wasm.gz`. Without the module the plan still works, but the 3D view and
the downloads do not.

The generators share these files in `tools/`:

| File | What it does |
| --- | --- |
| `generator.js` | The state of the build, the 3D view, the check list, the code, the downloads and the tabs. `createGenerator` lists what a page gives it |
| `viewer.js` | Shows a model in the iframe and swaps in the next one |
| `verdicts.js` | Reads the lines of the checks |
| `copy.js`, `dock.js` | The copy buttons, and the bar that leads to the results on a phone |

| File in `tools/organizer/` | What it does |
| --- | --- |
| `config.js` | Presets, printers, `mm`/`in` + fraction parsing, and limits. `parseConfig` reads the form once and gives lengths in hundredths of a millimeter |
| `arrangement.js`, `edits.js`, `editor.js` | Manual layout state, lock/drag/swap/resize/split moves, undo/redo history and plan interaction |
| `layout.js` | `planLayout` places compartments (around locked manual edits, with optional per-object pocket depth and finger scoops) and splits trays, skipping empty spare-only trays by default. The same input gives the same plan |
| `fcad.js` | Writes the `.fcad` for a plan |
| `state.js` | Encodes/decodes shareable `#` URL state (`v=1` automatic, `v=2` manual edits) and `localStorage` persistence |
| `prompt.js` | Builds the live AI-agent prompt with printer profile JSON and embedded `.fcad` source |
| `plan.js`, `checks.js` | The drawn plan and the check summary |
| `app.js` | The form, the headline and the words of the page |

- **Exact fit** fills the drawer less 0.5 mm on each side. The organizer splits into trays where it is larger than the
  printer, with 0.5 mm between two trays. Compartments can be dragged, swapped, resized, rotated, moved between trays,
  locked and undone/redone by mouse, touch or keyboard, and tray splits can be dragged within bed limits.
- **42 mm grid** makes one flat-bottomed bin for each group of equal objects. A bin is 42 mm per unit less 0.5 mm, in 7 mm height
  steps. It has no Gridfinity base profile, magnet holes or stacking lip, and the page has to say so.
- Each generator passes the chosen printer bed (`bed_mm`) directly to `feruscad_model.wasm.gz`, so `.3mf` plate layout and bed checks match the selected printer without needing a slicer Arrange pass.
- `/tools/hose-adapter/` supports independent End A / End B tapers with seating-depth estimates, hides stop ridges when a collar or taper already stops the hose, offers printable banded fit-test rings alongside full adapters, and requests verified analytical `.step` output via `include_step` alongside `.3mf` and `.fcad`.
- `/tools/drill-guide/` exports verified `.step` alongside `.3mf` and `.fcad`, preserves exact `mm`/`in` values and presets (`5 in` = `127 mm` vs `128 mm`), supports drilling-side corner stops (`None`/`Left`/`Right`/`Both`), metal drill sleeve seats with signed fit adjustment, and optional recessed size labels checked by `STANDARD_NOZZLE`.
- `/tools/project-box/` exports verified `.step` alongside `.3mf` and `.fcad`, supports up to 8 wall openings (rim notches, slots, round holes), board thickness with centered/offset/no-hole mounts, push-on or screw lids (self-tapping or heat-set inserts), 2 or 4 external mounting tabs, and live AI-agent prompts with an explicit printer profile.
- The downloads are for the plan on screen and only work after its checks pass. The `.fcad` checks each tray against the
  chosen printer with `fits_in`.

```sh
node site/tests/organizer.mjs
```

The test checks the layout, and the page in Chromium at five window sizes. With the module present it also builds the models and compares
the downloads with the code on screen. `CHROMIUM` and `SCREENSHOT_DIR` work as for the homepage test below; `PART=models|pages`,
`SHARD=i/n`, and `LANES=n` split runs cleanly. Set `FERUSCAD_BIN` to also run `fmt --check`, `test` and `check --ends` on the generated files.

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
print/material `guide` (`filament`, `orientation`, `constraints`, optional `assembly`), and `inputs` metadata to `PARTS` in `app.js`.
For `kind: "choice"`, set `choices` and `defaultValue` to the exact variant names. Use `choiceLabels` for display names only.
In every `demos/*/model.fcad`, place each `///` doc comment directly above its `input` or documented top-level `let`,
separate consecutive documented declarations with one blank line, and keep uncommented top-level groups compact.

To run the desktop and mobile homepage showcase verification suite (with `playwright-core` and Chromium installed):

```sh
node site/tests/showcase.mjs
node site/tests/og.mjs
```

Social preview images (`site/og/*.png`, `1200×630`) are generated by `scripts/build-og.mjs` using
Playwright `chromium_headless_shell-1255` (`159.0.8154.6`) and verified against `scripts/og-hashes.json`.

Set `CHROMIUM` if the browser executable is outside the Playwright cache, and `SCREENSHOT_DIR` to save viewport screenshots.
The suite checks all ten examples in a clean checkout. With `demos/feruscad_model.wasm.gz`
present, it also runs live edits and checks the resulting downloads. Stage `demos/*/downloads/`
with `site/build-downloads.sh` to test the extra CAD formats and their return after reset.

## Deploy

Production uses Cloudflare Workers static assets on `feruscad.com` and `www.feruscad.com`.
Build the converter from the same revision as the site. Stage the committed HTML, CSS, JavaScript,
icon, `og/*.png` social previews, fonts with their license, agent guides, `tools/*/starter.fcad` starters, and demos together with `convert/feruscad_wasm.wasm.gz`,
`convert/feruscad_wasm_cadmpeg.wasm.gz`, and `demos/feruscad_model.wasm.gz`.
Exclude raw `.wasm` files. The build checks the [25 MiB limit per static asset](https://developers.cloudflare.com/workers/platform/limits/#static-assets).
Keep the directory layout and leave out build scripts, dotfiles and this README.

Run `wrangler deploy` with the existing worker configuration pointing at the staged directory.
Compare the responses on both domains with the staged files. Try the sample drawing at `/convert/`
and check that it downloads as SVG.
