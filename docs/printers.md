# Printers, fits and allowances

Printed parts differ from the modeled dimensions. Holes come out smaller, the first layer spreads, and a gap that lets a lid slide on one
printer jams it on another. A model therefore requests a class of fit, and a small profile of your printer converts it into millimeters:

```rust
use feruscad::{Fit, Printer, mm};

fn main() -> feruscad::Result<()> {
    let printer = Printer::parse(
        r#"{
          "format": "kit-printer",
          "version": 1,
          "name": "workshop printer, 0.4 mm nozzle, PLA",
          "bed_mm": { "width": 220, "depth": 220, "height": 250 },
          "fits_mm": { "press": -0.05, "snug": 0.05, "sliding": 0.15, "loose": 0.25 },
          "hole_allowance_mm": 0.15
        }"#,
    )?;
    // a 10 mm peg slides in a square hole of 10.3 mm
    let hole = mm(10.0) + 2.0 * printer.gap(Fit::Sliding);
    assert!((hole - mm(10.3)).abs() < mm(1e-9));
    assert_eq!(printer.hole(mm(8.0)), mm(8.15));
    // values missing from the profile stay at their defaults, and every report lists them
    assert_eq!(printer.defaults(), ["first_layer.relief_mm", "first_layer.height_mm"]);
    Ok(())
}
```

