<img src="icon.svg" width="80" alt="FerusCAD icon">

# FerusCAD

FerusCAD is a parametric CAD tool for AI agents designing parts for 3D printing. It includes a Rust geometry engine, a typed Rust SDK, and the `.fcad` modeling language.

You declare the parameters and fit rules in your model. Before writing 3MF or STL files for a slicer, `feruscad` checks that each part is closed, sits on the print bed, clears its neighbors, and passes the printability checks.

```sh
# install the prebuilt command on Linux or macOS (also available via npm, cargo binstall, and PowerShell below)
curl -fsSL https://github.com/praveenperera/feruscad/releases/latest/download/install.sh | bash
# the skill for Claude Code, Cursor, Codex and other agents
npx skills add praveenperera/feruscad --skill feruscad
# a finished clamp with its checks, STL, 3MF and STEP files, and a 3D viewer
feruscad demo
```

FerusCAD ships in small releases (`0.1.0`, `0.2.0`, `0.3.0`, and so on). It’s still early. There are known bugs and missing features, and names may change. Nobody has printed a part made with FerusCAD yet.

[Inspect and convert CAD files](docs/command.md#inspect-and-convert-cad-files) with `feruscad inspect` and `feruscad convert`. Use `feruscad formats` to list the supported pairs. Conversion checks that the output can be read. Use `feruscad export` for a verified print project.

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

`check` builds the parts and reports sizes, volumes, clearances, and printability warnings. [`check --all-sizes`](docs/command.md#all-sizes-at-once) can prove dimensional limits across input ranges and show which checks rely on samples.

`export` writes 3MF and STL files for a slicer, a JSON report, six-view inspection PNGs (`pictures/overview.png`), and an offline 3D viewer (`viewer.html`). To open the viewer at a particular cut, use a link like `viewer.html#view=front&cut=z:12`.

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
- To see it, run `feruscad look part.fcad --view iso --cut y=0` and open the PNG
- Run `feruscad ready part.fcad` to check the design, declared model tests, range ends and slicing before export. Say which fits are not measured
```

- Start with [docs/agents.md](docs/agents.md). The skill is in [skills/feruscad/SKILL.md](skills/feruscad/SKILL.md)
- [docs/quick.md](docs/quick.md) is a one-page guide to writing most parts. Copy common patterns from [docs/recipes.md](docs/recipes.md)
- Look up calls and errors from the CLI with `feruscad calls <word>` and `feruscad explain <code>`
- See [docs/limits.md](docs/limits.md) for what the checks catch and what you still need to inspect yourself

## Examples and editor support

- [examples/](examples/README.md) has 15 runnable `.fcad` models, including a parametric box, hex bolt, crank-slider assembly, and lithophane vase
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

You can import STL, OBJ, 3MF, GLB, DXF, and SVG files. FerusCAD exports checked 3MF, STL, OBJ, STEP, FreeCAD, and GLB files. It also writes true-scale DXF and SVG drawings for laser cutters and routers.

- [STEP export](docs/step.md) preserves the corners of edge-to-edge ruled lofts and uses spline surfaces for round spring wire and involute worm flanks.
- [IGES import and export](docs/iges.md) in the Rust library `feruscad_files` reads and writes closed solids with face colors, part names and placed copies. The reader can join trimmed surfaces into solids and reports skipped or ambiguous parts.
- [Parasolid XT and XB](docs/parasolid.md) in `feruscad_files` reads and writes solids and assemblies. Output is unverified by a licensed Parasolid kernel.
- [FreeCAD export](docs/freecad.md) keeps shared parameters, constrained sketches and features for supported steps, and falls back to numeric features or fixed surfaces otherwise. Use `--fcstd part.FCStd --cad-history strict` to require editable history, or add `--cad-part NAME` to select one part.
- [GLB export](docs/files.md#a-glb-file-for-a-page-or-a-phone) rounds coordinates to 32 bits, then checks that each part is still closed and within range.
- [Drawing export](docs/command.md#flat-drawings-for-a-laser-cutter) preserves round holes and corners as true circles and arcs. It reports how many curves it represents with short line segments.

## Documentation

| To | Read |
| --- | --- |
| install FerusCAD and make a first part | [docs/start.md](docs/start.md) |
| write most parts with a one-page guide | [docs/quick.md](docs/quick.md) |
| copy a short program for a lid, a hinge, a sign or a gear | [docs/recipes.md](docs/recipes.md) |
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
