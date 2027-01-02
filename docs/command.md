# The command

This page covers every command. `feruscad check --help` lists the options of one command.

```sh
feruscad demo                                                       # create, check and export a finished example, then open its viewer
feruscad init --printer bambu-p1s                                   # write printer.json, and a starter model if the folder has none
feruscad list models/starter.fcad                                    # list its inputs with defaults, ranges and descriptions
feruscad check models/starter.fcad width=80mm                       # build the model and run its checks
feruscad check models/starter.fcad --file sizes.json                # read sizes from a file
feruscad check models/starter.fcad --ends                           # also test the ends of every input range
feruscad test blocks.fcad                                           # run the examples from the language guide
feruscad check models/starter.fcad --all-sizes --seconds 30         # check declared ranges within a shared time budget
feruscad export models/starter.fcad width=80mm --out out/starter    # run the checks, then write the files
feruscad export models/starter.fcad --only lid                      # export only one part for a reprint
feruscad plate bracket.3mf:clip spacer.3mf --out combined.3mf       # combine parts from several designs onto one print plate
feruscad slice models/starter.fcad --printer-profile machine.json \
  --filament-profile pla.json --process-profile fine.json           # estimate material and time with local OrcaSlicer
feruscad slice models/starter.fcad --settings-from prev.gcode.3mf \
  --set brim_type=outer_only --set initial_layer_speed=25 \
  --out starter.gcode.3mf                                           # with the settings of an earlier print, and two changes
feruscad check-toolpath plate.gcode --expect checks.json --support  # check sliced features and access to support
feruscad optimize models/starter.fcad --goal mass --orientations    # find a lighter verified design within a budget
feruscad ready models/starter.fcad                                   # all pre-print checks including OrcaSlicer, then write the files
feruscad export models/starter.fcad --step starter.step               # also a STEP file of the assembled object, for a CAD program
feruscad export models/starter.fcad --step starter.step --step-schema ap242 # the same as AP242
feruscad export models/starter.fcad --fcstd starter.FCStd             # also a FreeCAD document with editable sketches and features
feruscad export models/starter.fcad --history starter.json           # also the steps, sketches and faces as JSON
feruscad export models/starter.fcad --glb starter.glb                 # also a GLB file, for a web page, a phone or a renderer
feruscad export plate.fcad --dxf plate.dxf --svg plate.svg            # also flat drawings, for a laser cutter or a router
feruscad export models/starter.fcad --certificate starter.json        # also proofs of its gaps, for feruscad-check to verify
feruscad certify-motion request.json > proof.json                   # prove a JSON motion path or contact, as JSON for feruscad-check
feruscad export models/starter.fcad --viewer-only                    # only viewer.html and report.json, for a quick look
feruscad look models/starter.fcad --view front --cut y=0            # render a picture without running checks
feruscad calls Solid                                                # constructors and methods of Solid
feruscad explain open_path                                          # explain an error code, with an example
feruscad listing motor.step                                         # list the bodies, sizes, holes and shafts in a STEP file
feruscad formats                                                    # supported file conversions
feruscad inspect motor.step                                         # available and missing parts and their selection IDs
feruscad convert motor.step --to glb                                 # convert to a scene with placed copies and shared meshes
feruscad measure out/starter/parts/lid.stl                           # size, volume, thinnest wall and narrowest gap of a file
feruscad new cable-clip                                             # create cable-clip.fcad, a starter box with a lid
feruscad calibrate rod=4.98mm                                       # export the calibration plate that measures your printer
feruscad fit query --help                                           # which gap your own trials support, for one size and setup
feruscad fit coupon --kind pin-in-hole --size 4 --steps=0,0.05 --per-side # a labeled gauge to try gaps with
feruscad guide round edges                                          # search these docs for a task, a call or an error
feruscad fmt models/starter.fcad                                    # format in place
feruscad notices                                                    # third-party software in the program, with its licences
```

## Inspect and convert CAD files

```sh
feruscad formats --json
feruscad inspect motor.step --json
feruscad convert motor.step --to glb -o motor.glb --report motor.json
feruscad convert motor.step --select body-2 --to stl
feruscad convert motor.x_t -o motor.fcstd
feruscad convert plate.dxf --to svg --svg-look picture
feruscad convert paths.svg --unit in --to dxf --dry-run --json
```

Use `formats` to list the conversion pairs in this build. Use `inspect FILE` to
see what the reader found, including names, missing parts, units, available
targets and selection IDs. The reader can identify Inventor and SOLIDWORKS parts
and assemblies from their contents even without a file extension.
For Parasolid, IGES and FreeCAD,
the extension selects the reader if the contents show no known format.
All three commands accept `--json` for one JSON object on standard output, with `"ok"` set to `true` on success and `false` on refusal or error.

In the table, *solids* means F3D, F3Z, IPT, IAM, SLDPRT, SLDASM, STEP,
Parasolid (`.x_t` and `.x_b`), IGES (`.iges` and `.igs`) or FreeCAD (`.fcstd`).
*Meshes* means 3MF, GLB, STL or OBJ.

| Input | Output | What changes |
| --- | --- | --- |
| F3D, F3Z, IPT, IAM, SLDPRT, SLDASM or STEP | `--to ipt` | One fixed Inventor solid in world coordinates |
| Solids | `--to step` | AP242 solids with their placements. Check the report for curved faces written as facets |
| Solids | `--to xt` or `--to xb` | Parasolid text or neutral binary with names, colors, shared solids and placements. No licensed Parasolid program or SOLIDWORKS has opened the output |
| Solids | `--to iges` | IGES 5.3 with a separate solid for every copy. Face colors transfer. Names become ASCII |
| Solids | `--to fcstd` | A FreeCAD document with one fixed solid for every copy. It has no sketches, features or sizes to edit |
| Solids or meshes | `--to 3mf` | Core 3MF keeps names and shared meshes at their nominal placements in millimeters with Z up. Display colors transfer except from Fusion and FreeCAD |
| Solids or meshes | `--to glb` | GLB keeps names and rigid placements in meters with Y up. Plain colors transfer except from Fusion and FreeCAD |
| Solids or meshes | `--to obj` | One named object per placed solid. The coordinates use millimeters. There is no material library |
| Solids or meshes | `--to stl` | Binary STL combines placed triangles in one file. Read the coordinates as millimeters. STL has no unit, color, part name or assembly information |
| Text DXF | `--to svg` | Use `--svg-look cut` (the default) for thin lines or `--svg-look picture` for a page with margins and filled areas |
| SVG | `--to dxf` | Named groups become layers. Coordinates use the page corner as the origin. DXF uses millimeters with Y up |

By default `convert` writes beside the input with the target extension, which
is `.x_t` for `xt` and `.x_b` for `xb`. Use `-o OUT` to choose another path.
Without `--to`, the extension of `OUT` sets the format, in upper or lower case.
`--to` also accepts `stp`, `x_t`, `x_b` and `igs`. Give a different path when the
input and output formats are the same. Select one or more IDs after `--select`.
For example, `body-1` includes every copy and `body-1.2` includes only the
second copy. Mesh files use `mesh-1` and `mesh-1.2`. Drawings use IDs such as `layer-1`. An incomplete assembly
requires an explicit selection. Every selected item must be available. The
report lists all excluded items. Use `--allow-repairs` to accept STEP,
Parasolid or SOLIDWORKS boundary sewing or outline reversals recorded by
the reader.

The CLI caps any single file read from disk at 64 MiB. Across a multi-file assembly, the exchange library allows up to 512 MiB of combined input bytes, 512 MiB of encoded output bytes, and 4,000,000 triangles; unpacked stream reads for Inventor and SOLIDWORKS are capped at 128 MiB (with SOLIDWORKS refusing any single component list over 16 MiB). The browser converter enforces tighter caps of 25 MiB per input file, 128 MiB of unpacked streams, and 500,000 triangles.

### Parasolid, IGES and FreeCAD solids

```sh
feruscad inspect housing.x_b
feruscad convert housing.x_b --to step --report housing.json
feruscad convert bracket.igs --select body-1 --to fcstd
```

Conversion between solid formats keeps planes, cylinders, cones, spheres, tori and splines
wherever the target can hold them. Meshes cannot become exact solids. FerusCAD reads each
output back and compares the number of solids, volume and bounds with the source
before it writes the file. For STEP and Parasolid it also compares each placement.

- **Parasolid** files keep shared solids, so `body-1.2` selects the second copy.
  A sheet, wire or damaged body appears as a missing item. The reader
  accepts streams up to 32 MiB. It refuses files whose schema or header it does not know.
- **IGES** files need closed solids or trimmed surfaces that the reader can join. Each placed copy is
  its own item, such as `body-2`. A hidden or unreadable solid appears as a missing item.
  Curves, text and drawing entities are omitted.
- **FreeCAD** files supply the shapes that FreeCAD last saved. FerusCAD
  recomputes nothing, and sketches, features, sizes and colors do not transfer. A
  PartDesign body counts once, without its inner steps. The document does not tell
  the reader which solids a Part boolean, fillet or script uses. If it has such a result
  next to other solids, those are `unknown` and you select what you want.
  Links and shapes without a saved result are missing items. Save the document in FreeCAD
  after a recompute if a shape is out of date.

Parasolid and IGES output never uses facets. If a curved face does not fit, conversion
stops. STEP and FreeCAD output can use facets instead, which the report shows as
`step_facets` or `fcstd_facets`. An open or hidden item stops a conversion of the whole file.
Select the items that you want with `--select`.

The FreeCAD reader limits a document to 64 MiB and a B-Rep shape to a fixed number
of records. A large assembly can exceed this limit when FerusCAD reads its own FreeCAD output back.
Conversion then stops with `readback_failed`, and STEP is the better target.

### SOLIDWORKS parts and assemblies

```sh
feruscad inspect plate.sldprt --json
feruscad convert plate.sldprt --to step
feruscad inspect frame.sldasm
feruscad convert frame.sldasm --to glb --report frame.json
feruscad convert frame.sldasm --select body1@1/1/1 --to ipt -o plate.ipt
```

Put all referenced `.sldprt` and `.sldasm` files beside the top assembly,
including the parts of each subassembly. The CLI matches file names without
regard to ASCII letter case and ignores the directories in saved paths. Use regular
files only. Missing or ambiguous files and circular references stop import.
If a file contains a Git LFS pointer, the error names the component. Replace
the pointer with the actual file. The CLI caps each component file at 64 MiB and allows 128 MiB for all stored and
expanded component lists together, refusing any single component list over
16 MiB. Import uses a separate 128 MiB unpacked-stream limit (and 512 MiB across
all supplied files together).

FerusCAD reads the saved solids and uses rigid placements for components in
their default configuration. It converts meters to millimeters, flattens the
assembly and omits mates. Newer SOLIDWORKS partition schemas (beyond
`SCH_1300000_13006` and `*_32001_13006`), flexible components and virtual
components are refused. Hidden components import as visible. For IPT, replace
`body1@1/1/1` with one occurrence ID from `inspect`. The part keeps its
position in the assembly.

FerusCAD stops if it detects an assembly cut or another feature that changes
the geometry. If the saved indexes cannot confirm that the assembly has no
cuts, the report lists `solidworks_assembly_features_unchecked`. Check the
result against the original assembly before you use it.

