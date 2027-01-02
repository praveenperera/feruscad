# Your first part

Go from a fresh machine to a verified 3MF file ready for your slicer.

## Install

Install a prebuilt binary on Linux, macOS, or Windows (pick one):

```sh
curl -fsSL https://github.com/praveenperera/feruscad/releases/latest/download/install.sh | bash
cargo binstall feruscad-cli
npm i -g feruscad
```

For Windows PowerShell, pinning a version, or building unreleased `master` changes from source (needs stable Rust and up to 6 GB RAM; use `-j 2` when memory is tight), see [install.md](install.md). Once installed, `feruscad --version` works from any folder.

## See what comes out

This writes a finished model into the folder `demo`, checks it, and exports all its files. On a machine with a display it also opens the
3D viewer in your browser:

```sh
feruscad demo --to demo
```

```text
wrote demo/tube-clamp.fcad, a clamp of two halves for a tube, with 5 sizes to change
..
all 24 checks hold. ..
..
Change a size with
  feruscad check demo/tube-clamp.fcad tube=32mm
```

## Make a part

Create a folder for your own parts, and save this in it as `bitstand.fcad`:

```fcad bitstand.fcad
//! A stand for drill bits

/// Number of holes
input bits: Int = 6 in 1..=12
/// Diameter of the thickest bit
input bit: Length = 6mm in 2mm..=13mm

/// Space between two holes, and around them
let space = 6mm

fn build() -> Result<Design> {
    // clearance for the bit on both sides, plus an allowance because holes print too small
    let hole = printer.hole(bit + 2 * printer.gap(.Sliding))
    let pitch = hole + space
    let (width, depth) = (bits * pitch + space, hole + 2 * space)
    let block = rounded_rectangle(width, height: depth, radius: 3mm)?.extrude(25mm)?
    // each hole starts at the top and is 23 mm deep, which leaves a floor of 2 mm
    let stand = for i in 0..bits with stand = block {
        let x = (i - (bits - 1) / 2) * pitch
        stand.drill(at: (x, 0mm, 25mm), way: -Z, radius: hole / 2, depth: 23mm)?
    }
    design(parts: [part("stand", stand)?])
}
```

Then run this in that folder:

```sh
feruscad check bitstand.fcad
```

```text
printer with defaults, as no printer.json lies beside the model
part stand: size (81.6mm, 18.6mm, 25mm), from (-40.8mm, -9.3mm, 0mm), volume 33041.065mm3, rough solid mass 41g
..
note nobody has measured these values of the printer, so they are defaults: ..
digest ..
11 hold
ok, ..
```

The second line gives the size of your part: compare it with what you intended. Every line that starts with `holds` is a check that
passed. Read any line that starts with `warns`: the files are still written, and the last line then says `ok, with 1 warning`.

To start from another part, `feruscad new clip` writes a box with a lid into `clip.fcad` for you to edit. To search these docs for a
task, run `feruscad guide round edges`. To see the part before you check it, `feruscad look bitstand.fcad` renders it from six sides.

`check` writes no part files. Use it while you work: it takes less than a second for a part like this one.

## Change a size

Each `input` is a parameter that you can override after the file name:

```sh
feruscad check bitstand.fcad bits=8 bit=10mm
```

The range after `in` sets the allowed values. Anything else is refused, with the reason and a fix:

```sh
feruscad check bitstand.fcad bits=50
```

```text
printer with defaults, as no printer.json lies beside the model
error[size_out_of_range]: bits=50 is outside of its range
  --> argument bits=50
  --> bitstand.fcad:4:7: the input
   4 | input bits: Int = 6 in 1..=12
     |       ^^^^
  found: 50
  expected: 1 to 12
  hint: take a value from 1 to 12, or change the range in the model

refused: 1 error, ..
```

A mistake in the file is reported the same way: the error names the line, and most errors have a hint. To keep a new size, change the
default after `=` in the file. Before you share the file, test both ends of every range:

```sh
feruscad check bitstand.fcad --ends
```

