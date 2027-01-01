# Check the sliced toolpaths

Check the G-code that goes to the printer. The checks report whether the
slicer kept a bore, a thin wall or a gap, and whether support has a path out.

```sh
feruscad check-toolpath plate.gcode --support
feruscad check-toolpath plate.gcode --expect checks.json --json
feruscad check-toolpath plate.gcode --expect checks.json --support --fallback-width 0.45
```

Use `--support` alone to check the whole print for trapped support. It also
turns on this check if the file omits it or sets `support` to `false`.

## Expectations

Save a JSON object like this as `checks.json`. Give all dimensions in mm
in printer coordinates, after placement on the plate.

```json
{
  "bores": [
    {"name": "pin", "center_xy": [104, 104], "nominal_diameter_mm": 4,
     "min_clear_diameter_mm": 3.4, "z_range": [0.2, 1.2]}
  ],
  "walls": [
    {"name": "fin", "probe": {"segment": [[110, 103], [113, 103]]},
     "min_wall_lines": 2, "z_range": [0.2, 1.2]}
  ],
  "clearances": [
    {"name": "slide", "object_a": "tiny_part.stl id:0 copy 0",
     "object_b": "tiny_fin.stl id:2 copy 0", "min_gap_mm": 2,
     "z_range": [0.2, 1.2]}
  ],
  "support": true,
  "fallback_width_mm": 0.42
}
```

All top-level fields are optional. Request at least one check in the file
or use `--support`. Each list entry must be an object with all the named fields shown.
Unknown fields are errors.

- Give each check a name and a `z_range` of `[low, high]`. Use equal limits
  for a single height.
- Both bore diameters must be positive. The minimum must not exceed the nominal diameter.
- For a wall, give a positive whole line count. Use two distinct ends for a
  section or use `"probe": {"point": [110, 103]}` to count tracks at one point.
- For a positive gap, copy two different object labels exactly from the G-code.
- If the slicer gives no width, the reader uses `--fallback-width`, then
  `fallback_width_mm`, then 0.42 mm. Give a width above 0 and at most 100 mm.

## Results

With `--json`, the command prints one object on one line.

| Exit | Meaning |
| --- | --- |
| 0 | All checks passed. Both `ok` and `passed` are true. |
| 1 | A check found a problem or could not give an answer. Both `ok` and `passed` are false. |
| 2 | No checks were requested, an argument or input was invalid, or a file could not be read. See `problems` for the error and hint. |

For exits 0 and 1, `coverage` gives layer and segment counts, missing metadata,
and the first line with uncertain extrusion (`uncertain_extrusion`, otherwise
`null`). Each entry in `findings` gives `kind`, `feature_name`, one-based
`layer_index`, `z_mm`, `location_xy`, `measured_mm` and `required_mm`. Wall
line failures also give `measured_lines` and `required_lines`. Each entry in
`uncheckable` gives a `kind`, a `message` and the feature, layer or source
line when known. Both lists must be empty for a pass.

### Finding kinds

| `kind` | Meaning | `measured_mm` | `required_mm` |
| --- | --- | --- | --- |
| `closed_bore` | Plastic blocks the bore center | Clear diameter (`0`) | Minimum clear diameter |
| `shrunk_bore` | Bore opening is smaller than allowed | Measured clear diameter | Minimum clear diameter |
| `missing_bore_wall` | Perimeter around the bore is incomplete or missing | Longest unbroken perimeter arc ratio or gap opening (`0` when no wall) | Required perimeter coverage |
| `missing_wall` | No perimeter crosses the wall probe | Equivalent width (`0`) | Minimum lines × outer wall width |
| `too_few_wall_lines` | Fewer wall lines than requested | Measured lines × outer wall width | Minimum lines × outer wall width |
| `unprinted_height` | Part of the requested Z range has no plastic | Printed height across the range | Requested Z span |
| `fused` | Two objects touch or overlap | Signed gap (`<= 0`) | Minimum gap |
| `narrow_gap` | Gap between two objects is below the limit | Measured gap | Minimum gap |
| `trapped_support` | Support has no 0.2 mm grid path to the outside | Available opening (`0`) | Grid cell size (`0.2`) |

### Uncheckable kinds

