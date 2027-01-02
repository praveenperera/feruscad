---
name: feruscad
description: Design parts for 3D printing or editable CAD with FerusCAD (.fcad), and inspect or convert CAD files. Use when someone wants a printable part, a change to one, checked 3MF/STL/STEP/FCStd/IPT/SLDPRT/F3D exports, G-code toolpath checks, or CAD conversion.
---

# FerusCAD

A part is one `.fcad` text file. The `feruscad` CLI checks it, builds it, renders inspection PNGs, writes slicer files and editable CAD outputs, checks sliced G-code, and converts CAD files. The manual is built into the CLI, so look calls up there instead of guessing.

If `feruscad --version` fails, install a prebuilt release first (ask before modifying the machine):

```sh
# Linux and macOS (prebuilt release binary)
curl -fsSL https://github.com/praveenperera/feruscad/releases/latest/download/install.sh | bash
# Or via Cargo binstall / npm (also works on Windows; PowerShell script in docs/install.md)
cargo binstall feruscad-cli
npm i -g feruscad
```

Check `feruscad --version`. Commands added in `0.3.0` (`convert`, `inspect`, `formats`, `check-toolpath`, `--cad-part`, `--cad-history`, `--ipt`, `--sldprt`, `--f3d`) require `0.3.0` or newer, and `walls:`, `infill:`, `line_to_line`, `independent_parts`, `insert_step_driven`, `insert_step_threaded`, `with_removal`, `medium: .Wood`, `medium: .Anchor(..)`, `turned(.., around:)` on a direction and `feruscad fit` need `0.4.0` or newer. If an older release such as `0.2.0` is installed, before `0.3.0` is published, or on an unsupported target, build from source per `docs/install.md#build-from-source` (requires stable Rust, several minutes, up to 6 GB RAM; pass `-j 2` if memory is tight):

```sh
cargo install --locked --git https://github.com/praveenperera/feruscad feruscad-cli
```

## Before the first model

Read these two built-in guides (~10 kB total)—they cover most parts:

```sh
feruscad guide agents.md
feruscad guide quick.md#a-whole-model quick.md#traps quick.md#calls
```

`feruscad guide agents.md` prints the intro and lists its sections; to read the warning, CAD export, and handoff sections directly, run:

```sh
feruscad guide agents.md#read-every-answer-to-its-end agents.md#export-editable-cad-and-convert-files agents.md#before-you-hand-it-over
```

## Look up the rest

```sh
feruscad guide round edges     # a task in a few words, with a program to copy
feruscad guide how parts go together   # assembly order, surroundings, tool access
feruscad guide recipes.md      # index of 35 short programs: lids, hinges, screws, signs, gears
feruscad calls thread          # matching calls with signatures and arguments
feruscad calls Part            # constructors and methods for a type
feruscad explain missing_unit  # an error code with wrong and right examples
```

Search for a specific call rather than `Solid` (which prints ~35 kB). Bare `feruscad calls` prints the full library.

## The modeling loop

1. **Start.** `feruscad init --printer bambu-p1s` writes `printer.json` with a preset bed and a starter box-with-lid if the folder has no model (`feruscad init --list` lists presets). `feruscad new clip` creates `clip.fcad`.
2. **Build and check iteratively.** Make the main body, then add one feature at a time:

   ```sh
   feruscad check clip.fcad --json
   # once you declare `test "..." { ... }` blocks in clip.fcad (a fresh `feruscad new` model has no tests and exits 2):
   feruscad test clip.fcad --json
   ```

   `problems` gives each error with line number and `hint`. In `report`, `answers` entries include `verdict` and `is_warning`, and `counts` totals them. Exit code 0 can still include warnings—read every warning.