The last line counts warnings at the ends apart from those with your sizes, as in `ok, no warning with the sizes as given, 1 at the ends of ranges`.

## Write the files

```sh
feruscad export bitstand.fcad
```

This checks the part again and writes the folder `out/bitstand`. If any check fails, it writes nothing.

| File | What it is |
| --- | --- |
| `pictures/overview.png` | An overview of all parts. Look at it first |
| `pictures/assembled.png` | The assembled object from six sides, one of them a section view |
| `pictures/parts/stand.png` | One part in its print orientation, with overhangs in orange |
| `viewer.html` | Self-contained offline 3D viewer to open in any browser |
| `bitstand.3mf` | All plates, for OrcaSlicer |
| `plate-1.3mf` | One plate, for other slicers |
| `parts/stand.stl` | One part in its print orientation |

**Always look at the pictures, and also open `viewer.html`.** The pictures highlight overhangs and mark problems in red with a description, while `viewer.html` lets you orbit and slice the part in 3D. The checks catch a part that is in separate pieces, or two parts that overlap. They cannot know that a hole
is on the wrong side. Look at the section view too (or drag the cross-section slider in `viewer.html`): is the floor as thick as you wanted, and does each hole end where it should?

After you change the model, `check` reports these files as stale. Run `export` again before you print.

## Open it in the slicer

1. Open `out/bitstand/bitstand.3mf` in OrcaSlicer, and choose your printer, filament and process
2. Slice, and step through the layers in the preview. Check what is below every overhang
3. Print

If you have Docker, one command does all the checks before a print. It checks the part, tests both ends of every range, slices the
file with OrcaSlicer, and writes the files only if everything passes. The first run downloads about 500 MB:

```sh
feruscad ready bitstand.fcad
```

To keep settings that you change in OrcaSlicer, save the project next to the 3MF file under another name. After the next `export`, open
your project, right-click an empty spot of the plate and choose **Reload All**. This discards painted supports and seams.
Keep the parts in the same order in the model and add new ones at the end, because OrcaSlicer matches them by their position in the list.

## Measure your printer

Holes print smaller than you drew them, and a lid that slides on one printer jams on another. Until you measure your printer, FerusCAD
uses these defaults, and says so on every run:

| Value | What it is for | Default |
| --- | --- | --- |
| `press` | Press fit: needs force to insert and stays in place | 0 mm |
| `snug` | Inserts by hand and holds | 0.1 mm |
| `sliding` | Moves freely, such as a lid | 0.2 mm |
| `loose` | Drops in, or rotates with room to spare | 0.3 mm |
| `hole_allowance_mm` | Added to the diameter of a round hole by `printer.hole` | 0.2 mm |
| `bed_mm` | The build volume | 256 x 256 x 256 mm |

The first four are gaps on **one** side: a square peg of 10 mm slides in a hole of 10.4 mm.

The calibration plate measures the values for your printer. **Nobody has printed it yet**, so trust parts that you test by hand more
than its numbers. First measure a drill bit or a metal rod of 3 to 8 mm with a caliper, and pass the diameter as `rod`:

```sh
feruscad calibrate rod=4.98mm
```

Open `out/calibration/calibration.3mf`. Set the slicer's own corrections to 0 before you slice. OrcaSlicer calls them "Elephant foot
compensation", "X-Y hole compensation" and "X-Y contour compensation". Print all parts in the orientation given, without supports, and
let them cool.

Insert the key and the rod from the side with the numbers. The slots for the key are in the two rows at the back, and the round holes
for the rod are in front of them.

| Value | How to find it |
| --- | --- |
| `press` | The tightest slot that takes the end of the key with force, and holds it when shaken |
| `snug` | The tightest slot that takes the key by hand, and holds it when you turn the plate over |
| `sliding` | The tightest slot where the key slides through with a light push |
| `loose` | The first slot where the key has room to move |
| `hole_allowance_mm` | The tightest round hole that the rod passes through without force |

