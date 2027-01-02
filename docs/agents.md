# Guide for coding assistants

FerusCAD builds verified 3D-printable parts and CAD files from `.fcad` text files. If `feruscad` is not installed, see [install.md](install.md) for prebuilt releases. Commands introduced in `0.3.0` (`convert`, `inspect`, `formats`, `check-toolpath`, `--cad-part`, `--cad-history`, `--ipt`, `--sldprt`, `--f3d`) require `feruscad --version` >= `0.3.0`, and `walls:`, `infill:`, `line_to_line`, `independent_parts`, `insert_step_driven`, `insert_step_threaded`, `with_removal`, `medium: .Wood`, `medium: .Anchor(..)`, `turned(.., around:)` on a direction and the `fit` commands need `0.4.0`. If an older release is installed, [build from source](install.md#build-from-source).

1. **Read [quick.md](quick.md) once.** It has a complete model, common traps, and the calls most parts use.
2. **Look up calls and docs from the CLI instead of guessing:**

   ```sh
   feruscad guide round edges       # task guide with a complete program to copy
   feruscad guide how parts go together   # assembly order, tool access, and what no check can tell
   feruscad calls thread            # matching calls with signatures and docs
   feruscad calls Drawing           # constructors and methods for a type
   feruscad explain missing_unit    # error code with wrong and right examples
   ```

   Pass a topic to `guide` and a word or type to `calls`; bare `calls` prints more than 1,700 lines. The index at the top of [recipes.md](recipes.md) lists all 35 short programs.
3. **Iterate in small steps.** `feruscad new clip` creates a starter box-with-lid in `clip.fcad`, and `feruscad init --list` lists built-in printer presets for `init --printer`. Build the main body, run `check`, then add features one at a time. As soon as a design has a second part, or mounts among parts that exist, [check how the parts go together](#check-how-parts-go-together).
4. **Fix the model, never the check.** Diagnostic hints usually give the exact fix. `--except` skips a named check and records the exception in the report; use it only when the user agrees.

## Read every answer to its end

**Exit code 0 does not guarantee zero warnings.** Warnings start with `warns`, and the final line counts them. Save this as `ledge.fcad`:

```fcad ledge.fcad
//! A ledge that is screwed to a wall

/// Along the wall
input width: Length = 60mm in 30mm..=200mm

fn build() -> Result<Design> {
    let wall = box(width, depth: 5mm, height: 40mm, center: (0mm, 2.5mm, 20mm))?
    // starts 1 mm inside the wall so both merge into one body
    let ledge = box(width, depth: 26mm, height: 5mm, center: (0mm, 17mm, 37.5mm))?
    let holes = for x in [-width / 3, width / 3] {
        cylinder_along(from: (x, -1mm, 15mm), to: (x, 6mm, 15mm), radius: printer.hole(4.3mm) / 2)?
    }
    let body = wall.join(ledge)?.cut_all(holes)?
    dbg(body.find_features(features().holes().through())?.len())
    design(parts: [part("ledge", body)?])
}

test "default ledge" {
    holds
    has part "ledge"
}
```

Filter to the diagnostic lines:

```sh
feruscad check ledge.fcad | grep -E '^(dbg|part|reference|note|warns|error|fails|not_|refused|ok)'
```

```text
dbg ledge.fcad:14: body.find_features(features().holes().through())?.len() = 2
part ledge: size (60mm, 30mm, 40mm), from (-30mm, 0mm, 0mm), volume 19341.411mm3, rough solid mass 24g
warns foot:ledge: -7.0475deg (should be at least 10deg) warning: is how far it can lean before its own weight tips it over. ..
warns overhang:ledge: 1529.4314mm2 (should be at most 1mm2) warning: faces down within 40 degrees of level, ..
note nobody has measured these values of the printer, so they are defaults: ..
note ledge: with `print: turn(90deg, around: X)` it stands until it leans by 57.7 degrees, instead of 0 ..
note ledge: The printer hole allowance covers upright holes only. ..
ok, with 2 warnings, ..
```

A `note` is no verdict: it says what nobody checked or measured, or what may work better. Both warnings disappear when the ledge prints upside down: `part("ledge", body, print: turn(180deg, around: X))?`. Exit codes: `0` all checks hold, `1` model refused, `2` bad command, unreadable file, or CAD export refusal (`--cad-history strict` or unsupported curved faces on `--ipt`/`--sldprt`/`--f3d`), `3` internal error in `feruscad`. Add `--json` for one JSON object (warnings have `is_warning: true` and `counts` summarizes them). After `export`, `out/ledge/report.json` holds the same report.

Use `dbg(value)` to print and return intermediate values, `volume()`, `bounds()`, and `find_features(..)` to inspect geometry inside the model, `ensure(cond, "why")?` for runtime invariants, and `require cond, "why"` beside `input` declarations so invalid input combinations are refused before building (`feruscad list ledge.fcad` prints them).

## Check how parts go together

`ok` means that the parts fit in their final places. It does not mean that anybody can put them there: a screw, a lip or a wall of the surroundings can block the only way in. For every design with two or more printed parts, and for one printed part that mounts on or inside something that exists:

1. Model the surroundings as [`reference` parts](reference-parts.md), with every wall, cable and screw head that the new parts have to pass
2. Add `assembly_order(base: [housing], steps: [insert_step(bracket, Y, 80mm)?])?` to `requirements`. The base has what is there first, and each step slides one part along a direction of travel into its place
3. Keep `check_fastener` for each screw to check seating, engagement, material and [tool access](hardware.md#tool-access-and-room-for-a-screwdriver). This standalone check counts the modeled screw itself and parts installed later as tool obstacles. For a screw modeled as `bolt`, use `without: [bolt]` and add any later parts to that list. Never exclude an obstacle already in place
4. Model the screw and check tool access at its step with [`insert_step_driven`](motion.md#driven-screws-and-driver-swing) or `insert_step_threaded` for a tapped hole. Both steps reject `without` because `assembly_order` supplies the obstacles automatically. For service, add [`with_removal`](motion.md#service-order-and-how-to-remove-a-screw) and verify the order in which parts come out
5. Compare [`procedure coverage:`](motion.md#procedure-coverage) (`report.procedure_coverage` in JSON) with the planned base and steps. Resolve omissions and short strokes. Read the order verdict for tool and removal results
6. A part held by a bead, hook or latch on something that bends needs `part_play` [with the arms at their stop too](motion.md#a-part-held-by-something-that-bends), or with [`deeper_than`](motion.md#a-stop-that-is-deeper-than-the-parts-can-give) if you know how far they can move: add the play to the side of the held part. A latch that opens by hand needs only `play + wear + printer.nozzle()`, [without the way of the arm](motion.md#the-length-for-a-latch). No check in a `.fcad` model says anything about force or strength. For a multi-move path or snap deflection, use the applicable Rust checks or disclose the unverified step. Inspect room for hands and sight lines separately

Without an order, `check` prints a `note` that starts with `this design has 2 printed parts with no assembly_order`. If the model has an order with another value of an enum input, such as another scene, the note names that value. It changes no count and no exit code, so read the notes too (`report.notes` with `--json`). [Install a part](motion.md#install-or-assemble-a-part-among-existing-ones) has a complete program with a bracket, a removable insert and a housing. If the parts never go together, such as the samples of a test print, put `independent_parts("samples of one test print")?` into `requirements`, and the report gives your reason instead. Never use it to silence the note for parts that somebody assembles.

## Choose the gap of a fit

Never guess a gap, and never carry one over from another size, printer or filament. Three things are separate: the fit that the user **wants** (`loose`, `sliding`, `snug`, `press`), the gap that is **drawn** (clearance, line to line or interference), and the fit that somebody **observed** on a print. For a prompt such as "Make this a snug fit on my printer", here with a 4 mm pin in an upright hole:

1. **Ask what the user has already tried**, with the setup of the print:

   ```sh
   feruscad fit query --kind pin-in-hole --size 4 --want snug --profile printer.json --filament "PLA Pro" --slicer "Orca 2.3, 0.20 mm Standard" --nozzle 0.4 --layer 0.2 --walls 3 --flow 98 --temp 210 --json
   ```

   Ask the user for a setting that you do not know, as each one can change the fit
2. **Exit code 0: draw what it says.** `draw` in the answer has the `opening_mm` and the `check` for the model. At 0 mm that is `line_to_line(plate, pin)?`, and at +0.05 mm per side `clearance(plate, pin, gap: 0.05mm)?`. Do not add `printer.hole(..)` to that width. Never replace 0 mm with a small fake gap or `pulled`
3. **A gap that the user or the model already has stays.** Add it as `--at-gap 0.1 --per-side`, and tell the user if `chosen_gap.verdict` is `gives_another_fit` or `unknown`. Change it only when they say so
4. **Exit code 1: there is no number to quote.** Offer the coupon in `next`, such as `feruscad fit coupon --kind pin-in-hole --size 4 --steps=-0.05,0,0.05,0.1,0.15 --per-side --orientation upright`. State `--per-side` or `--total` every time, also when you tell the user a gap: 0.1 mm per side is 0.2 mm on the diameter
5. **Log what the user reports** with `fit record`, in their words, and ask again. Never record a fit that nobody tried

`line_to_line` and a `line-to-line (0)` in the report are about the drawing and never say how the parts feel. Add `around: Z` to check each side of a part that stands on a floor. [Check a fit](feedback.md#find-the-gap-for-a-fit) explains each step.

## Look while you work

Numbers cannot catch a hole on the wrong face. Render a PNG without a browser or full export, even while `check` still refuses the model:

```sh
feruscad look ledge.fcad --view iso --cut x=0
```

`--view` accepts `front`, `back`, `left`, `right`, `top`, `bottom`, `iso`, or `sheet` (six views, default). Add `--explode 0.5` to separate parts and `--hide NAME` to hide one. `--json` returns the output path in `picture`. `look` skips verification, so always rely on `check` for measurements and verdicts.

## Export editable CAD and convert files

`export` can write CAD files alongside slicer output: `--step` (AP214 default, or `--step-schema ap242`), `--fcstd` (FreeCAD), `--ipt` (Inventor), `--sldprt` (SOLIDWORKS), and `--f3d` (Fusion 360).

```sh
feruscad export ledge.fcad --step ledge.step --step-schema ap242 --fcstd ledge.FCStd --json
```

- **Part selection:** `--fcstd` and `--f3d` export the whole design by default, and `--f3d` turns mates into joints. Pass `--cad-part NAME` to export one part in its own coordinates; `--ipt` and `--sldprt` require `--cad-part` whenever a design has multiple parts.
- **History policy:** default `--cad-history allow-fixed` preserves editable parameters, sketches, and features where supported, and falls back to numeric features/fixed surfaces in `--fcstd` or a checked fixed solid in `--ipt`/`--sldprt`/`--f3d` when every curved face is supported, recording losses in `transfers`. If a part has unsupported curved faces, `--ipt`, `--sldprt`, and `--f3d` stop the export with exit code 2 without writing slicer or CAD files (omit those flags and use `--step` or `--fcstd`). Pass `--cad-history strict` to fail before touching any file if editable history cannot be preserved.
- **Inspect JSON editability:** check `export.fcstd_history.editability` (`editable_history`, `editable_history_with_lost_sizes`, `numeric_features`, `numeric_and_fixed`, `fixed_solid`) and `export.cad[].editability` (`editable_history`, `editable_history_with_lost_sizes`, `checked_intermediate_solid`, `fixed_solid`), plus `transfers`. All checks run offline (`native_verified: false`).

To inspect or convert existing CAD, mesh, or drawing files, use `formats`, `inspect`, and `convert` (`--dry-run --json` checks the plan without writing geometry):

```sh
feruscad formats --json
feruscad inspect motor.step --json
feruscad convert motor.step --to glb --dry-run --json
```

See [convert.md](convert.md) for the full format matrix, browser vs. CLI limits, and common refusal fixes.

## Before you hand it over

- Add [model tests](language.md#tests-inside-a-model) for named sizes, dimensions, clearances, and expected refusals, and run `feruscad test ledge.fcad`
- Verify range bounds with `feruscad check ledge.fcad --ends` (or `--all-sizes` for proof-backed range checks)
- Compare reported sizes, volume, and hole counts against your own calculations from the request
- For several parts or a mount, review [`procedure coverage:` and the assembly answers](#check-how-parts-go-together) even on exit 0. Tell the user which insertions, tools and removals were checked and explain any gaps
- Resolve every warning with a print orientation, `supports:`, `brim:`, or a clear explanation to the user
- Give a part that carries a load its own `walls: 6` and `infill: 40`. The export writes them into the OrcaSlicer files. No check tells whether the part is strong enough
- Run `feruscad export ledge.fcad` after the final edit with the intended sizes. The first output line names the active printer (`printer.json` beside the model is picked up automatically)
- Two OrcaSlicer modes exist: `feruscad ready ledge.fcad` runs design checks, declared model tests, range ends, and OrcaSlicer inside **Docker** with built-in offline settings (`--no-slicer` skips Docker slicing, and never reports `READY`); `slice` runs a **local `orca-slicer`** binary using three user-supplied flattened JSON profiles (`--printer-profile`, `--filament-profile`, `--process-profile`; see `feruscad slice --help` and [command.md](command.md#slice-a-verified-design)). `optimize` runs standalone without OrcaSlicer or profiles for geometry, rough mass, and orientation search, and optionally accepts local `orca-slicer` profiles for sliced mass, cost, and print-time scoring
- Use `check-toolpath` to verify sliced G-code for closed bores, missing walls, fused gaps, and trapped support ([toolpath-check.md](toolpath-check.md))
- Open `out/ledge/pictures/overview.png` and verify every requested feature is present, on the right side, and clear
- Share `out/ledge/viewer.html` (inline if your interface supports HTML preview, or as a file to open in any desktop/mobile browser). [Viewer links](pictures.md#links-into-the-viewer) such as `viewer.html#view=front&cut=z:12` open at a specific view and cut
- Report which sizes you chose, which face sits on the bed, which file to open, what [no check can catch](limits.md#what-no-check-tells-you), and that fits remain unmeasured defaults until the user prints the `feruscad calibrate` plate, or a `fit coupon` at the size of the fit, and records measured values with `{ "value": ..., "source": "measured" }` ([printers.md](printers.md#where-each-value-comes-from))

## Search for a smaller design

Declare explicit input ranges and hard requirements (`least_width`, `clearance`, `most_overhang`), then run `feruscad optimize ledge.fcad --goal mass --orientations --evaluations 8 --json`. Read the winning candidate at `evaluations[best]` and use `replay` to re-verify it. Always check the objective basis, printer defaults, warnings, and `stop_reason` before adopting the result ([Optimize a design](command.md#optimize-a-design)).