3. **Check how parts go together** whenever a design has two or more printed parts, or one that mounts on or inside something that exists. Without an order, `ok` covers the final places only and `check` prints a `note` (`report.notes`). Model the surroundings as `reference` parts, and add an order to `requirements`:

   ```text
   let order = assembly_order(base: [housing], steps: [insert_step(bracket, Y, 80mm)?, insert_step(insert, Y, 80mm)?])?
   design(parts: [bracket, insert, housing], fits, requirements: [order])
   ```

   Each step slides one rigid part past those already installed. Keep `check_fastener` for seating and engagement. Its standalone tool check counts the modeled screw itself and parts installed later as obstacles. For a screw modeled as `bolt`, use `without: [bolt]` and add any later parts to the list. Never exclude an obstacle already in place.

   Use `insert_step_driven` for a modeled screw or `insert_step_threaded` with `thread_fit` for a tapped hole. Both reject `without` because `assembly_order` supplies the obstacles automatically. Add `with_handle` for driver swing and `with_removal` for service. See `feruscad guide motion.md#driven-screws-and-driver-swing`.

   **FerusCAD treats every part of a model as rigid.** For a part held by a bead, hook or latch on something that bends, add a scene with the arms moved to their stop and ask for `part_play` there too, or state with `deeper_than` how far the arms can move, plus the play to the side of the part that they hold. Holding at rest does not show that the part stays in. For a latch that opens by hand, state only `play + wear + printer.nozzle()`, without the way of the arm: it then holds while nobody moves the arm. No check in a `.fcad` model says anything about force or strength. See `feruscad guide motion.md#a-part-held-by-something-that-bends` and `feruscad guide motion.md#the-length-for-a-latch`.

   For a soft or squeezable reference part, ask whether each size was measured loose or under load. Make the size an input whose range covers both, and check its `part_play` at both ends with `--ends`.

   For a multi-move path or a snap that flexes, use the applicable Rust checks or disclose the unchecked step. Inspect hand clearance and sight lines separately. For a printed snap or latch, fillet the roots of arms that you model yourself, put a stop behind an arm that a finger bends, do not rely on a very shallow hook, and use the strain that the filament takes again and again (about 0.5–1% for PLA), not the elongation at break of its data sheet.
4. **Inspect visually**, even while `check` refuses the model, and open the PNG path in `picture`:

   ```sh
   feruscad look clip.fcad --json                            # six-view sheet
   feruscad look clip.fcad --view front --cut y=0 --json     # single cut view
   feruscad look clip.fcad --explode 0.5 --hide lid --json   # exploded, hiding one part
   ```

   A picture proves nothing; take measurements and verdicts from `check`.
5. **Export slicer files or editable CAD:**

   To test strict editable export across all four CAD formats anywhere (even outside a repository checkout), save this self-contained `plate.fcad` and export it:

   ```fcad
   //! Plate with one through hole and one blind hole
   /// Width of the plate
   input width: Length = 60mm in 50mm..=90mm
   /// Thickness of the stock
   input thick: Length = 10mm in 6mm..=20mm
   /// Corner fillet radius
   input corner: Length = 3mm in 1mm..=3.5mm

   fn build() -> Result<Design> {
       let half = width / 2
       let rounding = corner
       let stock = rectangle(width, height: 40mm, at: (half, 20mm))?.extrude(thick)?.named("stock")?
       let edge = stock.named_edges("stock".side(1, of: 4), "stock".side(2, of: 4))?
       let rounded = stock.fillet(edge, radius: rounding)?
       let bored = rounded.drill(at: (half, 20mm, thick), way: -Z, radius: 3mm)?
       let result = bored.drill(at: (12mm, 20mm, thick), way: -Z, radius: 2mm, depth: 4mm)?
       design(parts: [part("plate", result)?])
   }
   ```

   ```sh
   feruscad export plate.fcad --fcstd plate.FCStd --ipt plate.ipt --sldprt plate.sldprt --f3d plate.f3d --cad-history strict --out out/plate
   # models outside shared history (such as clip.fcad from `feruscad new`) export via checked allow-fixed fallback:
   feruscad export clip.fcad --step clip.step --step-schema ap242 --cad-part base --fcstd base.FCStd --ipt base.ipt
   ```

   - `--cad-part NAME` selects one part for all requested CAD files, including `--fcstd` (required for multi-part `--ipt` and `--sldprt`. Without it, `--fcstd` and, since `0.4.0`, `--f3d` write the whole design).
   - `--cad-history allow-fixed` (default) preserves editable sketches/features where supported, falling back to numeric features/fixed surfaces in `--fcstd` and to a checked fixed solid in `--ipt`/`--sldprt`/`--f3d` only when every curved face is supported. Unsupported curved faces stop `--ipt`, `--sldprt`, and `--f3d` export with exit code 2 without writing slicer or CAD files—omit those flags and use `--step` or `--fcstd`. `--cad-history strict` refuses any fallback. All checks run offline (`native_verified: false`).

   Before a large print with a snap or another new joint, offer a small test piece: an enum scene that cuts everything but the joint away from the finished parts. See `feruscad guide recipes.md#a-small-test-piece-of-a-joint`.
