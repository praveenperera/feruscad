<img src="icon.svg" width="80" alt="FerusCAD icon">

# FerusCAD

FerusCAD is a parametric CAD tool for AI agents designing parts for 3D printing. It includes a Rust geometry engine, a typed Rust SDK, and the `.fcad` modeling language.

You declare the parameters and fit rules in your model. Before writing 3MF or STL files for a slicer, `feruscad` checks that each part is closed, sits on the print bed, clears its neighbors, and passes the printability checks.

```sh
# install the latest published release on Linux or macOS (also available via npm, cargo binstall, and PowerShell below)
curl -fsSL https://github.com/praveenperera/feruscad/releases/latest/download/install.sh | bash
# install the agent skill for Claude Code, Cursor, Codex, and other coding agents
npx skills add praveenperera/feruscad --skill feruscad
# build a finished clamp with checks, STL, 3MF, STEP files, and an offline 3D viewer
feruscad demo
```

FerusCAD is early software shipped in small releases. Known bugs and missing features remain, names may change, and nobody has printed a part made with FerusCAD yet. Prebuilt installers pull the latest published release from [GitHub Releases](https://github.com/praveenperera/feruscad/releases), crates.io, and npm. Commands added in `0.3.0` (`convert`, `inspect`, `formats`, `check-toolpath`, `--cad-part`, `--cad-history`, `--ipt`, `--sldprt`, `--f3d`) require `feruscad --version` >= `0.3.0`; if an older release such as `0.2.0` is installed or before `0.3.0` is published, [build from source](docs/install.md#build-from-source).

Convert CAD files locally in your browser at [feruscad.com/convert](https://feruscad.com/convert/) (zero uploads) or on the command line with `feruscad inspect`, `feruscad convert`, and `feruscad formats` ([docs/convert.md](docs/convert.md)). Conversion reads back the output to verify it. Use `feruscad export` when you want a verified 3D-print project or editable CAD files.

## A part in `.fcad`

The wall bracket in [examples/bracket.fcad](examples/bracket.fcad) has a rounded inside corner, two countersunk screw holes, and a chamfer.

```fcad
input width: Length = 30mm in 15mm..=100mm
input screw: Length = 4.5mm in 3mm..=6mm

let reach = 40mm
let height = 50mm
let thick = 5mm
let corner = 6mm
let bevel = 1mm

fn build() -> Result<Design> {
    let bracket = side_view()?.extrude(width)?
    let bracket = for up in [22mm, 40mm] with bracket = bracket {
        bracket.drill(
            at: (thick, up, width / 2),
            way: -X,
            radius: screw / 2,
            head: .Countersink(radius: screw, angle: 90deg),
        )?
    }
    let bracket = bracket.chamfer(edges().at((reach, thick, width / 2)), size: bevel)?
    design(parts: [part("bracket", bracket)?])
}

fn side_view() -> Result<Loop> {
    path(from: (0mm, 0mm))?
        .line(to: (reach, 0mm))?
        .line(to: (reach, thick))?
        .line(to: (thick + corner, thick))?
        .tangent_arc(to: (thick, thick + corner))?
        .line(to: (thick, height))?
        .line(to: (0mm, height))?
        .close()
}
```

## Install

Choose one of these commands to install or run `feruscad`.

```sh
# Linux and macOS (Bash)
curl -fsSL https://github.com/praveenperera/feruscad/releases/latest/download/install.sh | bash

# Windows, in PowerShell
irm https://github.com/praveenperera/feruscad/releases/latest/download/install.ps1 | iex

# Cargo: takes the prebuilt binary, or builds it from source
cargo binstall feruscad-cli
cargo install --locked feruscad-cli

# npm: installs it, or runs it without an install
npm i -g feruscad
npx feruscad
```

See [docs/install.md](docs/install.md) for supported systems, how to choose a version or install directory, and how to update or uninstall FerusCAD.

## Build

From the repository root, use stable Rust to build the CLI, then check and export the starter model.

```sh
cargo build --release -p feruscad-cli
target/release/feruscad check examples/starter.fcad width=80mm
target/release/feruscad export examples/starter.fcad --out out/starter
```

Compiling the `lang` crate can take up to 6 GB of memory. If memory is tight, add `-j 2`.

## Set up a printer

`feruscad init --printer bambu-p1s` creates a starter model and writes the printer’s bed dimensions to `printer.json` beside it. Run `feruscad init --list` to see the other printers.

The bed and nozzle dimensions come from the manufacturer. FerusCAD uses defaults for first-layer height and fits. [Record measurements](docs/printers.md#where-each-value-comes-from) after printing the calibration plate.

## Check and export a model

`check` builds the parts and reports sizes, volumes, clearances, and printability warnings. [`check --all-sizes`](docs/command.md#all-sizes-at-once) proves dimensional limits across input ranges and marks which checks rely on samples. `test` runs declared model tests, `ready` runs full pre-print verification (checks, tests, range ends, and OrcaSlicer in Docker), `slice` estimates print time and filament with local OrcaSlicer profiles, and `optimize` searches declared input ranges for lighter or faster verified designs.

`export` writes 3MF and STL files for a slicer, a JSON report, six-view inspection PNGs (`pictures/overview.png`), and an offline 3D viewer (`viewer.html`, supporting links like `viewer.html#view=front&cut=z:12`). Add `--step` (`--step-schema ap214|ap242`), `--glb`, `--dxf`, `--svg`, or editable CAD outputs (`--fcstd` and `--f3d` for the whole design, or `--fcstd`, `--ipt`, `--sldprt`, `--f3d` for one part with `--cad-part NAME`, each with `--cad-history strict|allow-fixed`).

Existing `.bcad` models still work alongside `.fcad` models.

## For AI agents

Install the skill with `npx skills add praveenperera/feruscad --skill feruscad`. In Claude Code, you can also install it as a plugin.

```text
/plugin marketplace add praveenperera/feruscad
/plugin install feruscad@feruscad
```

If you don’t use the skill, paste these instructions into `AGENTS.md` or a rule in `.cursor/rules`.

```md
- Model parts for 3D printing as `.fcad` files with FerusCAD. Before the first one, run `feruscad guide agents.md`
- Never guess a call: `feruscad guide <task>`, `feruscad calls <word>` and `feruscad explain <code>` look things up
- After each change run `feruscad check part.fcad --json`, and fix the model until no problem and no warning is left
- To inspect geometry visually, run `feruscad look part.fcad --view iso --cut y=0` and open the PNG
- Run `feruscad ready part.fcad` to run design checks, declared model tests, range ends, and slicing before export. State which fits are not measured
- For editable CAD export, `--fcstd` and `--f3d` write the whole design unless you pass `--cad-part NAME`. `--ipt` and `--sldprt` need `--cad-part NAME` for multi-part models. Also use `--cad-history strict` when fixed-solid fallback is unacceptable
```

- Start with [docs/agents.md](docs/agents.md). The skill is in [skills/feruscad/SKILL.md](skills/feruscad/SKILL.md)
- [docs/quick.md](docs/quick.md) is a one-page guide to writing most parts. Copy common patterns from [docs/recipes.md](docs/recipes.md)
- Look up calls and errors from the CLI with `feruscad guide`, `feruscad calls <word>`, and `feruscad explain <code>`
- See [docs/limits.md](docs/limits.md) for what the checks catch and what you still need to inspect yourself

## Examples and editor support

- [examples/](examples/README.md) has 16 runnable `.fcad` models, including a parametric box, editable-CAD plate, hex bolt, crank-slider assembly, and lithophane vase
- [models/ladder/](models/ladder/) has 47 more `.fcad` models, including brackets and gearboxes
- [models/benchmarks/](models/benchmarks/) has four printable assemblies that check how parts fit and move
- [editors/](editors/README.md) has `.fcad` syntax highlighting for Zed (Tree-sitter), TextMate/Shiki editors, and GitHub

## Modeling tools

Draw 2D profiles with lines, arcs, ellipses, Beziers, and smooth curves. You can apply sketch constraints, combine shapes with 2D Booleans, offset contours, and round corners.

In 3D, you can extrude with twist and taper, revolve, loft, or sweep along paths or helices. FerusCAD also supports NURBS and freeform surfaces, patches, shells, offsets, drafts, rounds, and chamfers.

Raise, engrave, or inlay TTF/OTF text and check whether it’s legible at your nozzle size. You can also wrap designs around curved faces, knurl grips, and add procedural textures.

Model spur, helical, herringbone, ring, rack, bevel, and worm gears or build planetary sets. Joint options include hinges, snap fits, dovetails, latches, screw lids, and bayonets. You can check clearances as parts move.

Field and lattice tools support signed-distance blends, gyroid and strut lattices, wall infill, and grid-based offsets and mesh repair.

## Print checks and file formats

FerusCAD checks bed contact, first-layer stability, overhangs, thin walls, narrow gaps, split bodies, and clearances. It renders annotated PNGs with six views for inspection.

You can import STL, OBJ, 3MF, GLB, DXF, SVG, and STEP files in `.fcad` models. Convert Fusion 360 (`f3d`/`f3z`), single Inventor (`ipt`) and SOLIDWORKS (`sldprt`) parts, STEP, Parasolid (`x_t`/`x_b`), IGES, FreeCAD (`FCStd`), 3MF, GLB, STL, OBJ, DXF, and SVG files locally in your browser at [feruscad.com/convert](https://feruscad.com/convert/), or use `feruscad convert` on the command line for all of those plus multi-file Inventor (`iam`) and SOLIDWORKS (`sldasm`) assemblies ([docs/convert.md](docs/convert.md)). FerusCAD exports checked 3MF, STL, STEP, FreeCAD, Inventor, SOLIDWORKS, Fusion 360, GLB, DXF, and SVG files.

- [Editable CAD export](docs/command.md#editable-freecad-documents-and-cad-parts) (`--fcstd`, `--ipt`, `--sldprt`, `--f3d`) keeps shared parameters, constrained sketches, and features for supported steps. The default `--cad-history allow-fixed` falls back to numeric features or fixed surfaces in `--fcstd`, and to a checked fixed solid in `--ipt`/`--sldprt`/`--f3d` only when every curved face is supported—parts with unsupported curved faces stop `--ipt`/`--sldprt`/`--f3d` export with exit code 2 and write no files (use `--step` or `--fcstd` instead). `--cad-history strict` stops before replacing any file if editable history would be lost. `--f3d` writes a design with several parts as components with joints for its mates. Pass `--cad-part NAME` to select one part (required for multi-part `--ipt` and `--sldprt`). See [docs/freecad.md](docs/freecad.md) and [docs/convert.md](docs/convert.md).
- [STEP export](docs/step.md) defaults to AP214 and supports `--step-schema ap242`. It preserves the corners of edge-to-edge ruled lofts and uses spline surfaces for round spring wire and involute worm flanks.
- [IGES import and export](docs/iges.md) in `feruscad_files` and `feruscad convert` reads and writes closed solids with face colors, part names, and placed copies. The reader joins trimmed surfaces into solids and reports skipped or ambiguous parts.
- [Parasolid XT and XB](docs/parasolid.md) in `feruscad_files` and `feruscad convert` reads and writes solids and assemblies. Output is unverified by a licensed Parasolid kernel.
- [GLB export](docs/files.md#a-glb-file-for-a-page-or-a-phone) rounds coordinates to 32 bits, then checks that each part is still closed and within range.
- [Drawing export](docs/command.md#flat-drawings-for-a-laser-cutter) preserves round holes and corners as true circles and arcs, and reports how many curves use line segments.

## Documentation

| To | Read |
| --- | --- |
| install FerusCAD on Linux, macOS, or Windows | [docs/install.md](docs/install.md) |
| make a first part and calibrate your printer | [docs/start.md](docs/start.md) |
| write most parts with a one-page guide | [docs/quick.md](docs/quick.md) |
| copy a short program for a lid, a hinge, a sign, or a gear | [docs/recipes.md](docs/recipes.md) |
| convert CAD files in the browser or CLI, or export editable CAD | [docs/convert.md](docs/convert.md) |
| understand printer limits and what checks can’t tell you | [docs/limits.md](docs/limits.md) |
| make parts as a coding assistant | [docs/agents.md](docs/agents.md) |
| consult the full language reference | [docs/language.md](docs/language.md), and the models in `models/` |
| set up a printer | [docs/printers.md](docs/printers.md) |
| check fit and motion, then play the motion in the viewer | [docs/motion.md](docs/motion.md) |
| add up tolerances and distinguish proofs from sample checks | [docs/tolerance.md](docs/tolerance.md) |
| look up commands, options, JSON output, and exit codes | [docs/command.md](docs/command.md) |
| check which curves and corners a STEP file keeps | [docs/step.md](docs/step.md) |
| check sliced G-code for bores, thin walls, gaps and trapped support (`feruscad check-toolpath`) | [docs/toolpath-check.md](docs/toolpath-check.md) |
| edit a part’s sketches and features in FreeCAD | [docs/freecad.md](docs/freecad.md) |
| get the steps, sketches, and face names of a design as JSON | [docs/history.md](docs/history.md) |
| write a model in Rust | `cargo doc --open -p feruscad`, the pages in `docs/`, and the models in `crates/models` |
| share proof of the clearances between parts | [docs/certificates.md](docs/certificates.md) |
| judge a finished file | [crates/check/README.md](crates/check/README.md) |
| compare files from two engines | [crates/compare/README.md](crates/compare/README.md) |
| change the engine or publish a release | [DESIGN.md](DESIGN.md), which describes each crate and the release process |
| report a bug or a conversion / CAD open failure | [GitHub bug report form](https://github.com/praveenperera/feruscad/issues/new?template=bug_report.yml) (diagnostic logs optional; redact private paths and designs) |
| see what came from the Blood engine | [PORTED.md](PORTED.md) and the pages it links to |

## Repository layout

| Path | Contents |
| --- | --- |
| [crates/](crates/) | Rust geometry kernel, typed `feruscad` SDK, `.fcad` language, CLI, and judge. [DESIGN.md](DESIGN.md) describes each crate |
| [docs/](docs/) | Guides for the CLI, the language, and the SDK |
| [models/](models/) | The models that the tests build, including the [ladder](models/ladder/) and [assembly benchmarks](models/benchmarks/) |
| [proofs/](proofs/README.md) | Proofs about the code, the geometry, the language, and how files are written |
| [reference/](reference/) | Saved results from the older engine that [feruscad-compare](crates/compare/README.md) reads |
| [release/](release/) | Scripts that package, test, and draft a release |
| [npm/](npm/README.md) | npm packages for the `feruscad` command and the script that stages and publishes them |
| [site/](site/README.md) | Website, interactive demos and documentation |
| [examples/](examples/README.md) | Runnable `.fcad` example models |
| [editors/](editors/README.md) | Tree-sitter grammar, Zed extension, and TextMate grammar for `.fcad` |
| [skills/feruscad/SKILL.md](skills/feruscad/SKILL.md) | Agent skill for designing 3D-printed parts with FerusCAD |
| [fonts/inter/](fonts/inter/) | A subset of the Inter font used by text examples and tests |

## Tests

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

GitHub runs the same checks in [rust.yml](.github/workflows/rust.yml). To test one crate, use `-p`, as in `cargo test -p feruscad-kernel`. The `stress` crate also judges random parts. Run `cargo run --release -p feruscad-stress -- skins all 1 1000`.

## History

FerusCAD began as a set of packages written in Blood. Those packages are frozen on the [legacy-blood](https://github.com/praveenperera/feruscad/tree/legacy-blood) branch. [reference/](reference/) stores the Blood engine’s results for comparison with the current engine.

## License

[Apache-2.0](LICENSE)