`feruscad export part.fcad --printer myprinter.json` uses the same file. Without `--printer`, a command takes the `printer.json` beside the
model, or the nearest one in a folder above it, [up to the root of the Git repository](command.md#the-printer). **Without a profile, all values are defaults that were not measured on
your printer.** Print the [calibration plate](#print-the-calibration-plate) first whenever a fit matters.

| Fit | Use | Default gap |
| --- | --- | --- |
| `press` | Assembled with force, stays in place | 0 mm |
| `snug` | Assembled by hand, held by friction | 0.1 mm |
| `sliding` | Moves freely with little play, such as a lid or a drawer | 0.2 mm |
| `loose` | Drops in or turns with generous clearance | 0.3 mm |

The gap is measured on **one side**, between two facing walls. A negative gap is an overlap, which a press fit may need.

| Value | Meaning | Default |
| --- | --- | --- |
| `hole_allowance_mm` | Added to the **diameter** of an upright round hole, with `printer.hole(..)` | 0.2 mm |
| `first_layer.relief_mm` | How much wider the first layer prints on each side, as `printer.first_layer_spread()` | 0.15 mm |
| `first_layer.height_mm` | The height of the first layer | 0.2 mm |
| `bed_mm` | The build volume | 256 x 256 x 256 mm |

## Where each value comes from

A version 1 profile accepts a number or a number with its source. For example, after measuring a
hole, write `"hole_allowance_mm": { "value": 0.15, "source": "measured" }`. Use the same form for
individual fields inside a group, such as `height_mm` inside `first_layer`.

| Source | Meaning |
| --- | --- |
| `default` | A standard value, also used when the setting is absent |
| `manufacturer_spec` | A value published by the printer maker |
| `estimate` | An estimate or a plain number without a source |
| `measured` | A measurement on this printer |
| `measured_variation` | A spread measured across repeated prints |

The profile records your claim. A check cannot confirm how you obtained the value.
In Rust, `Printer::settings()` gives the quantity and source of each field. The SDK treats
numbers given to `with_gap` and the other printer setters as estimates. In command JSON and
`report.json`, each entry in `printer.values` gives the field name, its value in mm or degrees,
and its source in `from`.

## Start from a known printer

`feruscad init --printer bambu-p1s` writes a `printer.json` next to your models, and `feruscad init --list` lists all known printers:

| Preset | Bed in mm |
| --- | --- |
| `bambu-a1`, `bambu-p1s`, `bambu-x1c` | 256 x 256 x 256 |
| `bambu-a1-mini`, `prusa-mini` | 180 x 180 x 180 |
| `bambu-h2d` | 300 x 320 x 325, the volume that both nozzles reach. The left nozzle alone reaches a width of 325 |
| `prusa-mk4` | 250 x 210 x 220 |
| `prusa-core-one` | 250 x 220 x 270 |
| `voron-2.4` | 250 x 250 x 220, the smallest of its three sizes. For a larger one, edit the file |
| `ender-3` | 220 x 220 x 250 |

A preset uses the maker's bed dimensions and stock 0.4 mm nozzle. `bambu-p1s` and `bambu-x1c` also have the
[blocked area](#blocked-areas-of-the-bed) of 18 x 28 mm at the front left, where these printers cut the filament. Its 0.2 mm first layer is a default. **It has no fits, no hole allowance and no first-layer
spread**, because these differ between two printers of the same model and have to be measured on yours. They keep the defaults above, and every
report continues to list them. The plate below measures them, and `--printer` gives it the bed: `feruscad calibrate --printer printer.json`.

For any other printer, `feruscad init` alone writes a file that contains only a name, and you add the bed.

## The bed margin and what the printer can do

These fields are optional. Without them, a model gets the same checks and the same files as before the fields were introduced.

| Value | Meaning | Range | Default |
| --- | --- | --- | --- |
| `bed_margin_mm` | The width that stays free along the edges of the bed: a number for all four, or `left`, `right`, `front` and `back` | from 0, with room left between them | 0 mm |
| `bed_exclude_areas_mm` | Rectangles of the bed that [nothing may print on](#blocked-areas-of-the-bed) | up to 32, each on the bed, with room left beside them | none |
| `nozzle_mm` | The nozzle diameter. The minimum wall that a check accepts scales with it, unless a part has its own. A `.fcad` model reads it as `printer.nozzle()` | 0.1 to 2 mm | 0.4 mm |
| `max_overhang_deg` | How far a face can lean outward before it needs a support, measured from vertical | 15 to 80 degrees | 50 degrees |
| `max_bridge_mm` | The longest span that plastic can bridge between two supported ends | 0 to 200 mm | 20 mm |
| `material_clearance_bias_mm` | The amount added to the gap of a fit for `pla`, `petg`, `abs` or `asa` | -0.5 to 0.5 mm | 0 mm |

```json
{
  "format": "kit-printer",
  "version": 1,
  "bed_margin_mm": { "left": 20, "right": 10, "front": 25, "back": 10 },
  "nozzle_mm": 0.6,
  "max_overhang_deg": 45,
  "max_bridge_mm": 12,
  "material_clearance_bias_mm": { "petg": 0.05, "asa": 0.1 }
}
```

- **Margins.** Parts are laid out between the margins, with their brims and supports. A part that a model places in a margin manually fails
  the bed check, which reports how far it extends into the margin and at which edge. This is reported separately from a part that extends past the bed itself.
  An edge that is not specified has no margin. `--bed-margin 15` overrides all four for one command
- **Nozzle.** With 0.4 mm a wall needs 0.5 mm, and with 0.8 mm it needs 1 mm
- **Materials.** The bias is selected by the filament of a part: "Grey PETG" is PETG, and a name without a listed material has no
  bias, which is the same as 0. Between two parts of different materials the larger bias applies, so a negative bias only tightens a fit
  when both parts have one. A bias that leaves no gap is refused, as is one that does so between pieces that print in place. It changes
  the four classes of a fit, in the checks and in the pins and dovetails of a split part, but never a gap that a model specifies in
  millimeters. In Rust, a model computes its own gaps with `printer.gap_in(Fit::Sliding, &filament)`, because `printer.gap(..)` does not know the
  filament, and uses the larger gap between two filaments
- The digest of a design includes each of these values that a profile specifies, and `report.json` has all of them, with `default` for the others

## Blocked areas of the bed

Some printers cannot print on a part of the bed that is not a whole edge, such as the corner where the printer cuts the filament. List such
rectangles in `bed_exclude_areas_mm`:

```json
{
  "format": "kit-printer",
  "version": 1,
  "bed_exclude_areas_mm": [
    { "min_x": 0, "max_x": 18, "min_y": 0, "max_y": 28, "source": "manufacturer_spec" }
  ]
}
```

- **Coordinates.** Distances are in mm from the front left corner of the bed: `min_x` and `max_x` from the left edge, `min_y` and `max_y` from
  the front edge. The bed margin does not move them. All four are required. `source` is optional and applies to the whole rectangle, with the
  [same names](#where-each-value-comes-from) as other values. Without it, the rectangle counts as an estimate
- **From OrcaSlicer.** Its "Excluded bed area" lists the corners of a polygon. The corners `0x0`, `18x0`, `18x28` and `0x28` are the rectangle
  above
- **Layout.** A part may lie directly next to a rectangle. When two layouts use the same number of plates and crowd the same number of parts,
  automatic layout prefers the one that keeps more brims and support margins intact. It may turn a part a quarter turn to do so
- **Before a print.** For `feruscad ready` with one blocked area, leave a small gap. OrcaSlicer rejects a part that touches the edge, even without a brim.
- **Check.** The bed check fails for a part that reaches into a rectangle, for example because of its `spot`, and reports which one and how far
  the part has to move. The check uses the box around the part, so a part whose cutout goes around the rectangle fails as well. A brim that
  reaches into a rectangle is a warning. [`ready`](command.md#before-a-print) checks where the slicer actually puts the brim
- **What is refused.** A rectangle that is empty or extends past the bed, more than 32 of them, or rectangles and margins that leave no room

`init` of an earlier version wrote no blocked area for `bambu-p1s` and `bambu-x1c`. Run `feruscad init --printer bambu-p1s --printer-only` again to
add it: a file that you have not edited is replaced, and otherwise you copy the lines from above into yours. In Rust, use
`printer.with_blocked_areas([BlockedArea::new([mm(0.0), mm(18.0)], [mm(0.0), mm(28.0)])?])`.

## Lay the plates out again

An OrcaSlicer project identifies a part by its file and its index in the list of parts. When you export into a folder that already contains files,
`--layout` controls what happens to them:

| `--layout` | In Rust `LayoutPolicy::` | Effect |
| --- | --- | --- |
| `preserve` | `Preserve` | Every part keeps its plate, its index in the list and, as long as there is room, its position. Without room, it moves on the same plate. An export that cannot keep the plates and the list is refused and changes nothing. This is the default |
| `repack` | `RepackKeepingIdentity` | All parts are packed again, within the current margins and beside the blocked areas. Every part keeps its ID and its index in the list, and with them the settings that were assigned to it in the slicer |
| `regenerate` | `Regenerate` | Everything is laid out as in a first export, and the files of removed parts are deleted. `--anew` is the same |

A part has room where the bounding boxes of the others are 5 mm away or more, with the brims and supports that the parts ask for, and where it
stays off the margins and the blocked areas. Exactly 5 mm is enough. If one part finds no other
position on its plate while the others stay, all parts are laid out again.

Use `repack` after you change a margin or a blocked area, or after a part has outgrown its position:

```sh
feruscad export part.fcad --bed-margin 15 --layout repack
```

With `preserve` and `repack`, the output names each part that moved, its old and its new position and the reason:

```text
moved part b (number 2 in the list): from plate 1 at (22.5, -70) mm to plate 1 at (-108, -178) mm, as its old place has no room beside part a
```

The other reasons are a spot that the design chose, an old position that reaches over the edge of the bed or into a margin or a blocked area, and a
layout that was made again for all parts. `moved` of `report.json`, and of `export` in the JSON, has the same positions and the `reason`. The name of the part is `id` in the report, as for all parts there, and `part` in the JSON of the command. A removed
part keeps its index in the list, and if that would assign the index to another part, `repack` is refused as well.

If you saved the project of a design in OrcaSlicer, such as `out/part/part.3mf`, `repack` reads the settings that you changed for individual parts, such
as walls or infill, and writes them into the new project. Your file is kept next to it as `part-tuned-` and a few letters. Settings that the model specifies
itself, such as a brim, supports, `walls` or `infill`, take precedence, one by one. With `walls: 6` in the model and
2 walls and 20% infill saved in the slicer, the new project has 6 walls and keeps the 20%. This also holds for a setting that you saved for one body of a part. Modifiers, objects that you added, another filament, and settings of the whole
project are not transferred: the export lists those of the parts and names each part whose settings did not all come along, and your copy still has them all. This works too for a part that only an export with `--only` had so far. The other two layouts never replace a project that you
changed.

In Rust this is `verified.export_with(folder, LayoutPolicy::RepackKeepingIdentity)`, or `ready_export_with` to inspect the files and
the moved parts before they are written.

## Print the calibration plate

The plate is 88 x 66 mm, with a key and seven small feet. Every number on it is in hundredths of a millimeter. Measure a drill bit or a
metal rod of 3 to 8 mm with a caliper, and pass its diameter:

```sh
feruscad calibrate rod=4.98mm
```

The command runs all checks of an export. It does not read `printer.json`, because its purpose is to measure those values. If your bed is smaller than 256 mm or your first
layer is not 0.2 mm high, write those two values into a profile and pass it with `--printer`. The plate is an ordinary model,
[calibration.fcad](../models/calibration.fcad).

Open `out/calibration/calibration.3mf`, and slice it with the printer, nozzle, material and settings that you want to measure:

1. **Set the corrections of the slicer to 0**: "Elephant foot compensation", "X-Y hole compensation" and "X-Y contour compensation" in
   OrcaSlicer. Many profiles enable some of them, and they would hide what you measure
2. Keep the orientation of the parts, without scaling, supports or brim
3. Let everything cool before you test it. Remove strings, but do not sand or cut

Insert the parts from the side with the numbers. The slots and holes are wider at the bed, so that the first layers do not interfere.

| Value | How to find it |
| --- | --- |
| `press` | The tightest square slot that accepts the end of the key with force, and holds it when shaken |
| `snug` | The tightest slot that accepts it by hand, and holds it upside down |
| `sliding` | The tightest slot that it slides through with a light push |
| `loose` | The first slot in which it clearly wobbles |
| `hole_allowance_mm` | The smallest round hole that the rod passes through without force |
| `relief_mm` | Find the tightest slot that accepts the numbered end of `foot-0` by hand. Then try the other end of each foot in it: the smallest number that also fits, which can be 0 |

Divide each number by 100, and write it into the profile as `{ "value": 0.15, "source": "measured" }`, because a plain number counts as an
estimate. A slot with "15" is 0.15 mm wider than the key on each side, and a hole with "15" is 0.15 mm larger in diameter than
the rod. `snug`, `sliding` and `loose` can be 0, where the parts
need no gap. Walls then [meet line to line](feedback.md#line-to-line-fits-with-no-gap). If even the tightest slot is too
loose, or the widest too tight, fix the printer first: over- or under-extrusion shifts every number.

These numbers go for all sizes. For a fit at one size, such as a 4 mm pin, print a
[fit coupon](feedback.md#find-the-gap-for-a-fit) with your own steps and ask `feruscad fit query`.

## Good to know

- Only `format` and `version` are required. An unknown field is refused, and so is a class with a smaller gap than the
  next tighter one
- Make a profile for each printer, nozzle and material. PETG prints with different dimensions than PLA
- Apply each correction in one place, the slicer or the model. The profile contains the results with the corrections of the slicer at 0
- `printer_tolerance` makes [tolerances](tolerance.md#tolerances-from-the-printer-profile) from these values, and the report gives the source of each setting
- The defaults are round numbers from published ranges, which differ from printer to printer
- **This plate has not been test-printed yet.** Its dimensions are checked, but the reading procedure is not