6. **Verify before printing (two OrcaSlicer modes + standalone optimize):**
   - **Pre-print gate (`ready`, Docker):** `feruscad ready clip.fcad` runs checks, declared model tests, range ends, and OrcaSlicer inside **Docker** with built-in offline settings before writing `out/clip`. Only `READY` means every step passed. Without Docker, run `feruscad ready clip.fcad --no-slicer` and tell the user the part was not sliced.
   - **Local slicing (`slice`) and optimization (`optimize`):** `feruscad slice` runs a **local `orca-slicer`** binary using three user-supplied flattened JSON profiles (`--printer-profile`, `--filament-profile`, `--process-profile`; see `feruscad slice --help`). `feruscad optimize` works **standalone** without OrcaSlicer or profiles for geometry, rough mass, cost, height, and orientation search, and optionally takes local `orca-slicer` profiles for sliced mass, cost, and print-time scoring. `feruscad check-toolpath plate.gcode --expect checks.json --support` verifies sliced G-code.
   - Open `out/clip/pictures/overview.png` and share `out/clip/viewer.html` (links like `viewer.html#view=front&cut=z:12&hide=lid` open a specific view and cut).

## Inspect and convert CAD files

```sh
feruscad formats --json
feruscad inspect motor.step --json
feruscad convert motor.step --to glb -o motor.glb --report report.json
```

Supports Fusion 360 (`.f3d`/`.f3z`), Inventor (`.ipt`/`.iam`), SOLIDWORKS (`.sldprt`/`.sldasm`), STEP, Parasolid (`.x_t`/`.x_b`), IGES, FreeCAD (`.FCStd`), 3MF, GLB, STL, OBJ, DXF, and SVG (`--dry-run --json` checks the plan first; `--unit mm` for STL/OBJ; `--select ID` for subsets; `--allow-repairs` for repaired STEP). Browser conversion with zero uploads is also at `https://feruscad.com/convert/` (`feruscad guide convert.md`).

Sizes go after the file with units (`feruscad check clip.fcad width=80mm`). Exit codes: `0` done, `1` model/toolpath/conversion refused, `2` bad command, unreadable file, or CAD export refusal (`--cad-history strict` or unsupported curved faces on `--ipt`/`--sldprt`/`--f3d`), `3` internal error in `feruscad`.

## Rules

- Fix the model, never the check. Use `--except` only when the user agrees.
- Answer every warning: reorient for printing, add `supports:` or `brim:`, or explain why it is acceptable.
- Give a part that carries a load `walls: 6` and `infill: 40` in its `part(..)`. They reach the OrcaSlicer files, and no check judges strength.
- Before handing over several parts or a mount, read `procedure coverage:` (`report.procedure_coverage` in JSON) even on exit 0. Compare the base and ordered parts with the intended sequence, resolve omissions and short strokes, and check the assembly and fastener verdicts. Tell the user which tool paths and removals passed and what remains unverified.
- Compute expected sizes, volume, and hole counts from the request independently and compare with `check`.
- Report which sizes you chose, which face sits on the bed, and what no check can catch (`feruscad guide limits.md`).
- Fits are defaults until the user measures their printer with `feruscad calibrate`. Never write unmeasured fits into `printer.json`. A bare number counts as an estimate; write real measurements as `{ "value": 0.15, "source": "measured" }`.
- Never guess a gap for one size. The fit that the user wants, the gap that is drawn and the fit that a print gave are three separate things. For "Make this a snug fit on my printer", see [the steps below](#make-this-a-snug-fit-on-my-printer).
- Use `line_to_line(a, b)?` for two parts drawn with 0 mm between them, with `around: Z` for the sides. It checks the drawing, and says nothing about how tight the parts feel.
- Never send anything to a printer unless asked, and never modify the user's OrcaSlicer projects.

## Make this a snug fit on my printer

1. Ask what the user has tried, here for a 4 mm pin in an upright hole. Ask the user for a setting that you do not know:

   ```sh
   feruscad fit query --kind pin-in-hole --size 4 --want snug --profile printer.json --filament "PLA Pro" --slicer "Orca 2.3, 0.20 mm Standard" --nozzle 0.4 --layer 0.2 --walls 3 --flow 98 --temp 210 --json
   ```

2. Exit code 0: draw `draw.opening_mm` as it is, without `printer.hole(..)`, and put `draw.check` into the fits. At 0 mm that is `line_to_line(plate, pin)?`.
3. Keep a gap that the user or the model already has. Add `--at-gap 0.1 --per-side`, and tell the user if `chosen_gap.verdict` is not `gives_desired_fit`. Change it only when they say so.
4. Exit code 1: quote no number. Offer the labeled test piece in `next`, such as `feruscad fit coupon --kind pin-in-hole --size 4 --steps=-0.05,0,0.05,0.1,0.15 --per-side --orientation upright`. Always state `--per-side` or `--total`.
5. Log what the user felt, such as `feruscad fit record --manifest out/fit-coupon/coupon.json --trial 4@0=snug ..`, and ask again. `feruscad guide fit coupon` has the details.