Use `inspect --json` to see the read-only `solidworks_history` inventory of
available features, sketches, dimensions and equations. Conversion does not
rebuild this history. To write a SOLIDWORKS part from a FerusCAD design,
use `feruscad export --sldprt`. Assembly tests used synthetic files only.
**0 native SOLIDWORKS runs**.

### Fusion and Inventor solids

```sh
feruscad inspect bracket.f3z
feruscad convert bracket.f3z --select body-1.2 --to ipt --out copy.ipt
feruscad convert plate.f3d --to ipt --report plate.json
feruscad convert plate.f3d --to step
feruscad convert plate.step --to ipt --out imported.ipt
feruscad inspect plate.ipt --json
feruscad inspect stack.iam
feruscad convert stack.iam --to step
```

Inventor input uses saved solids from IPT parts and rigid placements from IAM
assemblies. Put all referenced IPT and IAM files beside the top assembly.
The CLI uses regular files only and ignores directories in saved paths.
Only IAM link schema 12 is supported. Missing files, cycles and invalid
placements stop import. So does an assembly that names or contains a
changed body, such as a cut part or a weld bead. Empty assembly geometry
records are allowed. Use `inspect --json` for the read-only part inventory
of parameters, sketches and features. The report lists incomplete or
unavailable inventories.
Assembly parameters, mates, appearance and the editable design history do
not transfer. IAM tests used synthetic files only. **0 native Inventor runs**.

IPT output holds **one fixed imported B-Rep solid** in its assembly position.
If there is more than one placement, use `inspect` and select one occurrence.
Use the ID from your file in place of `body-1.2`. The part has no editable
feature timeline. FerusCAD reads the output back. No native Autodesk
Inventor validation has been done. The IPT writer generates a new part
name and reports the original name.

The experimental IPT writer accepts one closed shell with planes, cylinders,
cones and trimmed tori. Its edges can be lines, circles or ellipses. It refuses
splines, complete untrimmed tori, open shells, sealed internal cavities and
unsupported curves. It does not substitute triangles.
The STEP input must have an exact boundary that matches the selected solid.

Fusion input uses active solids, including hidden copies, in the local
document or in F3D files embedded in an F3Z package. A missing member,
an unresolved placement or a design with no active solid stops conversion.
FerusCAD does not fetch cloud documents. Use `inspect --json` to read the
saved `fusion_history` inventory of parameters, formulas, planar and 3D
sketches, constraints, features, per-scope timelines, direct dependencies,
joints and articulation roots. If the dependency graph or history exceeds its
limits, the transfer log lists `fusion_dependencies_unavailable` or
`fusion_history_unavailable` while keeping the saved solids. Fusion conversion
omits the design history, display colors and materials and does not evaluate
formulas or replay features. The report lists inactive items and omitted mesh
bodies. If only meshes remain, conversion stops. Offline verification only.
**0 native Fusion runs**.

Run `inspect` to see which bodies are available. If a body has an open
shell, a sealed internal cavity (multiple shells), an unsupported curve
or an edge shared by more than two faces,
select a different body with `--select`. A whole assembly must be complete.
A conflicting local placement or an unknown geometry or placement warning stops import.

The Fusion reader limits archives to 4,096 entries and expanded
structural data to 128 MiB by default (capped at 256 MiB, with a
separate budget for embedded documents). STEP export reports
when it uses facets or fits a smooth patch. A smooth patch can differ
from the source by up to 0.025 mm.

### Mesh units, colors and names

STL and OBJ require `--unit um|mm|cm|m|in|ft` for inspection and conversion.
For example, `feruscad convert frame.obj --unit in --to 3mf` reads each
unit as 25.4 mm. All other solid and mesh formats supply their own units. For mesh output, solid surfaces
become triangles. 3MF and GLB retain shared definitions in a flat assembly.
OBJ and STL apply each placement to the triangle coordinates. GLB does
the same for non-rigid transforms. Only plain display colors transfer.
The converter omits slicer settings, textures and OBJ material libraries.
OBJ object records define parts. The report lists omitted group names
and vertex colors.
For a 3MF color gradient, it uses the first corner color of each triangle.
The report identifies gradients, transparency and material names that
cannot transfer. A transparent surface becomes opaque.
In a partly colored mesh, GLB and 3MF use light gray (`#C8C8C8`) for
unpainted faces. A 3MF mesh without colors stays unpainted.

Inspection identifies meshes that cannot form closed solids. If a mesh
is unavailable, hidden or skipped, select the available items explicitly.
The converter does no hole filling or voxel repair. It checks the written
triangle counts and placed bounds for each solid before it returns the file.
If rounding coordinates to 32 bits removes small triangles in STL or OBJ,
the report gives the original and final counts.

Selection uses the original STEP names and IDs. GLB and OBJ keep a name
for each copy, on one line of up to 60 bytes. A shared 3MF mesh uses the
first selected copy's name for all copies. Conversion trims this name,
limits it to 1,000 UTF-8 bytes and replaces control characters and invalid
XML characters with underscores. The report shows changed names, including
a body ID used in place of an empty GLB or OBJ label.
A text STL can supply a solid name. Binary STL stores no names.
The report lists changes once per selected item. Each placed solid is
checked separately. When touching solids share a mesh, each set of
triangles must form a closed shell in file order. Conversion keeps both
faces at the contact and does no Boolean union.

### DXF and SVG drawings

Drawings keep open paths and closed contours, including holes, arcs, circles
and ellipses. Open marks can share a layer with filled areas. Inspection shows
the original layer names. Conversion replaces spaces and unsupported characters
with underscores and shortens long names. If the result is already in use,
the writer assigns a unique name based on the layer ID. A hole layer suffix such as
`--HOLES` becomes `--holes`. Layers that differ only in case keep separate
IDs. The report gives the output name for each layer. In picture SVGs,
layers with larger fills are painted first so smaller details stay visible.
The reader joins DXF endpoints on the same layer
within 0.001 mm. The report identifies short strokes that are in the DXF
file but can disappear when the reader joins outlines.
DXF heights must agree within 0.001 mm. The report lists changes to colors,
line patterns and widths. Geometry on off or frozen layers can become visible.
Unreadable DXF display settings appear in the report and do not stop conversion.
SVG dashes and opacity settings do not carry over to DXF. A transparent
stroke can become visible.
Check the report for skipped text, styles, clipping, hidden shapes and
unsupported entities before using the paths.
For a drawing without physical scale, give `--unit um|mm|cm|m|in|ft` to
`inspect` or `convert`. This overrides any scale in a drawing. STEP uses
the units in the file.

### Conversion reports and output files

Use `--dry-run` to check a plan without writing geometry. Use `--report FILE`
to save the plan or the successful conversion report as JSON. The
`feruscad.exchange` version 1 report gives each property's origin, outcome
and reason; `--json` on standard output includes the same fields plus `"ok": true`
(or `"ok": false` on refusal). The reader checks layer names, bounds and total stroke length
before publication. It measures DXF strokes before joining endpoints.
It also checks the SVG path count per layer. An open path that returns to
a shared corner can become a closed path in SVG. Conversion
does no design verification, print compensation, splitting or bed layout.

The command protects the input and stages both files before replacing either.
Each rename is atomic. A failure of the last rename can leave the new report
beside the old geometry. Exit codes are 0 for success, 1 for a refused input
or conversion, 2 for a file or argument error and 3 for an internal failure.

## A finished example

`demo` writes [tube-clamp.fcad](../models/tube-clamp.fcad), a two-part tube clamp, into a new temporary folder or into `--to FOLDER`.
It checks and exports the model like any other, adds a STEP file, and opens `viewer.html` in the browser. It does not open the browser with
`--no-open` or `--json`, in a pipe, over SSH, in CI or on a machine without a display. You can run it again in the same folder. It never
replaces a `tube-clamp.fcad` that has been modified.

The JSON has `ok`, `folder`, `model`, `viewer`, `opened`, `out`, `files`, `step`, `pieces`, `counts`, `build_ms`, `verify_ms` and `problems`.
If a check fails, for example because a `printer.json` in the folder has a smaller bed, the output is the same as for `export`.

## A folder for a printer