| `kind` | Meaning |
| --- | --- |
| `no_layers` | No printed layer overlaps the check's `z_range` |
| `object_labels` | Missing object labels, plastic of a part without one, or one of the two clearance objects has no plastic at that layer |
| `feature_labels` | Missing slicer `TYPE` or `FEATURE` comments on plastic needed for the check |
| `extrusion_mode` | Firmware extrusion mode (`G90`/`G91`/`M82`/`M83`) is ambiguous at `line` |
| `layer_height` | Layer thickness above a gap could not be determined from comments |
| `support_resolution` | Support feature is finer than the 0.2 mm escape grid |
| `grid_limit` | Print bounding grid exceeds the support escape cell limit |
| `work_limit` | A check hit its per-check segment work budget |

## From Rust

Use the same checks in `feruscad-files`.

```rust
use feruscad_files::gcode::*;

fn inspect(code: &str) -> Result<CheckReport, Box<dyn std::error::Error>> {
    let print = parse(code, ToolpathOptions::new(0.42)?)?;
    let z = ZRange::new(0.2, 1.2)?;
    let specs = ToolpathExpectations {
        bores: vec![BoreSpec::new("pin", [20., 30.], 4., 3.5, z)?],
        walls: vec![WallZoneSpec::new("tooth",
            Probe::Segment([25., 30.], [27., 30.]), z, 2)?],
        clearances: vec![ClearanceSpec::new("slide", "part_a", "part_b", 0.2, z)?],
        support: Some(SupportAccessCheck),
    };
    Ok(check(&print, &specs))
}
```

Use `report.passed()`. It is true only when every check was conclusive and
found no problem. `report.findings()` lists the problems, with the feature, one-based
layer, Z, XY, measured value and limit. `report.uncheckable()` lists what the file
does not contain.

## Which files

| Slicer | State |
| --- | --- |
| OrcaSlicer 2.5.4 | Tested on real files: supports with their own layer heights, scarf seams, spiral mode, a Z offset and purge lines |
| PrusaSlicer, Bambu Studio | The reader supports their comments. The tests include no real files from them |
| Others | Not supported. Without `TYPE` or `FEATURE` comments, the checks of walls, bores and support are inconclusive |

Keep the slicer comments. The checks need the layer, Z, height, width,
feature and object comments. Gap checks need object labels, which
OrcaSlicer calls "Label objects".

## What each check does

Each bead fills the space from the top of its layer down by its thickness. A
check therefore finds the walls at a given height even when support or another
object has different layers there.

Z ranges are print heights and include both ends. A bead is in a range when
its own extent from bottom to top overlaps the range, whatever layer it is
on. Support that extends down into the range from a higher layer therefore counts, and a
thin bead above the range does not. The top of a bead is inclusive and its bottom is
exclusive: Z 0.2 belongs to the layer that ends there. Heights within 0.01 mm are equal,
since G-code rounds them.

Walls, bores and gaps need their plastic in every layer that overlaps
the range, including one that is only partly in it. With layers of 0.2 mm, a
range from 0.1 to 0.3 needs the layers that end at 0.2 and at 0.4, and a range
from 0.2 to 0.4 needs the same two. End the range at the top of the last layer
of the feature, and not above it.

**Every range must be printed without interruption.** If the print stops at Z 2 and
the range goes to Z 20, the finding is `UnprintedHeight` with the start and the
size of the missing part. A remainder at either end that is thinner than a layer is
accepted when nothing at all is printed there, since layers do not end exactly at
the top of a part.

- **Bore** measures twice the distance from the center to the nearest bead edge.
  Support and brims inside count too. Walls must also surround the
  bore, at most 1 mm outside its nominal radius, and with no break wider than an
  eighth of a turn. Otherwise the finding is `MissingBoreWall`. End the range
  below a chamfer that is wider than 1 mm. Slots are not supported as bores.
- **Wall** counts perimeter crossings of a section. Put the ends beyond both
  sides of the wall. A point checks tracks that cover it. Tracks less than
  0.1 mm apart are one line, because a scarf seam overlaps its own start.
  The finding gives line counts and their equivalent widths at the configured
  outer wall width.
- **Gap** uses the full names after `; printing object`, including any copy
  suffix, such as `lid.stl id:0 copy 0`. Its model is below.
- **Support** checks whether air or support connects to the outside through
  adjacent cells of 0.2 mm, including above and below. A sealed pocket gives one
  finding for each layer. Skirts, brims and prime towers do not block the path. Smaller
  openings can disappear on this grid. An open path does not prove that a tool
  can fit.

## Gaps between objects