Each value is the number at the slot or hole, divided by 100. Slot 15 is 0.15 mm. Only `press` may be below 0, and no value may
be smaller than the one above it. [Printers](printers.md#print-the-calibration-plate) explains what the seven small feet are for.

Write your results into a file `printer.json` next to your models, with the size of your bed. `feruscad init --list` lists printers with
known bed sizes. With `--printer` instead of `--list` it writes the file for one of them, without any of the values above. Mark each number that you measured with `"source": "measured"`, because a plain number counts as [an estimate](printers.md#where-each-value-comes-from). These numbers are examples:

```json printer.json
{
  "format": "kit-printer",
  "version": 1,
  "name": "my printer, 0.4 mm nozzle, PLA",
  "bed_mm": { "width": 220, "depth": 220, "height": 250 },
  "fits_mm": {
    "press": { "value": 0, "source": "measured" },
    "snug": { "value": 0.05, "source": "measured" },
    "sliding": { "value": 0.15, "source": "measured" },
    "loose": { "value": 0.25, "source": "measured" }
  },
  "hole_allowance_mm": { "value": 0.15, "source": "measured" }
}
```

```sh
feruscad check bitstand.fcad
```

```text
printer "my printer, 0.4 mm nozzle, PLA" from printer.json, which lies beside the model
..
part stand: size (80.7mm, 18.45mm, 25mm), from (-40.35mm, -9.225mm, 0mm), volume 32531.498mm3, rough solid mass 40.3g
..
note nobody has measured these values of the printer, so they are defaults: first_layer.relief_mm, first_layer.height_mm [evidence: none]
..
ok, ..
```

The stand is narrower because the holes need less clearance now. The earlier files are therefore stale: run `export` again. Any value
you omit from the profile keeps its default, and the note names it. Every command uses this file automatically for the models in the same
folder, and says so in the first line. For another printer, nozzle or material, create another file and pass it with
`--printer other.json`.

## Export editable CAD or convert files

Editable CAD export (`--fcstd`, `--ipt`, `--sldprt`, `--f3d`, `--cad-part`, `--cad-history`) and CLI file conversion (`formats`, `inspect`, `convert`) require FerusCAD `0.3.0+` (check `feruscad --version`; if an older release is installed, [build from source](install.md#build-from-source)).

`export` can also write CAD files beside the slicer output: `--step` (AP214 by default, or `--step-schema ap242`), `--fcstd` (FreeCAD), `--ipt` (Inventor), `--sldprt` (SOLIDWORKS), and `--f3d` (Fusion 360).

```sh
feruscad export bitstand.fcad --step bitstand.step --step-schema ap242 --fcstd bitstand.FCStd
```

By default, `--cad-history allow-fixed` keeps editable parameters, sketches, and features where supported and falls back to numeric features or fixed surfaces in `--fcstd`, or to a checked fixed solid in `--ipt`/`--sldprt`/`--f3d` when every curved face is supported, reporting every loss. Parts with unsupported curved faces stop `--ipt`, `--sldprt`, and `--f3d` export without writing slicer or CAD files—use `--step` or `--fcstd` for those parts. Pass `--cad-history strict` to stop instead of falling back, and `--cad-part NAME` to select one part in a multi-part model (required for `--ipt` and `--sldprt` when a design has multiple parts; `--fcstd` and `--f3d` hold the whole design without it). See [freecad.md](freecad.md) and [convert.md](convert.md#editable-cad-export-from-fcad).

To convert existing CAD, mesh, or drawing files without writing `.fcad`, open [feruscad.com/convert](https://feruscad.com/convert/) (100% local in your browser) or use `formats`, `inspect`, and `convert` ([convert.md](convert.md)).

## Go on

- [quick.md](quick.md) explains a larger part line by line, with common mistakes and the calls that most parts need
- [recipes.md](recipes.md) has short programs to copy: lids, screw holes, hinges, letters, gears
- [convert.md](convert.md) covers browser and CLI CAD conversion, editable CAD export, and troubleshooting
- [language.md](language.md) is the full language reference