`init [FOLDER]` writes `printer.json`. If the folder has no `.fcad` file it also writes `starter.fcad`, a box with a lid; `--printer-only`
skips this model. `FOLDER` defaults to the current directory and is created if it does not exist. `--printer` takes one of the printers
listed by `init --list`, and [printers.md](printers.md#start-from-a-known-printer) explains what a preset includes and what it leaves out.

`init` does not overwrite your files. It keeps an existing `printer.json`, unless `init` wrote that file and it is unmodified. In that case
`--printer` replaces it with the new preset.

The JSON has `ok`, `folder`, `printer`, `model`, `next` and `problems`. `state` of `printer` is `written`, `replaced` or `kept`, and `state` of
`model` is `written`, `kept` or `left_out`. `preset` is `null` when an existing profile was kept instead of the preset you named. `unmeasured` lists
required and supplied settings without measurements, and `next` lists suggested next commands. `init --list --json` has `presets`, each with
`preset`, `name`, `bed_mm`, `nozzle_mm`, `first_layer_mm`, `bed_source`, `nozzle_source`, `first_layer_source` and `note`.

## The printer

The command uses `printer.json` in the model's folder when present. Otherwise it uses the nearest one in a folder above, up to and including
the root of the Git repository, which is the first folder with a `.git`. Outside a repository it looks only in the model's folder.
`--printer FILE` overrides both with another profile.
The first line of the output names the active printer, as does `printer` in the JSON: `chosen` is `by_caller`, `beside_model`, `above_model` or `defaults`,
next to `file` and `name`. Each entry in `printer.values` gives its [source](printers.md#where-each-value-comes-from) in `from`. A bare number counts as an estimate. `--bed-margin 15` keeps 15 mm free along each edge of the bed, overriding the
[margin of the profile](printers.md#the-bed-margin-and-what-the-printer-can-do), and `bed_margin` in `printer` reports the margin in use. The first line also names the [blocked areas](printers.md#blocked-areas-of-the-bed) of the bed, and `printer.values` has them as `bed_exclude_areas_mm.0.min_x` and so on. A profile that exists but cannot be read is an error; the command never falls back to the defaults silently.

`calibrate` writes the [plate that measures a printer](printers.md#print-the-calibration-plate) into `out/calibration`, with the same checks,
JSON and exit codes as `export`. It takes `rod`, `--out`, `--anew`, `--seconds` and `--printer`. It ignores any `printer.json`, because its
purpose is to measure those values.

## Gaps from your own trials

`fit` has three commands, and [the page about fits](feedback.md#find-the-gap-for-a-fit) explains them step by step:

| Command | What it does | Exit code 1 |
| --- | --- | --- |
| `fit coupon` | Writes a gauge with engraved steps, its mates and `coupon.json` into `out/fit-coupon` | The coupon does not hold on this printer |
| `fit record` | Adds one print to `fit-log.jsonl`: how each mate went into its opening, and the setup | |
| `fit query` | Says which gap gave a fit for this kind, orientation, size and setup | The log supports no answer |

Anything wrong in a call or a file exits with 2 and changes no log. With `--json`, `fit coupon` prints `out`, `files`, `manifest_file`, `manifest`,
`printer_profile`, `profile_digest` and the `next` command. `fit record` prints `log`, `runs`, `id`, `trials` and `unrecorded`. `fit query` prints
`log`, `kind`, `orientation`, `nominal_mm`, `setup`, `chosen_gap`, `answers` and `other_setup`, and `ok` is `true` if any of the `answers` is supported. With both `--want` and
`--at-gap`, `chosen_gap` has the gap as it was given with a `verdict`, and `ok` is `true` only for `gives_desired_fit`. Each answer has its `status`,
the `want` or the `at_gap` that it is about, its `counts` of prints, and the trials behind it. A supported `want` has `draw`, with `mate_mm` and `opening_mm`.
It also gives the model call in `check` and a `direction` hint unless the positive clearance is below 0.000001 mm per side.
One without support has the coupon that would tell in `next`. Fits inside the trials are spelled as in the log, such as `PressRequired`.

`check` and `ready` point to these commands in a `note` if a fit takes its gap from the profile and nobody measured that gap, or if a `fit-log.jsonl` lies
beside the profile or in a folder above it. The JSON has it as `fit_note`, also for `export`. The note changes no count and no exit code.

## Sizes and variants

`list` shows each input, followed by the [rules between them](language.md#rules-between-inputs) that restrict which sizes can be combined.

`list --json` has `ok`, `file`, `about`, `inputs`, `rules` and `problems`. Each input has `name`, `doc`, `type`, `default`, `range` with both ends or
`null`, and `choices`. Each rule has its `text`, its `reason` or `null`, the names of the `inputs` that it reads, and its `span`. `inputs` and `rules` of
`check --json` and `export --json` are the same lists.

Sizes that break a rule are refused before anything is built, with the error `broken_rule` and exit code 1. In the JSON, `broken_rules` lists each
broken rule with the same fields as `rules`, plus `values` with the `name` and the `value` of every input it read. It is empty when no rule is broken.

`--file VALUES.json` reads sizes from a file, as in `{"sizes": {"width": "80mm", "holes": 3, "post": false}}`. The file is parsed as strictly as the
command line: an unknown name, a duplicate name, a missing or wrong unit and a value outside its range are errors, even if the command line
also sets that size. Values on the command line take precedence. The output names the file, and the JSON has it as `values_file`.

One file can hold several sets of sizes. `sizes` applies to all of them:

```json
{
  "sizes": {"wall": "2mm"},
  "variants": {
    "small": {"width": "60mm"},
    "large": {"width": "120mm"}
  }
}
```

`check` and `export` then process every variant, or only one with `--variant small`. The files of a variant go into a folder with its name, as in
`out/starter/small`. All variants are written together or not at all, so one refused variant blocks the others. `--ends` needs one
`--variant`. In the JSON, `variants` has the result of each variant in the same structure as a single model, with its name in `variant`,
next to `ok`, `file`, `values_file` and `problems`.

## Holes and bosses of a model

`check --features` adds a list for each part: its holes with diameter, depth, whether they are through holes, and any counterbore or
countersink, then slots, pockets, bosses and posts, and the thinnest wall between two faces with its position. Use it to compare the part
with the dimensions on a drawing. In the JSON, `features` has the same data as numbers, or `null` without the option. The `shape` of a pocket
or a post has `kind`, which is `regular` with `sides` and `across_mm`, `rectangle` with `width_mm` and `length_mm`, or `other` with `sides`
and the size of its bounding rectangle. `thinnest_wall` is `null` when no two faces are opposite each other. It is also `null` when the search
took more than 15 seconds, and `wall_problem` then says so, as `problem` does for the features. The list only reports what it finds and does
not judge it. `measure --features` does the same for a file, and includes rounds and chamfers.

## Which size breaks a model

When a step produces no shape and some sizes differ from their defaults, the command resets each of them to its default in turn and reports
which one makes the model work. In the JSON, `blame` has `cause`, which is `one_size`, `together`, `the_model` or `unknown`, `sizes` and `text`. It
is `null` when there is nothing to blame.

## The ends of the ranges

`check --ends` builds the model with each size at both ends of its range, or with each of its choices, while the other sizes stay as given. It
then combines ends. Testing every combination would take too many builds, so it covers all pairs of ends, with several pairs per build, within
40 builds or `--builds N`. The output says how many of the pairs and of all combinations were built. `--builds 0` changes only one size at a time.

- If an `ensure` or a `fault` of the model stops a build, that is a valid result and not a failure: `the model refuses it with crank=30mm: ..`. The
  model has rejected that combination of sizes. The sizes as given must pass
- Sizes that a rule between the inputs does not allow are not built: `ruled out by input rule with wall=10mm: require diameter > 2 * wall`. They
  count neither as built nor as passing, and the output has their number. An end that a rule excludes by itself is still tried in combination
  with other ends. If the rules exclude every end, the check fails, because nothing is known about the ends
- Everything else fails the check: a step that produces no shape, a requirement that fails or cannot be decided, and an exhausted limit
- When several ends fail in combination, the output names the smallest set that fails

### Warnings at the ends of the ranges

- A warning that occurs in several builds is reported once, with the sizes where it is farthest from its limit among all sizes that were built,
  including those between the ends. FerusCAD sets the inputs of that combination back to the sizes as given, one after the other, and names only
  those without which the warning changes
- When one length, angle or `Number` brings a warning by itself, FerusCAD halves the way to that end a few times to find where the warning
  begins: `starts around reach=2.04mm, clean at 1.96mm`. The model was built at both sizes, and the second one holds without this warning. The
  place is approximate, since between them nothing was built, or only sizes that fail or that the model refuses. A size that the type of the
  input or a rule does not allow is skipped, and a rounder one is tried instead
- When the sizes as given are clean and the warning is gone without the inputs that have a range, a hint says that the range can be made narrower
- The last line counts the warnings of the sizes as given apart from those that only the ends have: `ok, no warning with the sizes as given, 1 at the ends of ranges`,
  or `ok, with 1 warning, and 2 more at the ends of ranges`

The place and the inputs of a warning take more builds, up to 18 for each of the two questions, and at most about 10 seconds for each with a slow model.
These builds are at sizes between the ends, or at combinations of ends that the search did not build. They can show something that no other
build has. None of it changes the exit code, which depends only on the sizes as given and the ends that the search built:

- A size that fails gets a line such as `fails inside the ranges with reach=3.5mm: fails ..`, and the last line then says
  `ok, but it fails inside the ranges with reach=3.5mm, ..`. Change the model or the range so that every size in the range works
- A new warning gets a line such as `warns inside the ranges with reach=3.5mm: body-width:post: ..`, with the worst of these sizes. The last line
  counts it apart: `1 only inside the ranges`
- A refusal that the model itself gives for no end gets a line such as `the model refuses it inside the ranges with reach=3.5mm: ..`

### The ends of the ranges in the JSON

In the JSON, `ends` is `null` without the option or when the sizes as given do not pass. Otherwise it looks like this:

```text
{"all_ruled_out": false,
 "evidence": "sampled",
 "alone": [{"sizes": [{"name": "width", "value": "300mm"}], "result": "holds", "evidence": "sampled", "why": null, ..}],
 "together": {"builds": 14, "ruled_out": 3, "most_builds": 40, "combinations": 474, "pairs": 50, "pairs_tried": 48, "pairs_ruled_out": 2,
              "warned_again": 0, "sets": [..]},
 "warnings_as_given": 1,
 "warnings_at_ends": 0,
 "warnings": [{"id": "body-width:wall", "only_at_ends": false, "times": 3, "of": 9,
               "first": {"sizes": "as given", ..}, "onset": null,
               "worst": {"sizes": "wall=0.2mm", ..}, "worst_inputs": ["wall"], "worst_inputs_verified": true, "hint": null}],
 "warns_inside": [],
 "fails_inside": [],
 "refused_inside": []}
```

`result` is `holds`, `model_refuses`, `ruled_out` or `fails`, next to the same fields that a check has for its own build, from `problems` to `verify_ms`.
`why` has the reason in one line when a build does not hold.
The range summary's `evidence` is `sampled` when it has completed samples and `none` when it has no result from the ends.
A hold, model refusal, or established check failure gives a sample at those sizes. An inconclusive or interrupted build carries
`none`. The build's `problems` and individual report answers give the details. Even trying every corner leaves sizes between those corners untested.
`sets` has all sizes low, all high, and each combination that fails or produces a new warning in the search. `warned_again` counts the
combinations that only repeat a warning. `ruled_out` counts the combinations that were considered and that a rule excludes, and `pairs_ruled_out` the pairs
among them. `all_ruled_out` is true when no end could be built. `warnings_as_given` and `warnings_at_ends` are
the numbers of the last line: all warnings of the sizes as given, including those about the text of the model, and the warnings that only the ends have.

Each entry of `warnings` has `only_at_ends`, `times` (builds with it) and `of` (builds that produced a design), which both count the sizes as given
and the ends, and `first` and `worst` with the answers at exactly those sizes. `onset` is `null` or has `input`, `approximate`, the built sizes
`clean` and `warns`, and `steps`. `worst_inputs` names the inputs in `worst`. `worst_inputs_verified` is `true` only if a build without each of them
showed that the warning needs it. It is `false` if no builds were left, or if the sizes without one of them fail or are not allowed. `hint` has the
advice about the range, or `null`.

`fails_inside` lists the other builds that fail inside the ranges, between the ends or at a combination of ends that is not in `sets`, in the
same form as `alone`. `refused_inside` lists those that the model refuses for a reason that no end has. `warns_inside` lists the warnings that only such sizes have, each with its answer at the worst `sizes` that
were built. None of them changes `ok`, so read them too.

## Slice a verified design

```sh
feruscad slice models/starter.fcad --printer-profile machine.json \
  --filament-profile pla.json --process-profile fine.json --json
feruscad slice models/starter.fcad --settings-from prev.gcode.3mf \
  --set brim_type=outer_only --set initial_layer_speed=25 \
  --out starter.gcode.3mf --json
feruscad optimize models/starter.fcad --goal print-time --evaluations 4 \
  --slicer ./orca-slicer --printer-profile machine.json \
  --filament-profile pla.json --process-profile fine.json --seconds 120
```

The print settings come from three flattened OrcaSlicer JSON presets, or with
`--settings-from` from a 3MF file.

Each of the three presets needs a nonempty `name`, a `type`
and a `from`. Set `type` to `machine` for the printer, `filament` for the material and
`process` for the print settings. OrcaSlicer 2.5.4 accepts `User`, `user` and `system`
for `from`. Include the settings from any parent preset in the file. Omit `inherits` or
set it to `""`. One filament profile applies to every slot. It must give a positive
finite density in g/cm³, for example `"filament_density": ["1.24"]`. The `walls` and `infill`
of a part take precedence over the process profile, for that part alone.

### Settings from a 3MF file

`--settings-from FILE` takes the settings of a sliced `.gcode.3mf` or a saved OrcaSlicer
`.3mf` project, and nothing else from it. FerusCAD reads `Metadata/project_settings.config`
and gives each setting to the machine, process or filament preset that OrcaSlicer 2.6
keeps it in. OrcaSlicer also gets the settings that are not in its table of names, and the answer
lists them. What the file notes about its presets, such as their parents, stays behind.
A setting under the name of an earlier version, such as `wall_filament`, gets its present name, with the value that it has
under that name. The answer uses only present names.

A file may have several filaments. A design gets

- the filaments of `--filament`, by their numbers in the file: `--filament 2` for all slots, or
  `--filament 2,4` with one for each slot
- otherwise the only filament of the file
- otherwise the filament of the same number in each slot, if the file has as many as the design has slots
- otherwise the only filament that the sliced job in the file used

Without any of these `slice` refuses and lists the filaments. A filament keeps its
values for every nozzle type. Process settings that count filaments, such as
`flush_volumes_matrix` or `support_filament`, follow the filaments into their slots. The answer lists those
that name another slot then, and those that are left out because no slot has their filament.
FerusCAD refuses a file with more than 64 filaments, the most that OrcaSlicer can have, and one whose common filament settings
are too long to copy into each filament.

OrcaSlicer does not take every value that earlier versions wrote. It leaves out a percentage for
`outer_wall_speed`, `initial_layer_speed`, `internal_solid_infill_speed`, `top_surface_speed`, `support_interface_speed`,
`initial_layer_print_height` or `support_object_xy_distance`, and prints with its default. The answer lists such settings of the
process with the value in the file and what OrcaSlicer uses instead. `--set` refuses such a value.

Settings can start programs on your computer, such as with `post_process`. `slice` and `optimize`
refuse a 3MF file with such settings (`scripts_refused`, exit 2). Clear the setting with `--set post_process=`, or pass
`--allow-scripts` if you trust the file. The answer shows the programs, and the start of each
G-code text such as `machine_start_gcode`. FerusCAD knows the settings that hold programs or
G-code in OrcaSlicer 2.6, and judges a later setting by its name. Three profiles of your own start their
scripts without a flag, and the answer does not list them.

### Changes to single settings

`--set KEY=VALUE` changes one setting for this run. Repeat it for more. It works with a 3MF file and
with three profiles, and the files stay as they are.

- `KEY=VALUE` gives all entries of a list the same value. A speed of `["30", "30"]`
  for two nozzles becomes `["25", "25"]` with `--set initial_layer_speed=25`
- `KEY=["25","30"]` gives each entry its own value, and needs as many as the setting has
- `KEY=` clears a text, such as `--set post_process=`. A number or a switch cannot be empty

A setting changes in the preset that OrcaSlicer keeps it in, even if another profile has an entry of that name. One that OrcaSlicer 2.6
lacks changes in the profiles that have it.
The change counts for the slots of the design. With a 3MF file, a filament setting changes in every filament that
the design gets, numbers of filaments mean slots, and a list such as `flush_volumes_vector` needs the values of the slots alone.
An earlier name works too, and keeps its earlier meaning: `wall_filament=1` is any filament, so
it becomes `outer_wall_filament_id=0`. A key that neither the profiles nor OrcaSlicer have is refused, with the closest name that there is.
The answer lists each setting that changed, with both values.

### Keep the sliced file

`slice --out FILE` keeps the `.gcode.3mf` that OrcaSlicer wrote. The name ends in `.3mf`. It cannot be one of the input
files, and FerusCAD writes it only after the slice succeeded.

### Bed checks and local execution

FerusCAD uses `--printer` for verification and plate layout. The machine profile
must list the four corners of a rectangular bed with its lower left corner at
(0, 0). For the default 256 × 256 mm bed, use
`"printable_area": ["0x0", "256x0", "256x256", "0x256"]` or
`"printable_area": "0x0,256x0,256x256,0x256"`. List the corners in order around
the bed. FerusCAD refuses to start OrcaSlicer if the width or depth differs
from the printer bed.

Keep object labels on in the process preset (`"gcode_label_objects": "1"`).
FerusCAD rejects a preset that disables labels before it starts OrcaSlicer.
Each plate must report a positive mass. Its G-code must identify every packed part by name
and object number and show extrusion for that part. An incomplete slice gives
no estimate and cannot win an optimization. Firmwares
[do not agree on when E is relative](toolpath-check.md#when-e-is-relative), so set
`gcode_flavor` in the machine profile to `marlin2`, `klipper` or `reprapfirmware`
if the printer has one of these. With another flavor, only moves that extrude under
all three rules count.

`slice` verifies one build with the size and printer options of `check`. For a file of
variants select one with `--variant`. The command runs a local `orca-slicer` from PATH
or the program given by `--slicer PATH`. Use trusted profiles and an executable that
supports OrcaSlicer's statistics export, as in 2.5.4. The local process runs with your
permissions. The separate [ready check](#before-a-print) uses Docker and its own settings.
`--seconds` limits slicing in addition to the usual build and verification limits.
Ctrl-C and SIGTERM can stop the model build before the slicer starts.
On Unix a terminal hangup (SIGHUP) also stops the command. Signals that the
parent ignored stay ignored. For example, `nohup feruscad optimize ...` continues
after a terminal hangup.
FerusCAD sets the slicer's `TMPDIR`, `TEMP` and `TMP` to a folder inside the run directory.
On interruption or timeout, FerusCAD stops a running slicer. On Unix it stops the
whole slicer process group, even when the slicer exits on its own.
FerusCAD removes the run directory after each run. It retries for up to 1.5 seconds
while an AppImage unmounts. If removal still fails, FerusCAD reports the path
of the directory to remove. On interruption, look for this path on standard error.
A refused model returns 1. If
OrcaSlicer reports a refusal in `result.json`, the `slicer_refused` error includes its code and reason.
For refusals and other nonzero exits, `slice` and `optimize` show up to six nonempty lines from
the last 4 KiB of each output stream, each behind a `|`.
Profile, execution, interruption, timeout and incomplete output errors return 2.

### Slice output and JSON

The text estimate rounds measurements to six decimal places. JSON keeps full precision.
With `--json`, a successful answer has `ok`, `printer`, `report`, `slice` and `out`
(the saved `.gcode.3mf` path, or `null` without `--out`). `slice` contains totals for all
plates in `mass_grams`, `length_mm`, `time_seconds`, `supports_generated`, `support_mm3` and
`support_grams`. Missing optional measurements are `null`. Support enabled in a preset
alone says nothing about whether the slicer generated any. Material `cost` gives `amount`
and `currency` when both are known. Set `filament_cost` per kilogram and `currency` or
`filament_cost_currency` in the filament JSON, for example `"filament_cost": ["25"], "currency": "EUR"`.
Zero or negative profile prices count as unknown. Without a known price or unit,
`cost` is `null`, also when only some of the slots have a price or their currencies differ. Each entry in `warnings` has a `source` and `message`.
When OrcaSlicer replaces an unknown profile value, the warning shows the file,
setting, original value and replacement. Refusals also include these warnings.
`structured_warnings` is `checked` when FerusCAD read the warning list in `result.json`,
even if the list was empty. Some OrcaSlicer builds outside Linux omit the file.
Then `structured_warnings` is `unavailable` and only the process output and G-code
can supply warnings. The answer identifies the `slicer`, its `version` when reported, and the
name, path and SHA-256 of each of the three `profiles`. `sha256` is that of the file at `path`. When OrcaSlicer got
other settings than that file, from a 3MF file or after `--set`, `settings_sha256` is that of its JSON. In JSON, `slice` and `optimize`
show invalid UTF-8 in paths as `�`. The digest still identifies the exact file contents.

`slice.overrides` lists the changed settings with `key`, `profile`, `from` and `to`, and `filament` for one of a 3MF file.
Both values are those for the slots of the design.
With `--settings-from`, `slice.settings_from` has

- `filaments` with one for each slot, and `unused_filaments`, each with its `number`, `name` and `material`
- `reason` for the choice: `picked`, `only_one`, `only_one_used` or `same_count`
- `adapted` with the settings of the process that count filaments and changed, and those whose value OrcaSlicer does not take, each with `key`, `from`, `to` and `reason`. `to` is `null` for one that is left out
- `hooks` with every program and G-code text in full, each with `kind` (`program` or `gcode`), `profile`, `key`, `values` and the number of its `filament`
- `unknown_settings` with the keys that OrcaSlicer 2.6 does not have

Text from a file or the slicer appears with codes such as `\u{1b}` in place of characters that a terminal obeys or does not show.

## Check sliced toolpaths

```sh
feruscad check-toolpath plate.gcode --support
feruscad check-toolpath plate.gcode --expect checks.json --fallback-width 0.45 --json
```

Use the G-code you will send to the printer. Keep the slicer's comments.
Give [expectations](toolpath-check.md#expectations) for bores, wall lines,
gaps between labeled objects or support access. Use `--support` alone or
with `--expect` to check for trapped support. At least one check is required.
If the slicer gives no width, `--fallback-width` overrides `fallback_width_mm`
in the file. The default is 0.42 mm.

With `--json`, `ok` and `passed` are true only if both `findings` and
`uncheckable` are empty (exit 0). Either list with entries means exit 1.
`coverage` shows how much of the print the reader could reconstruct.
Bad arguments, unreadable files or invalid input give `ok: false` and
`problems` (exit 2).

## Optimize a design

```sh
feruscad optimize models/starter.fcad --goal mass --orientations --evaluations 64 --seconds 30
feruscad optimize models/starter.fcad width=80mm --goal cost --density 1.24 --price-per-kg 25 --json
```

The baseline uses the model's defaults and its print orientation. Positional `name=value` overrides
fix those values throughout the search. Numeric bounds come from the model's explicit inclusive
ranges. Boolean and enum inputs supply finite choices. Text and file inputs keep their starting
values. Use `--orientations` to include six cardinal orientations, or `--orientation y-up` to
evaluate only that orientation. A cardinal orientation replaces each part's general print turn.
Named bed faces remain mandatory and split pieces keep any individual print turns.

| Goal | Score without slicer profiles |
| --- | --- |
| `volume` | Total facet volume of the printed pieces, in mm³ |
| `mass` | Rough solid mass in grams, using `--density` in g/cm³ for all filament slots |
| `cost` | Rough solid mass times `--price-per-kg`, in the currency of that price |
| `height` | Height of the tallest piece, in mm |
| `print-time` | Height of the tallest piece as a proxy, in mm |

Each candidate goes through full verification. Every check must hold and the command accepts
no exceptions. Printer defaults are visible in the report. A named `--strength NAME` requirement
remains unsupported and blocks feasibility. With [slicer settings](#slice-a-verified-design),
each verified candidate is sliced within the remaining search time. The `mass` and
`print-time` goals use sliced grams and seconds. The `cost` score uses sliced kilograms
times a positive `--price-per-kg` or a positive `filament_cost` from the profile.
With a 3MF file it is the price of the filaments that `slice` takes for the design, and with different prices in its slots
the total of OrcaSlicer. The search refuses to start if neither supplies a positive price, if
only an unused filament of the file has one, or if the filaments
of the file have different prices and only the slots of the design could tell which ones it gets. Pick them with `--filament` then.
`price_per_kg` in JSON is `null` without one price for every filament. An explicit scoring price overrides
the profile price for ranking only. Volume and height remain geometric. Failed slicing
makes a candidate ineligible. Each successful evaluation includes its full `slice`
in JSON. Replay uses the original paths, so compare the digests if presets may have changed.

The search counts the baseline against `--evaluations` (default 64). The `--seconds` limit (default 30)
covers input checking and candidate evaluation. The report compares the baseline with the best
feasible design found and gives a command to reproduce it with the same source, file inputs and
printer profile. Exit code 1 means there was no feasible, scored candidate or the model was refused.

The `feruscad-optimization` JSON result has zero-based `baseline` and `best` indices into `evaluations`
(or `null`), exact overrides, objective basis and unit, all check verdicts, and `replay` as an argument
array. `stop_reason` is `exhausted` for a fully evaluated finite domain, `converged` when the grid and
local steps finish at their sampling resolution, `evaluation_limit` or `time_budget` for a cutoff, or
`no_feasible_found` when the planned search finishes without a feasible score. A cutoff can also
leave `best` empty. An enclosing SDK budget can also stop an SDK search with `interrupted`.

## All sizes at once

`check --all-sizes` (also `--ranges`) walks the product of the declared input domains.
It checks each integer, boolean and enum choice in combination with the other inputs.
It divides continuous ranges into boxes. It bounds supported conditions across each box and runs the full build
and verification at its corners and midpoint. File inputs use their declared defaults.

The command reports four kinds of regions:

| Region | What the evidence covers |
| --- | --- |
| Proven | Every assignment in a finite case passed the build and its checks |
| Sampled | Corner and midpoint checks passed across a continuous box |
| Failed | At least one concrete assignment failed, with its values and the diagnostics or requirement failures |
| Open | A budget, unsupported bound, or indeterminate check left the region unresolved |

A broken input rule, a failed local `require` or a failed `ensure` gives a counterexample with the exact inputs.
When a bound crosses a limit, the search tries the center before it spends more work on either side.
The search continues on both sides even if the center fails or the check cannot reach a verdict.
The report keeps the center result in the box that contains it, even if the build budget runs out.

A [condition in `build`](language.md#conditions-across-ranges) can use dimensions of the actual model.

```text
let base = part("base", box(width, depth: 10mm, height: 4mm, center: (0mm, 0mm, 2mm))?)?
require base.size().x <= printer.bed().x, "the base is too wide"
require base.volume() < 2000mm3
design(parts: [base], requirements: [fits_in(base, printer.bed())?])
```

The checker bounds boxes, upright cylinders and cones, spheres and straight extrusions of rectangles,
circles and polygons. It follows translations, turns about X, Y or Z, mirrors through the standard planes,
axis stretches and binary `join`, `common` and `cut`. A cut can prove an upper size limit even if it leaves
the minimum thickness unknown. Fillets, sweeps, arbitrary axes and model functions can leave a guard open.
A guard proof covers each size that reaches the condition. Other checks, including plate layout and printability,
still use samples. A printer bed comparison uses the full build dimensions before margins or a brim.

Return `design(...)` directly from `build` so the checker can trace `fits_in`, `volume_at_least` and
`volume_at_most`. If you return a variable that holds the design or use a conditional list of requirements,
the report marks each requirement it cannot trace as open.

The default budget is 256 builds, 4096 visited regions and six continuous splits along a path. `--builds N` sets the build budget.
`--seconds N` gives the whole search a shared time limit. Size assignments, sizes files, check exceptions and export-folder
options belong to the single-size and end checks. Use those checks for feature lists and certificates too.

With `--json`, `ranges` holds `all_proven`, `builds`, and the `proven`, `sampled`, `failed` and `open` lists.
Each entry has `region`, `samples` (successful concrete checks), `evidence` and `guards`.
Proven regions have `exhaustive` evidence. Sampled regions have `sampled` evidence.
Open and failed regions always have `none`, even when some samples passed.
Each guard has a source line, condition, verdict, evidence and reason. A `proven` or `refuted` condition has
`proof` evidence. An `open` condition has `none` and a reason. For example, a sampled region can have
a proven volume limit. A refuted interval alone cannot produce a failed region.
Integer bounds and quantities are exact input strings. Continuous bounds are inclusive above and use `includes_low` below.
Failed entries include `counterexamples`, and open entries give a `reason`. Concrete checks that could not reach a verdict are
recorded under `undecided`. `ranges` is null when compilation fails.

Exit code 0 means every region is proven or sampled. Exit code 1 means a region failed or is open.
`all_proven` is true only when every region is proven.

## What a check answers

Both commands list every part with its size, position and volume. For a split part they also list each piece and pin, with its size and plate, in
print orientation. In the JSON, `pieces` lists everything that prints.

Each printed part shows its **rough solid mass** after its volume. The `printed parts` line totals both values for printed parts only.
Reference parts show their volume but contribute nothing to either total.

```text
printed parts: solid volume 33.8cm3, rough solid mass 41.9g (100% solid, PLA 1.24g/cm3 assumed). It is no sliced print mass, ..
```

This is the mass of the shapes at 100% infill. The mass of a real print depends on walls, infill, supports and a brim, so take that
number from `slice` or from `ready`. The density comes from the plastic in the name of the filament, such as PETG in `"White PETG"`: PLA, PETG,
PCTG, ABS, ASA, HIPS, TPU, PC, PA or nylon, PP and PVA. If a part has no filament, or its name contains no known plastic, the command uses PLA and
the line says `assumed`. Fiber, wood or metal content in a filament is not counted. To enforce a limit, use
`mass_at_most(part, limit, density)?` with your own density. In the JSON, only printed entries in `parts` have `rough_solid_mass_g`.
The printed total `solid` has `volume_mm3`, `rough_solid_mass_g`, `plastics`, `is_assumed` and `meaning`, or is `null` without a design.

A line that begins with `warns` flags something to look at before the print. The last line can say `ok, with 2 warnings, ..`, or
with `--ends` also `ok, no warning with the sizes as given, 1 at the ends of ranges, ..`, and still exit 0. JSON marks warnings with `is_warning`. The
`report.counts` fields are `holds`, `warnings` (holds with a warning), `skipped`, `excepted` and `open`. Each answer counts once.

Every answer in `check`, `check --json` and exported `report.json` version 2 names its evidence. In JSON, `evidence` is one of
`proof` for an analytic or certified result, `exhaustive` for every discrete case, `bounded` for a conservative bound, `sampled`
for finite probes or `none` for inconclusive, unsupported or skipped checks. A `holds` verdict is about the check's stated model
and tolerances. A sampled hold applies to the sampled evidence. An explicit waiver appears as `skipped`, with `none` evidence.
For clearance with play, `play_evidence` also gives the gap, displacement and pose data for that verdict.
For a part that something stops, `stop_depth` has the `part` that reaches the farthest into the way and `at_least_mm`, the
[depth of that contact](motion.md#whether-one-part-is-free).
The answer of a fit has `designed` with its `relation`, which is `clearance`, `line_to_line` or `interference`, and the asked gap as
`per_side_mm` and `total_mm`. This is the geometry only, and [no claim about how the parts feel](feedback.md#line-to-line-fits-with-no-gap).
The notes flag printer defaults that have not been measured.

The answer of a tolerance stack also has `tolerance_stack`, both in the JSON and in `report.json`, with the proven range, the contribution of
each tolerance and the combination that fails. [Tolerances](tolerance.md#in-reportjson) lists its fields.

An open answer blocks the export: change the model. Where the report says `not_supported`, FerusCAD cannot decide that
check yet, and `--except ID` continues without it, as in `--except clearance:lid+box`. An ID that matches no requirement is an error.
With `--only`, an ID about the plates of parts that are left out does nothing, and a note says so.

## A picture without a browser

`look` builds a model and renders it as one PNG. It runs no checks, so it also renders a design that `check` refuses, which helps to find the cause.
The picture shows printed parts and reference parts. References use their chosen color or a metal finish, as in the overview.
Use `--hide` with the name of either kind of part.
Sizes, `--file`, `--variant`, `--printer` and `--seconds` work as in `check`.

| Option | What it does |
| --- | --- |
| `--view NAME` | `front`, `back`, `left`, `right`, `top`, `bottom`, `iso` or `sheet`. A `sheet` is the default and has six views |
| `--cut AXIS=MM` | Cuts all parts open, as in `z=12`, `Z=12MM` or `x=-3.5`. The half nearer to the viewer is removed, and the cut faces are hatched |
| `--explode RATIO` | Moves the parts apart: 0 leaves them in place, and 1 is the maximum distance |
| `--hide PART` | Hides a part. Repeat it for each part. The others keep their positions and colors |
| `--out FILE.png` | The output path. The default is `out/NAME-look.png`. An existing file is replaced |

If the build or render fails, `look` tries to remove any stale PNG at the output path. It leaves symbolic links, directories,
read-only files and files without a PNG signature alone.

The cut applies to the parts as displayed, so with `--explode` it uses their moved positions. A view direction that lies in the cut
plane, such as `--view front --cut z=5`, shows the height of the remaining half but not the cut face, and `notes` says so.

The JSON has `ok`, `file`, `printer`, `picture` with the path, `width`, `height`, `view`, `cut` with `axis` and `at_mm` or `null`,
`explode`, `parts`, `hidden`, `notes`, `problems` and `log`. Each part has `name`, and `low_mm` and `high_mm` as displayed.
Reference parts also have `"role": "reference"`. `notes` has the problems listed in the heading of the picture.
An unknown part, a cut that misses, and hiding every part exit with 2.
A model with no drawable geometry exits with 1. If building the model produces no design, the command exits with 1 and prints the output of `check`.

## Exit codes and JSON

All commands accept `--json` and then print one object on one line, even for invalid arguments. That object has `ok` and `problems`. The
exit codes are the same with and without it:

| Code | Meaning |
| --- | --- |
| 0 | success |
| 1 | the model, its sizes, its design or strict CAD history are refused, or a toolpath check failed or could not finish |
| 2 | an argument is wrong, a name is unknown, a file cannot be read or written, or CAD export cannot encode the geometry (for example unsupported curved faces on `--ipt`/`--sldprt`/`--f3d`) |
| 3 | internal error in feruscad |

Exit code 3 is a bug in feruscad and says nothing about the model. The output starts with `error[internal]`, and gives the location in the
feruscad source and any files that were written before the failure. In the JSON, `crashed` is `true`, `files` are the files the command
was processing, and `place`, `problems` and `written` have the rest. You can export again into a folder where an export failed like this, as you
can after an export that was killed.

## Run the tests in a model

```sh
feruscad test blocks.fcad
feruscad test blocks.fcad --filter wide --printer printer.json --seconds 30 --json
```

`test` checks one model file and runs its [declared tests](language.md#tests-inside-a-model) in source order. `--filter` selects
names containing the given text, with the same case. The printer is chosen as for `check`. The command writes no export files.

Every selected case has one budget from reading its inputs through its final assertions. The default is 120 seconds per case.
Set `--seconds` to a whole number from 1 to 3600. Unclear, unsupported and budget-ended cases are reported as `not_clear`.

The command exits 0 when every selected case passes, 1 when a case fails or is unclear, and 2 for an invalid model or command,
unreadable model or printer file, or empty selection. With `--json`, `counts` contains `pass`, `fail` and `not_clear`.
Each entry in `tests` gives the name, description, line, expectation, status and findings. Source errors are in `problems`.

## The time of a build

A build may take 120 s, and its checks another 120 s. `--seconds N` of `check`, `export`, `ready` and `look` changes both limits, up to 3600. The
memory and step limits do not change.

## The files of an export

`--step FILE` writes the [CAD assembly](step.md#write-one) at its modeled dimensions. First-layer relief applies to
the STL and 3MF files, including the plates. STEP keeps the original outline through the first layer.

The files go to `out/` plus the name of the model, or to `--out FOLDER`. `check` reports when files there are stale, meaning that they come from
another design, such as the model before its last change. It also names files that were modified by hand. With `--json`, `state` in `files_there` is
`nothing`, `of_this_design`, `some_parts` after an export with `--only`, `stale`, `incomplete` when files are missing, `changed`, or `unknown` when it cannot be
determined, with `reason` and `hint`. The lists `stale`, `missing` and `changed` name the files, and `omitted_parts` the parts that an export left out. A second export keeps each part at its index in the files, because OrcaSlicer projects
refer to parts by index. A part also stays in its position while it has room there. A line that begins with `moved` names each part that does
not, with the old and the new position and the reason. `--layout repack` [packs all parts again](printers.md#lay-the-plates-out-again) and still keeps
the index of each part, with `layout` and `moved` in `export` of the JSON, where each part has its `reason`. `--layout regenerate`, or `--anew` for short, creates a new layout from
scratch and removes the files of deleted parts.

An export never replaces a file that was modified by hand; it is refused instead. This can happen even if `check` only reported the files as
stale, because `check` does not know about files that no export has recorded. There are two exceptions: a modified picture is kept, and
`--layout repack` carries over the settings of a modified project and saves your version as a copy next to the new one. What the model asks for,
such as `walls` or a brim, takes precedence over those settings.

Lines that begin with `left` name files of an earlier export that are still there, and `left` in `export` of the JSON lists them too. `repack`
removes the files of plates that are no longer needed, and `regenerate` removes all files that are no longer produced, but neither removes a
modified file. Such a file has the parts in their old positions, so do not use it together with the new ones. After `--layout regenerate` or
`--anew` its part numbers do not match either.

`--only PART` exports only that printed part for the slicer, for example to print it again after a change. Repeat it for several parts; a name
that is there twice counts once. The name of a split part selects all of its pieces, and the name of a piece selects that piece alone.
If the names cover every printed part, it is a full export like any other, with the layout, the part order and the reference parts.
With `--dxf` or `--svg`, `--only` picks the part to draw and nothing else, so the slicer files have all parts.

- The `.3mf` and `.stl` files, `parts.json`, the pictures and `viewer.html` have only the chosen parts, and no reference parts
- All checks of the design still run on all parts, such as overlaps, clearances, motions and the assembly order, so a broken assembly is not
  exported. Plates and bed checks cover only the chosen parts
- The output names the parts that were exported and left out. They are also in `export.exported_parts` and `export.omitted_parts` of the JSON
  and in `omitted_parts` of `report.json`
- An unknown name or a reference part exits with 2 and lists the printed parts. A part that fails to build exits with 1 and its report
- The chosen parts get a new layout, and keep the slicer settings that `--layout repack` carried over for them. `part-order.json` stays as it
  was, so the next full export puts every part back in its place, with its settings. With `--anew`, the folder forgets the order and the
  slicer settings of all parts, also of those that are left out
- If you change a chosen part in the OrcaSlicer project, the next full export with `--layout repack` carries its settings over, also for a part
  that no full export had before
- Files of the other parts from an earlier export stay, and they can be older than the design. If you want only the files of the chosen parts, use
  `--out` with another folder. `--anew` removes the other files as well, but then the order and the slicer settings of all parts are
  lost. An OrcaSlicer project that refers to the files of a full export needs the partial one in another folder, because a partial export has
  other part numbers, and a note says so
- Until the next full export, `check` says that the folder has only some of the parts, and names the others

Without a drawing, `--only` cannot be combined with `--viewer-only`, `--layout preserve`, `--layout repack`, `--step`, `--fcstd`, `--ipt`,
`--sldprt`, `--f3d`, `--history`, `--glb` or `--certificate`, which are about the whole design. Use `--cad-part` for a CAD file of one part.

`--viewer-only` runs the usual checks and then writes only `viewer.html` and `report.json`, without slicer files or
pictures. It ignores earlier part positions, and it cannot be combined with `--layout`, `--anew`, `--only`, `--step`, `--fcstd`,
`--ipt`, `--sldprt`, `--f3d`, `--cad-part`, `--cad-history`, `--history`, `--glb`, `--dxf`, `--svg`
or `--certificate`. `is_preview` in `report.json`
is then true, and `check` reports older files in the folder as stale until the next export, or as changed if they were modified by hand. See
[motion.md](motion.md#a-quick-look).

## The finished object for other programs

`--step FILE.step` writes the assembled object for a CAD program: every part in its assembled position, as a closed solid with its name and color.
[step.md](step.md#what-is-exact-and-what-is-not) says which faces are exact. The file is AP214, which older programs can read too.
`--step-schema ap242` writes AP242 instead, for programs or customers that require it. Both have the same solids, surfaces, placements,
names and colors. AP242 adds no tolerances or notes to them. `listing`, `measure` and models read either one.
AP242 keeps full edges on parts with enclosed hollows. If the file has such a part and still exceeds 45 MB after the other parts
compact, the command reports `file_too_large`.

`--history FILE.json` writes the construction steps of each part, with their sizes, sketches and faces. It also records what is unknown, such as the
steps of an imported solid. [history.md](history.md) describes the format. With `--json`, `export.history` has `bodies`, `steps` and `faces_without_a_step`.

If the design reads a STEP file with a body that FerusCAD cannot read, `--step`, `--fcstd`, `--ipt`, `--sldprt`, `--f3d` and `--history` warn that their files are incomplete, and
`export.bought` has the names and reasons.

`--glb FILE.glb` writes the assembled object as binary glTF 2.0, for a web page, a phone or a renderer. It has every part in its assembled position
with its name and filament color, including the [reference parts](reference-parts.md). One export can combine `--step`, `--fcstd`, `--ipt`, `--sldprt`, `--f3d`, `--history`, `--glb`, `--dxf`, `--svg` and `--certificate`.
They all use one build, so choose a `--variant` if there are several. The folders for these files must exist. Give each file a
separate path. The command follows links, and refuses the export if any path leads to another one, to a file that this export or an earlier
one wrote into the output folder, or to an input of the design: the model, its sizes, its printer or a file that it reads. The
files of the output folder itself may be links to each other. If the command cannot prepare one of the files, it writes none of them and
leaves the old ones in place. The output folder stays locked until the command finishes writing the sidecar files.

A GLB file uses meters with y up, as the format requires, and the front of the model faces the viewer. It is meant for display: the shapes are
triangles, and [files.md](files.md#a-glb-file-for-a-page-or-a-phone) describes its contents.

In the JSON, `step` in `export` has `file`, `bodies`, `faces`, `exact_curves`, `faceted_curves`, `lists_only_corners` and `schema`, which is
`AP214` or `AP242`. `glb` in `export` has `file`, `parts`, `shapes`, `triangles` and `colors`, or is `null` without the option.

## Editable FreeCAD documents and CAD parts

Use `--fcstd FILE.FCStd` for a [FreeCAD document](freecad.md), `--ipt FILE.ipt` for an Autodesk Inventor part,
`--sldprt FILE.sldprt` for a SOLIDWORKS part and
`--f3d FILE.f3d` for an Autodesk Fusion archive. File extensions can use upper or lower case.

```sh
feruscad export crates/project/tests/fixtures/plate.fcad width=72mm --cad-history strict \
  --ipt plate.ipt --sldprt plate.sldprt --f3d plate.f3d --fcstd plate.FCStd
feruscad export plate.fcad --file sizes.json --variant wide --sldprt wide.sldprt --cad-history strict --json
feruscad export models/starter.fcad --cad-part base --ipt base.ipt --cad-history allow-fixed
feruscad export models/ladder/marble-track.fcad --cad-part pin --fcstd pin.FCStd --cad-history strict
```

FreeCAD and Fusion get the full design by default. Use `--cad-part PART` to write only that part in its
own coordinates to all requested CAD files. For a design with several parts, Inventor and SOLIDWORKS
require this selection. If a selection is missing or unknown, the command lists the available
parts and stops. The print files still include the full design. Use `--cad-part` and `--cad-history`
with at least one of the four CAD options.

The command rebuilds the history with the selected sizes and checks that the rebuilt solid matches the
verified part in bounds, volume, center of mass and symmetric difference. Omitted filaments, print turns,
assembly placements, mates and verification requirements do not prevent editable single-part history; they
are recorded in `transfers`. The history includes only the inputs and equations that the selected solid uses.
For example, you can export the pin in `models/ladder/marble-track.fcad` to Inventor or Fusion even though
the writers cannot keep the track sweeps editable. A box or cylinder with a constant zero base offset uses
the XY plane. This includes `height / 2 - height / 2`. If `half = width / 2`, the sketch coordinate
`half - width / 2` also stays at zero. An input with a zero default and a coordinate such as
`thick - 10mm` at 10 mm keep their dependencies.

A free extruded tool can become a pad or a finite pocket. Strict export to all four formats refuses
an intersection (`common`) or a tool that needs its own sequence of features. The shared model
retains those steps for edits and rebuilds.

With `--cad-history strict`, export stops before it replaces any file if the selected shape lacks a step
or equation, if a missing step could affect any part, if the rebuilt solid differs, or if the writer cannot
keep the construction editable. Strict CAD history refusals report `cad_history_refused` and exit with code 1
(while unreadable files, bad options or non-strict export failures exit with code 2).

### FreeCAD

The default, `--cad-history allow-fixed`, first tries to keep the full construction history.
FreeCAD gets shared sizes in `Parameters` and expressions on sketch constraints, placements and
features. A part with constant dimensions needs no variable set. If any part in the document
cannot keep its history, the command writes the verified bodies with numeric features or fixed
surfaces. This keeps separate body names, body colors and reference parts. Individual face colors
can be lost. Strict mode refuses this fallback. For the whole design, mates and part options that
leave the placement unknown also require the fallback. With `--cad-part`, assembly mates and
placements are outside the selected definition.

With `--json`, `export.fcstd` reports the bodies, features, constraints and fixed surfaces.
`export.fcstd_history` gives the transfers and the editability of the document. The values are
`editable_history`, `editable_history_with_lost_sizes`, `numeric_features`, `numeric_and_fixed` and
`fixed_solid`. Only the first two keep the model's equations. With the second, some named sizes are only
numbers in the steps, and the transfers name them. Strict mode refuses it. The offline check reads the
saved objects and bindings. FreeCAD must recompute the editable solids when it opens the document.
`native_verified` is false.

### Inventor, SOLIDWORKS and Fusion

The default, `--cad-history allow-fixed`, lets a writer keep a checked fixed base and editable later steps.
If the command cannot capture the complete shape, the rebuild differs, or the history writer fails, it
falls back to the checked fixed-solid route for the verified part and records why in `transfers`. None of
the three writers substitutes flat facets for curved surfaces; if a part has curved faces that a format
cannot represent exactly, or if the fixed-solid export fails, the export stops before replacing any file.

A part with several bodies (`part_of_bodies`) exports as a fixed solid without separate body names or
filament colors; touching bodies merge into one solid. `--cad-history strict` refuses it; `allow-fixed`
reports lost names, colors and any merge in `transfers`. Use `--step` or `--fcstd` to keep separate bodies
and colors. `--ipt` and `--sldprt` require one connected solid; omit them for a part with separate pieces.

The plate example above keeps the width, through hole and 4 mm blind cut editable in all four
formats. For a blind cut on the top of bounded stock, Inventor can start at the maximum height
and calculate the travel from the stock height and cut depth. Check the `bounded_top_cut`
transfer and keep edits within the stated bound. A box cavity can use a pocket from the top in
Inventor and Fusion when the tool is as tall as the stock and its base stays strictly inside it.
Inventor does not keep a raised lid and a separate offset tongue editable. SOLIDWORKS requires a
rectangular first boss with one corner at the origin. This excludes centered boxes and circular stock.

### Steps that Fusion keeps editable

Besides the steps above, Fusion keeps these editable:

- counterbores and countersinks, as a second cut around the drill
- drills and through pockets. A drill stays a native Hole when no size can bring the part below the ground. A
  through pocket becomes one only if it is also round and starts on the end of a single extrusion. All others,
  such as square pockets, are extruded cuts that pass every joined pad
- pads, pockets and prism tools on offset, upright and tilted planes
- translations and rotations. One that follows a parameter moves or turns the sketches before it. The
  `translation_in_sketch_positions` and `rotation_in_sketch_positions` transfers report this. A rotation around
  the normal of the sketch works for every outline. One that tilts the sketch works for round bodies, and for
  rectangles with sides along the axis of the rotation. Such a step takes only the places that it needs from the
  sketch. The `sketch_relation_not_kept` transfer names each relation that they do not follow from
- offsets that are 0 now. An edit can move them to both sides
- rounded rectangles, paths of lines and arcs, slots and regular polygons, also as holes of a sketch
- cones, spheres and `revolve`, as the first body or as a tool, also on a construction plane. A `revolve` by
  less than a full turn is cut out of the full one
- balls and upright cylinders that are cut or joined on a ring, with their count and angle
- straight external, internal and planetary gears. Teeth, module, pressure angle, backlash, clearance and profile
  shift stay editable. The file is within 0.03 mm of the source. An edit cannot change whether the feet of the
  teeth are undercut, so export the part again for that
- `threaded_rod` and `thread_cutter`, with diameter, pitch, length, clearance, `crest`, `root` and `depth`.
  The file is within 0.03 mm of the source. Autodesk Fusion 2707.1.38 rebuilt right-handed and left-handed rods and a
  right-handed hole after edits of diameter, pitch, length and clearance, and kept the direction of the thread
- the worm of `worm_gears` with one thread, also with shafts that are joined to it and with cuts. Module, pressure angle,
  root clearance, diameter, length, bore, backlash, and the teeth and thickness of the wheel stay editable, and the worm
  stays in mesh. The file is within 0.03 mm of the source. Autodesk Fusion 2707.1.38 rebuilt worms after edits of each
  of these sizes within 0.01 mm of a fresh build, also after save and reopen. Fusion does not refuse sizes that undercut
  the teeth of the wheel, which the `undercut_not_refused` transfer reports, so build the drive again after such an edit.
  It also takes a bore that is too wide for the worm. A `worm_limits` transfer gives the widest one that the source takes
- a `loft` with straight walls between parallel sections, see [Lofts in Fusion](#lofts-in-fusion)
- `join`, `cut` and `common` with a prism, a cone, a sphere, a `revolve`, a loft or a construction chain as the tool
- `min`, `max`, `sqrt`, `sin`, `cos` and `tan` in the formulas
- round rods between places that move at one level, such as links between balls on a path

Fusion keeps old sizes without an error when an edit makes a formula divide by 0, so strict mode needs a proof that
this cannot happen. If a model divides by the distance between two points that both move, state how far apart they
stay, next to the division. The model then refuses sizes that break the limit. Fusion itself does not
check it, so the `source_limits` transfers name each limit that the equations rely on:

```text
fn rod(from: Point3, to: Point3) -> Result<Solid> {
    let long = from.distance_to(to)
    require long >= 1mm, "the balls stay apart"
    let way = (to - from) * (1 / (long / 1mm))
    cylinder_along(radius: 1mm, from: from + way * 3, to: to - way * 3)
}
```

Fusion has its own meaning for names such as `floor`, `sin`, `mm` or `foot`. A parameter with such a name has the
ending `_value` in the file, so edit `floor_value` there. The `renamed_reserved_parameter` transfer gives both names.

### Fusion limits and the export report

Fusion strict mode refuses:

- other outlines that tilt with a parameter, and a plane or an axis whose direction follows a parameter. A
  cylinder between two places is fine if both stay at one level, or if parameters only move it or change its length
- a formula that divides by something that nothing in the model keeps away from 0
- a cone, sphere or `revolve` whose axis parameters tilt so that no plane through it keeps its direction
- a `revolve` whose angle follows a parameter and is 180° or 360° now, or that a parameter also tilts
- a drill or through pocket that enters the body at an angle, and a countersink that reaches the floor of its hole
- profile offsets, ellipses and splines
- the wheel of a worm, and a worm with more than one thread or with a number of threads that follows a parameter
- helical and herringbone gears, and planets whose feet are hollowed to give way
- linear and grid patterns, and rings of other tools or of whole bodies
- springs, sweeps, shells and other lofts
- parts with several bodies, and assemblies

With `--json`, each entry in `export.cad` gives the `path`, `format`, `part`, `editability` and `transfers`.
The transfers explain which steps and sizes you can change and what was lost.
`editable_history` means editable construction, `editable_history_with_lost_sizes` means the same with
named sizes that are only numbers in the steps, `checked_intermediate_solid` means a fixed base with
editable steps, and `fixed_solid` means only the final shape. All checks are offline.
`native_verified` is false, as an export never starts Inventor, SOLIDWORKS or Fusion.

### Lofts in Fusion

Fusion keeps a `loft` editable if its sections are parallel and each is one loop of straight sides, with as many sides
as the others. Two circles on one axis work too. Levels and corners follow their parameters. The file has one Loft
feature for each two neighboring sections, so the walls stay straight between them.

A loft can have 64 sections, 512 sides in each and 2048 sides in all. If parameters move corners, it can have 256 sides in
each and 1536 in all.

In Fusion 2707.1.38, five sample files with up to 6 sections and 36 corners kept the same corners joined after each edit,
and after save and reopen. No sample changed how far a section turns, so check a twisted loft after such an edit.

Strict mode refuses smooth lofts, and lofts between planes that are not parallel, sections with holes or curved sides,
other numbers of sides or more than two circles.

### Sizes that a loft loses

The sections of a `loft` only keep the present values of these sizes, so they do not follow an edit correctly. This is
about lengths, angles and other measured values, not about whole numbers:

- sizes in `asin`, `acos`, `atan`, `atan2`, `angle_to`, `exp`, `ln`, `pow` or `round`
- sizes without an input in `floor` or `ceil`
- sizes in a comparison that has the same result for all values of the inputs, as in `if depth > limit { 15deg } else { 10deg }`
- measured sizes that set how many corners or sections a loop makes, as in `floor(width / pitch)`
- sizes in a long formula without an input

The transfers name the sizes, and strict mode refuses the loft in every format. By default the file keeps its steps and
all other sizes editable, and its editability is `editable_history_with_lost_sizes`. A name for the result, as in
`let half = asin(depth / reach)`, stays editable itself. If an `input` is in a call of the first entry, no file keeps the
loft as an editable step.

A whole number without an input, such as `let teeth = 8`, is a fixed number in every CAD file, for lofts as for all other
solids. No transfer names it, and strict mode accepts it, also in `360deg / teeth * n` or `if teeth > limit`.

A condition or a count without an input can also pick between whole solids, as in
`if depth > limit { tower(..)? } else { slab(..)? }`. Every file then keeps the solid that the present sizes pick, for lofts as
for all other solids, and strict mode accepts it. Inventor, SOLIDWORKS and Fusion exports list a size that only steers
such a choice as not used by the part.

## Flat drawings for a laser cutter

`export --dxf FILE.dxf` and `--svg FILE.svg` also write a flat drawing of the parts, in real millimeters. Give one or both. By default it is
the outline of each printed part seen from above, in its assembled position.

- `--view front` changes the view direction: `top`, `bottom`, `front`, `back`, `left` or `right`
- `--section z=2` draws a cross-section instead. A `z` section is seen from above, `y` from the front and `x` from the right. Parts
  that the plane misses are omitted. A plane that coincides with a flat face shows the section immediately behind that face
- `--only plate` draws only that part, and the slicer files still have all parts. Repeat it for each part. The name of a split part selects all of its pieces
- `--svg-look picture` fills the areas and draws black edges, for display. Without it the SVG file has hairlines for a machine

Each part has a layer with its name, and its holes have their own layer, such as `plate` and `plate--holes`. In an SVG file they are groups
with that `id`. A part with several bodies has a layer for each, such as `sign.board` and `sign.board--holes`. The name of a part or a body cannot
contain a dot or two consecutive dashes, so a part called `plate-holes` still has its own layer. Outlines are red and holes are blue. Holes come
first, so the machine cuts them while the part is still attached to the sheet. Reference parts are omitted.

A ball or ring cut parallel to the drawing plane shows its widest remaining circle or circles. A sloped cut across a cylinder or cone
can also give a circular arc. If the projected rim is an ellipse, the outline keeps the short lines and counts the curve in `faceted_curves`.

Straight edges of a round part are placed on the true surface. A section at `y=2.99` through a rod of radius 3 mm is 0.489 mm wide, although the
facets of the solid are only 0.305 mm wide there. A flat on a shaft and a cut through the tip of a cone also use their true lines.
Any other cut along a cone is a curve that is drawn as short lines, and `faceted_curves` counts it.

The drawing has the nominal dimensions of the design. First-layer relief applies only to the print, so it is not in the drawing.

Round holes are circles, and round corners are arcs. A DXF file has `CIRCLE` and `ELLIPSE`, one closed `LWPOLYLINE` for an outline of lines and
arcs, and `LINE`, `ARC`, `ELLIPSE` and `SPLINE` for others, in the AutoCAD 2000 format. An SVG file has a `width`, a `height` and a `viewBox` in
millimeters. Both use the coordinates of the drawing, but the SVG y axis points down. Where a wall follows a drawn curve or a gear flank, the
solid stores no circle, so the outline there is a series of short lines at the resolution of the solid, and the output gives the number of such
curves. A drawing in Rust keeps them exact, as [sketches.md](sketches.md#files-for-a-laser-cutter) shows.

`export` in the JSON has `dxf` and `svg`, each `null` or with `file`, `layers` and `faceted_curves`. The outline does not compensate for
kerf, so set the kerf in the software of the machine.

## Proofs beside a check or an export

`check` and `export` take `--certificate FILE.json`, and write [proofs for the gaps and contacts](certificates.md) that `feruscad-check
certificate` verifies independently. The output names each claim that is refuted or unsupported, with the reason, and the number of each. This
does not affect whether the design holds or the exit code, which is 2 only if no certificate could be created or written. The
certificate must have its own path. For example, `export --out out --certificate out/cert.json` can replace an earlier
certificate there. Choosing an export file such as `out/parts.json`, or an input file of the design, stops the export before it
writes any files. The search has the same time limit as the checks. A certificate covers one build, so a file with variants needs one `--variant`.

In the JSON, `certificate` is `null` without the option or without a design. Otherwise it has `file`, `certified`, `refuted`, `unsupported`,
`claims` with `outcome`, `reason` and `text`, and `certify_ms`, or `problem` when it failed.

## What changed since the last export

An export into a folder that has a `report.json` compares the new files with it and reports how the design changed:

```text
changes since the last export:
  parts: 4 -> 6 (+2)
  volume: 19.8 -> 41.2cm3 (+108%)
  rough solid mass: 24.6 -> 51.1g. That is 100% solid, and no sliced print mass
  wall-plate: 52 x 84 x 12 -> 78 x 108 x 14mm (+93% footprint area)
  added: pin, cover
```

The comparison is informational and never blocks an export. It has no limit for the number of parts, the mass or the growth, so you decide
whether a change is acceptable.

- A change to a reference part changes the design digest. It adds no volume or mass to the print and does not appear in the list of resized pieces
- Parts are the printed parts, identified by their names in the files. A split part counts each piece and each loose pin, so its volume differs
  slightly from that of `printed parts`. A renamed part shows up as one added and one removed
- A part is listed when a side of its bounding box changed by 0.1 mm or its volume by 1%. The box is measured in print orientation, and the
  footprint is its area on the bed
- An unchanged design prints `no change`. If only something else differs, such as the position of a hole, the line says so
- After an export with `--only`, or before one, only the parts that neither export left out count. The first line names the others, and they
  are never listed as added or removed
- The first export into a folder has nothing to compare with, and neither does one whose `report.json` is missing. If `report.json` cannot be read,
  for example because a newer version wrote it, the export continues with a `note`. A `report.json` modified by hand is never replaced, like any other file

In the JSON it is `delta` in `export`, or `null`: `is_same_design`, `design`, `parts`, `volume_mm3` and `rough_solid_mass_g` with `before` and
`after`, the names in `added`, `removed` and `not_compared`, `resized` with `name`, `size_mm`, `volume_mm3` and `footprint_percent`, and the lines above in
`text`. It is not in `report.json`, because the same design must produce identical bytes regardless of the previous contents of the folder. In Rust,
`Export::delta` has it, and `diff_reports` compares the reports of any two folders.

## Before a print

`ready` checks the design, runs all declared model tests, reads back the part files, checks the ends
of the ranges as `check --ends` does and slices every plate with OrcaSlicer. It writes files only
when all requested checks pass.
When a model defines [`assembly_order`](motion.md#the-order-of-assembly), `check` and `ready` check insertion paths and any specified driver swing and removal order.

The tests run once for all variants, with their own inputs, the selected printer and a fresh
`--seconds` budget per case. A failed or unclear case stops all exports and gives exit code 1.
A model with no tests can still pass. The text says when none are declared. In JSON,
`ready.model_tests` has the same `counts` and `tests` as `feruscad test`, with zero counts and an
empty list when there are none. Neither `--no-ends` nor `--no-slicer` skips model tests.

OrcaSlicer runs in Docker without a network. The first run downloads about 500 MB. It uses its
own settings for the bed of the selected printer and never reads your projects or settings.

- Every part must keep its name, size, position, filament, paint and supports. Printed with walls and infill throughout, no region of it may
  be left without plastic
- With one [blocked bed area](printers.md#blocked-areas-of-the-bed), OrcaSlicer can trim a brim at its edge.
  Leave a gap between the part and the area. OrcaSlicer rejects a part that touches the edge, even without a brim.
  If no part asks for a brim, `ready` uses the exact area in the printer profile.
  With multiple areas, leave room for the full brim. In either case, `ready` checks the full width of each G-code
  extrusion, including brims and supports. It uses the nozzle diameter until the slicer reports a width.
  Plastic that reaches inside a blocked area fails the check
- A part that would print in mid-air fails, unless the model declares how to print it: `supports: .Everywhere`, or `.Off` with a
  `most_reach` or a `most_overhang`. `.Off` alone is not enough
- Each plate shows its mass in grams and estimated print time at approximate fast or standard baseline speeds.
  For example, the Bambu P1S uses fast speeds and the Ender 3 uses standard speeds. Your slicer settings can change the estimate.
  OrcaSlicer uses `--walls N` walls and 15% infill. A part with its own `walls` or `infill` uses those values instead
- `--no-ends` and `--no-slicer` skip a step, and the output says so. Only a file that OrcaSlicer sliced is ever reported as ready
- Without Docker, or when OrcaSlicer exits without a result, the output says that slicing was not done, with exit code 2. If the model
  also has a problem, the exit code is 1

In the JSON, `ready` is `null` for other commands and when the checks stop earlier. `verdict` is `ready`, `not_ready`,
`not_sliced`, or `still_the_starter` for an unmodified model from `feruscad new`. `project` is the file to open in the export
folder. `slicer` has `state`, which is `done`, `refused`, `not_done` or `left_out`, with `reason`, `walls`, `plates` with `grams`, `layers`,
`seconds` and `support_mm3`, `problems`, `in_the_air` and `notes`. `faults` and `notes` are about the part files, `unread` says why
they could not be read, and `changed` names files that were modified during the run.
`ready.slicer.speed_class` is `"fast"` or `"standard"`, or `null` when nothing was sliced.

## Measuring a file

`measure FILE` reads STL, 3MF, OBJ, GLB or STEP and reports the bounding box, volume, thinnest wall, sharpest edge and narrowest gap of each part.
`measure A B` reports the distance between two parts, or how much they overlap. `--features` lists holes, slots, pockets, bosses, rounds and
chamfers, and `--faces` lists the faces. To measure parts that fit together, use the folder `assembled` of an export. STL and OBJ have no unit and
are read as mm. A value that cannot be measured is `unknown` with a reason, never zero. The distance is also `unknown` when two files have more than two parts.

## Looking something up

`guide` searches these pages, the list of calls and the error explanations. Unquoted words form one topic, while each name,
section or quoted text is a separate topic. The text for one topic is at most 6000 bytes, and the output of a command at most 12000. Anything that did not
fit is named, and is in `left_out` in the JSON. A topic without a match lists the nearest ones and exits with 2. In the JSON, each of `topics` has `topic`, `found`,
`unknown_words`, `codes`, `advice`, `sections`, `calls` and `more_calls`, and `text` of a section is `null` when only its name fits.

`guide` indexes every page in `docs` automatically. Exact title matches come first. A call name finds the sections that use it.
A page about models therefore needs titles that use the words of the task, and examples marked `fcad`: pages with only Rust examples rank lower.

`calls WORD` lists the calls with the word in their name, followed by calls whose documentation mentions it, in the JSON as `calls` and `mentions`. With
the name of a type it lists the constructors and methods of that type.

Use `calls` when you know the name of a function, and `guide` when you know the task. No function makes a snap or a clip, so `calls snap`
exits with 2 and names `guide snap clip`, which finds the recipe with a complete program.

`notices` prints the third-party software in the program and its licences, as recorded in the repository at build time. A program that
was built without the file says so and exits with 2. With `--json`, the text is in `notices`. In a release archive, the
licences of the libraries are in the files that `libraries` names.

## Certify motion clearance or contact

Add `--certify-motion` to `feruscad check` to require independently checkable proofs of motion
clearance. With `--json`, each certified entry in `motion_certificates` includes the proof.
The proof can use a whole convex hull for a pin and several prisms for a closed guide.

Use a JSON request for a single drive, a chain of slides and turns, or a contact claim
at one fixed pose. The following commands produce and replay one proof.

```sh
feruscad certify-motion request.json --json > proof.json
feruscad-check motion proof.json
```

`certify-motion` always prints JSON. If the proof exceeds 16 MiB including the final
newline, the command prints an error instead. It exits with 1 for a refused request
or an oversized proof and 2 if it cannot read the file.
The checker reads the geometry in the proof. It exits with 0 on
acceptance, 1 for an unreadable, malformed or rejected proof and 2 for incorrect usage.
See [motion certificates](motion-certificates.md) for the request formats and limits.

## Combine parts onto one plate

```sh
feruscad plate bracket.3mf:clip spacer.3mf --out combined.3mf
feruscad plate bracket.3mf:clip cap.fcad --out combined.3mf --viewer plate.html --picture plate.png
feruscad plate a.3mf b.3mf --printer printer.json --bed-margin 10 --json
```

`plate` lays parts from several `.3mf` or verified `.fcad` designs onto **one** print plate and
writes a combined OrcaSlicer-compatible `.3mf` file (`out/plate.3mf` by default).

A `.3mf` file goes onto the plate as it was exported, with the sizes and settings it has. A `.fcad`
model is built with its default sizes and checked for the printer of the plate. Both may be mixed.
From `feruscad export`, take the file named after the design, as `plate-N.3mf` and `assembly.3mf` do
not say which filament slot painted faces have.

### Inputs, selectors and naming

Each positional input is `FILE` (all printed parts in the file) or `FILE:PART` (one named part).
The first `.3mf:` or `.fcad:` ends the path, so colons in it (`C:\dir\part.3mf:clip`) are fine. All that
follows is the name of the part, also with spaces, slashes or colons, as in `"a.3mf:M3/M4 clip"`.
For a split `.fcad` part, `FILE:PART` selects all of its pieces and pins; naming a reference part is
rejected.

When two inputs contain parts with the same name, `plate` disambiguates them deterministically:
first by prefixing the file stem (`alpha-clip`, `beta-clip`) when unique, or otherwise with a
numeric suffix (`clip-1`, `clip-2`). Both text output and `--json` record the original `source`
and `source_part` and set `renamed` when a name changed.

### Settings, checks and refusals

`plate` packs all parts with FerusCAD's bed, `--bed-margin` and blocked-area rules, refusing when
the parts need more than one plate or violate bed, margin, blocked-area or spacing checks.

The report lists what each part keeps in the combined file: wall loops, infill, supports, brim and the
filament slots of its bodies and painted faces. Files in inches or other units keep their real size.

`plate` refuses everything else with exit code 1, and names the file, the part and the setting. This
includes settings, attributes and files inside a `.3mf` that it does not know, so nothing gets lost
without a word. The usual reasons are:

- a project saved by a slicer, with files such as `Metadata/project_settings.config`
- settings of a single body, a height range or a plate, modifiers, and painted supports, seams or
  fuzzy skin
- an object that is set not to print
- a build without items in a file with objects made of components
- supports that are on in a `.3mf` that does not say if they may stand only on the bed
- a fixed `plate:` or `spot:` in a `.fcad` model
- a color without a filament slot, which a slicer would print in its first filament. Give the body a
  `filament(slot: ...)`, or export it without colors

Only the parts of a `.3mf` that go onto the plate count, so `FILE:PART` leaves out the ones that are
refused. A `.fcad` model has to pass all its checks with all its parts, as in `export`, also when
`FILE:PART` takes only one of them.

A slot holds one filament for the whole plate. Two inputs that give a slot different names or colors
are refused, while one that only names the slot takes the name and color from the others. A part
without any slot goes onto the plate too, and the report says that its filament is not chosen.

Each body keeps the slot that OrcaSlicer prints it in. For an object with one body that is the slot of the
object. If the file gives its body another one, a warning says that it does not count.

Warnings of a `.fcad` model are shown as `export` shows them.

Use `--viewer FILE.html` to write the offline interactive 3D viewer and `--picture FILE.png` to
render a top-and-corner picture of the combined plate. All outputs are staged and committed
together, and writing over any input file is refused. Exit codes: `0` when written, `1` for
refused settings, verification or layout, and `2` for unreadable files, unknown selectors or bad
options. With `--json`, `parts` lists each placed part's `name`, `source`, `source_part`,
`renamed`, `plate`, `spot_mm`, `rotation_deg`, `size_mm`, `volume_mm3`, `filaments`,
`wall_loops`, `infill_percent`, `supports`, `brim`, and `brim_mm`. A filament has its `slot`, `name`
and `color`, and `is_chosen` is false if the input names no slot. `warnings` has all warnings as
text, and `models` the `problems` and `log` of each `.fcad` input.