A bead is a track with round ends, straight sides and a flat top and bottom.

- Where two beads overlap in height, the gap is their distance in XY. A negative
  gap is an overlap.
- Where one bead is above the other, the gap is the straight distance between
  them: `sqrt(xy² + z²)`, with zero for a direction in which they overlap. An
  object that lies on another one has a gap of zero, which is `Fused`.

This compares each layer with all layers below it that are within the smallest
allowed gap. Both beads have to be in the Z range themselves. Support, brims and
other auxiliary extrusions are excluded, even when they have the label of the object.

Both objects need plastic at every height of the range. Heights with only one of
them are `Uncheckable::ObjectLabels`, as are layers with plastic of a part
that has no label. Two objects without a common height, such as a lid above a box,
therefore never pass. A contact between them is still a finding.

## What the reader takes from the file

- G1, G2 and G3 with positive extrusion are beads. Arcs become chords within
  0.02 mm. G0, retractions and travel hops add nothing.
- G90, G91, G92, G92.1, M82 and M83 are followed. The printer starts at zero, in
  absolute mode, with one extruder. Whether E is relative depends on the
  firmware, as described below.
- Layers begin at the slicer's layer comments (`LAYER_CHANGE`, `CHANGE_LAYER` or
  `LAYER:`). Small changes of Z inside one do not split it. In a file without
  them, every new Z is a layer, so scarf seams need these comments.
- A `; printing object` comment gives the plastic behind it a label. A `; stop printing object`
  comment ends only the object that it names. Comments with a `unique label id` name no object, so
  they end one only in a file that has no stop with a name.
- Heights are those of the slicer, without the `z_offset` of the printer.
- Start and end G-code is not part of the print. That is plastic before the
  first layer comment without a slicer feature, and `Custom` plastic before
  the first or after the last bead of the print. A purge line through a bore is therefore **not** found.
- Width comments take precedence over profile settings, followed by the fallback that you
  specify. Thickness comes from the height comments. Without them it is the step
  from the layer below, up to one and a half usual steps.
- Macros and other commands are counted and skipped. If a macro prints or moves
  the nozzle, the reader cannot detect it. G5 curves and unreadable motion
  commands are errors.

`print.coverage()` counts layers, segments, missing metadata, fallback widths,
inferred thickness, segments of start and end G-code, and ignored commands. It
also has the line of the first move with uncertain extrusion.

### When E is relative

Firmwares differ in how G90 and G91 affect E. The reader takes the rule from
the `; gcode_flavor =` setting that the slicer writes:

| `gcode_flavor` | E is relative |
| --- | --- |
| `marlin2` | after G91 or M83, whichever of G90, G91, M82 and M83 came last. So G90 and G91 undo an earlier M82 or M83 |
| `klipper` | while G91 or M83 is active. M82 does not undo G91 |
| `reprapfirmware` | after M83. G90 and G91 do not change it |
| `marlin`, any other, none, or two different ones | unknown, since any of these rules can apply |

`marlin` does not identify one rule. Marlin 1 behaves like Klipper, Prusa printers up to the MK3
behave like RepRapFirmware, and slicers also write it for printers with newer firmware,
such as those of Bambu Lab, whose rule is not published.

Without a known rule, the reader follows all three. Usually they agree, as they do
for G90 and then M82 or M83, which slicers write at the start. Where one rule
produces plastic and another does not, the move is omitted, and the only answer of
`check` is `Uncheckable::ExtrusionMode` with its line. If the file contains no other
plastic, `parse` fails with that line. To get an answer, set the flavor in the
slicer, or write M82 or M83 after each G90 that ends relative moves. Such moves in
start and end G-code do not matter.

`feruscad slice` and `feruscad optimize` use the same rules to see whether each part
is printed. A part whose moves are all uncertain does not count as printed.
`StatedFlavor` and `Nozzle` provide these rules to other programs, one line at a time.

Flow, strength, sagging and warping are not simulated.

## Limits on size

| Limit | Answer |
| --- | --- |
| 64 MiB per input file in the CLI | Exit 2 |
| 5 million segments, or 100,000 and 200 for each line in short files | `ParseError` |
| 16 million cells for a layer, or 2 billion for the print | `Uncheckable::GridLimit` |
| Work of one check, which grows with the number of segments | `Uncheckable::WorkLimit` |

A large print with thin layers can reach the cell limit. The other checks still
give their answers.
