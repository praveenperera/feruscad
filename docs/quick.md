# One page for most parts

A part is one text file that ends in `.fcad`. The `feruscad` command checks it, builds it and writes the files that a slicer opens.
Start by editing the model below. This page covers most parts, and the last section shows how to look up the rest.

## From nothing to a file

Install `feruscad` with a prebuilt installer from [install.md](install.md) (Linux, macOS, or Windows). Commands added in `0.3.0` (`convert`, `inspect`, `formats`, `check-toolpath`, `--cad-part`, `--cad-history`, `--ipt`, `--sldprt`, `--f3d`) require `feruscad --version` >= `0.3.0`, and `walls:`, `infill:`, `line_to_line`, `independent_parts`, `insert_step_driven`, `insert_step_threaded`, `with_removal`, `medium: .Wood`, `medium: .Anchor(..)`, `turned(.., around:)` on a direction and the `fit` commands need `0.4.0`. If an older release is installed, [build from source](install.md#build-from-source). Save the model below as `sensorbox.fcad` in any folder and run:

```sh
feruscad check sensorbox.fcad                    # builds and checks it without writing files
feruscad check sensorbox.fcad width=90mm vents=5 # test other sizes without editing the file
feruscad check sensorbox.fcad --ends             # test every input at both ends of its range
feruscad export sensorbox.fcad                   # run all checks, then write slicer and viewer files
```

The files go to `out/sensorbox`. Look at `pictures/overview.png` first (it marks overhangs and problems), open `viewer.html` in a browser for an offline 3D preview (orbit, build plate view, explode, cross-section), and open `sensorbox.3mf` in OrcaSlicer. For another slicer, use `plate-1.3mf` or individual STLs from `parts/`. A model with a failing check writes nothing.
For a quick look between edits, `feruscad look sensorbox.fcad --view iso --cut y=0` writes one PNG.
After any edit, `check` marks earlier exports stale, so `export` again before printing.

To also write CAD files from `export`, add `--step` (`--step-schema ap242` for AP242), `--fcstd`, `--f3d`, `--ipt`, or `--sldprt`. The first two hold the whole design, and the last two need `--cad-part NAME` for multi-part models. Default `--cad-history allow-fixed` keeps editable history where supported and falls back to numeric/fixed geometry only for supported faces (unsupported curved faces stop `--ipt`/`--sldprt`/`--f3d` export without writing files—use `--step` or `--fcstd` instead); `--cad-history strict` refuses any fallback. To convert existing CAD files locally in your browser or CLI, see [convert.md](convert.md) or [feruscad.com/convert](https://feruscad.com/convert/).

## A whole model

```fcad sensorbox.fcad
//! A box for a circuit board, with a lid and two holes for screws into a wall

/// Outside, along x
input width: Length = 70mm in 60mm..=200mm
/// Outside, along y
input depth: Length = 50mm in 40mm..=120mm
/// Outside, without the lid
input height: Length = 25mm in 15mm..=100mm
/// Number of ventilation slots
input vents: Int = 4 in 1..=5
/// How tight the lid sits
input fit: Fit = .Sliding

/// Thickness of the sides, the floor and the lid
let wall = 2mm
/// Radius of the vertical edges
let corner = 5mm

fn build() -> Result<Design> {
    // a block with a chamfer around its base, hollowed out and open at the top
    let block = rounded_rectangle(width, height: depth, radius: corner)?.extrude(height)?
    let block = block.chamfer(edges().beside(faces().facing(-Z)), size: 0.8mm)?
    let shell = block.shell(open: faces().facing(Z), wall)?

    // four posts for the board. They start inside the floor so everything merges into one body
    let (x, y) = (width / 2 - 8mm, depth / 2 - 8mm)
    let posts = for at in [(-x, -y), (x, -y), (-x, y), (x, y)] {
        let hole = circle(radius: printer.hole(2.5mm) / 2, at)?
        circle(radius: 3.5mm, at)?.with_holes([hole])?.extrude(8mm, on: level(wall / 2)?)?
    }
    let body = shell.join_all(posts)?

    // slots through the floor. The cutters extend past both faces, so no thin skin is left
    let slots = for i in 0..vents {
        let at = ((i - (vents - 1) / 2) * 4mm, 0mm)
        rounded_rectangle(width: 2mm, height: 12mm, radius: 1mm, at)?.extrude(wall + 2mm, on: level(-1mm)?)?
    }
    let body = body.cut_all(slots)?

    // screw holes from above, each with a countersink for the head
    let body = for x in [-width / 4, width / 4] with body = body {
        body.drill(at: (x, 0mm, wall), way: -Z, radius: 2mm, head: .Countersink(3.6mm, 90deg))?
    }

    // the lid has a lip that fits into the box, inset by the clearance the printer needs
    let inset = wall + printer.gap(fit)
    let lip = rounded_rectangle(width: width - 2 * inset, height: depth - 2 * inset, radius: corner - inset)?
    let plate = rounded_rectangle(width, height: depth, radius: corner)?
    let lid = plate.extrude(wall, on: level(height)?)?.join(lip.extrude(4mm, on: level(height - 3mm)?)?)?

    let base = part("box", body)?
    // modeled in its assembled position, printed upside down
    let lid = part("lid", lid, print: turn(180deg, around: X))?
    design(parts: [base, lid], fits: [fit_of(base, lid, fit, pulled: Z * 1mm)?])
}

/// The horizontal plane at a height
fn level(z: Length) -> Result<Plane> { plane(at: (0mm, 0mm, z), facing: Z) }
```

## What the lines do

- `//!` is a module doc comment that describes the file, and `///` is a doc comment for the item below it. Each `input` is a parameter
  with a default and an allowed range, which you can override on the command line. A `let` outside a function is a top-level constant
- `fn build() -> Result<Design>` is the entry point. It returns a `design`, which lists the `parts` and the `fits` between them
- **`?` follows any call that returns a `Result`**, which includes nearly every call that makes a shape. It unwraps the value, or
  propagates the error and stops the run. The last expression in a function is its return value and needs no `?`
- Shapes are immutable. `shell.join_all(posts)?` returns a new solid, and `let body = ..` binds it to a name. You can reuse a name
- `for .. { .. }` returns a list with one value per iteration, here the posts and the slots. `for .. with body = body { .. }` threads an
  accumulator value across iterations and returns the final one
- A drawing is a 2D profile. `extrude` turns it into a solid, upward from the ground plane or from the plane given as `on:`
- `faces().facing(Z)` selects the upward-facing faces, and `edges().beside(faces().facing(-Z))` selects the edges around the bottom.
  These selectors keep matching the right geometry when the inputs change
- `printer.hole(2.5mm)` returns the diameter to model so that the printed hole measures 2.5 mm, and `printer.gap(fit)` returns the
  clearance per side between two parts. Both come from your [printer profile](start.md#measure-your-printer), or from estimated defaults
  until you have one
- Model each part in its assembled position. `print:` rotates it into its print orientation
- `fit_of` checks the clearance between the box and the lid. The closed lid rests on the box with no gap, so `pulled` lifts it by 1 mm
  before measuring. If the printer needs no gap, draw both with the same size and ask for
  [`line_to_line`](feedback.md#line-to-line-fits-with-no-gap) instead

Use a [type with a condition](language.md#types-with-a-condition) for a bound that several functions share.
`type Wall = Length where value >= 0.8mm` lets a function take `wall: Wall`. Construct a value with `Wall(size)`, or declare
`input wall: Wall = 1mm in 0.8mm..=4mm` to check the thickness when the caller passes it in.

## Read the answer

```sh
feruscad check sensorbox.fcad
```

```text
printer with defaults, as no printer.json lies beside the model
part box: size (70mm, 50mm, 25mm), from (-35mm, -25mm, 0mm), volume 17875.328mm3, rough solid mass 22.2g
part lid: size (70mm, 50mm, 5mm), from (-35mm, -25mm, 22mm), volume 15910.377mm3, rough solid mass 19.7g
..
holds clearance:box+lid/0,0,1: 0.194528mm (should be from 0.18mm to 0.22mm) wanted 0.2 mm for a sliding fit, ..
..
ok, ..
```

- **Compare the sizes and volumes with your own estimate.** The lid is a plate of 70 x 50 x 2 mm and a lip of 65.6 x 45.6 x 3 mm. That is
  15974 mm3 before the corners are rounded, so 15910 is plausible. A missing hole shows up here
- `holds` means the check passed. **`warns` needs your judgment:** can this area print without supports? Is this wall thick enough? Files
  are still written, and the last line counts the warnings, as in `ok, with 2 warnings`
- `fails` and `not_clear` block the export. Fix the model instead of working around the check
- An `error` gives the line, the value it found and the value it expected. Most errors include a hint you can copy
- A `note` tells what nobody checked. This design has two parts and no `assembly_order`, so nothing proves that the lid can be put in place.
  For a mount, put the surrounding `reference` parts in the base and add [insertion steps](motion.md#the-order-of-assembly)
- Before handing over several parts, read [`procedure coverage:`](motion.md#procedure-coverage) even on exit 0.
  Check the base, ordered parts, omissions and short strokes against the intended sequence. Read the order verdict too
- Keep `check_fastener` for screws. Its standalone tool check counts the modeled screw itself and parts installed later
  as obstacles. For a screw modeled as `bolt`, use `without: [bolt]` and add any later parts to the list. Never exclude an obstacle already in place
- Add [`insert_step_driven`](motion.md#driven-screws-and-driver-swing) or `insert_step_threaded` for a tapped hole.
  Both reject `without` because `assembly_order` supplies the obstacles automatically.
  For service, add `with_removal` and verify the removal sequence
- For a multi-move path or a snap that flexes, use the supported Rust checks or tell the user what remains unchecked

No check knows whether a part is strong, or whether a hole is where you wanted it. Look at the picture to catch both.

## Traps

| You wrote | What happens | Write |
| --- | --- | --- |
| `depth: 30` | Refused: a length needs a unit | `depth: 30mm` |
| `cylinder(diameter: 8mm, ..)` | Refused: round shapes take a radius | `radius: 4mm` |
| `box(40mm, 30mm, 5mm)` | Refused: dimensions must be named arguments | `box(width: 40mm, depth: 30mm, height: 5mm, center: (0mm, 0mm, 0mm))?` |
| `box(..)` without a position | Refused: `box` needs `center`, and `cylinder` and `cone` need `at`, the center of the base | `at: (0mm, 0mm, 0mm)` |
| `rectangle(width, depth)` | Refused: a 2D drawing has `width` along x and `height` along y | `rectangle(width, height: depth)?` |
| `let b = ..` in a loop, to change the `b` outside | Refused: it shadows `b` inside the loop and leaves the outer `b` unchanged | `for x in places with b = b { .. }` |
| `body.moved(..)?` on a line of its own | Refused: the result is discarded | `let body = body.moved(..)?` |
| Two shapes with a small gap between them, or touching only along an edge | Refused: they are two separate bodies | Overlap them by 1 mm |
| A cutter that ends just below the surface | **No error (silent bug):** a thin skin closes the hole | Extend the cutter 1 mm past the surface |
| A cutter that misses the part | **No error (silent bug):** nothing is cut | Compare the volume and look at the picture |
| `drawing.extrude(10mm, on: FRONT)?` | It extrudes toward the front, along -y | Move the plane: `on: FRONT.moved((0mm, 10mm, 0mm))?` |
| `edges().beside(faces().facing(Z))` after holes are cut | It also selects the rims of the holes | Round first, then cut |

## Calls

These calls cover most parts. A name before a colon is the argument name, and you can omit any argument of type `Option`. `a.f(b)` and
`f(a, b)` are equivalent, so the first argument can go before the dot. Every call that returns a `Result` needs a `?`.

2D drawings are centered on the origin, or on `at`. A `Loop` is accepted wherever a `Drawing` is:

```calls
rectangle(width: Length, height: Length, at: Option<Point2>) -> Result<Loop>
rounded_rectangle(width: Length, height: Length, radius: Length, at: Option<Point2>) -> Result<Loop>
circle(radius: Length, at: Option<Point2>) -> Result<Loop>
regular(sides: Int, across: Length, at: Option<Point2>) -> Result<Loop>
polygon(corners: List<Point2>) -> Result<Loop>
path(from: Point2) -> Result<Path>
line(path: Path, to: Point2) -> Result<Path>
arc(path: Path, through: Point2, to: Point2) -> Result<Path>
close(path: Path) -> Result<Loop>
with_holes(drawing: Drawing, holes: List<Drawing>) -> Result<Drawing>
join(drawing: Drawing, other: Drawing) -> Result<Drawing>
cut(drawing: Drawing, other: Drawing) -> Result<Drawing>
offset(drawing: Drawing, distance: Length, join: Option<CornerJoin>) -> Result<Drawing>
moved(drawing: Drawing, by: Point2) -> Result<Drawing>
```

Solids:

```calls
extrude(drawing: Drawing, height: Length, on: Option<Plane>) -> Result<Solid>
revolve(drawing: Drawing, around: Axis, angle: Option<Angle>, on: Option<Plane>) -> Result<Solid>
box(width: Length, depth: Length, height: Length, center: Point3) -> Result<Solid>
cylinder(radius: Length, height: Length, at: Point3) -> Result<Solid>
cylinder_along(radius: Length, from: Point3, to: Point3) -> Result<Solid>
cone(bottom: Length, top: Length, height: Length, at: Point3) -> Result<Solid>
sphere(radius: Length, center: Point3) -> Result<Solid>
join(solid: Solid, other: Solid) -> Result<Solid>
cut(solid: Solid, other: Solid) -> Result<Solid>
join_all(solid: Solid, others: List<Solid>) -> Result<Solid>
cut_all(solid: Solid, tools: List<Solid>) -> Result<Solid>
moved(solid: Solid, by: Move) -> Result<Solid>
turn(angle: Angle, around: Axis) -> Move
mirror(through: Plane) -> Move
plane(at: Point3, facing: Direction) -> Result<Plane>
drill(solid: Solid, at: Point3, way: Direction, radius: Length, depth: Option<Length>, ..
fillet(solid: Solid, edges: EdgeChoice, radius: Length) -> Result<Solid>
chamfer(solid: Solid, edges: EdgeChoice, size: Length) -> Result<Solid>
shell(solid: Solid, open: FaceChoice, wall: Length) -> Result<Solid>
bounds(solid: Solid) -> Bounds3
volume(solid: Solid) -> Volume
```

Parts, fits and requirements. A gap is `.Press`, `.Snug`, `.Sliding`, `.Loose`, or a length such as `0.3mm`, and a `Part` is accepted
wherever a `FitSide` is:

```calls
hole(printer: Printer, diameter: Length) -> Length
gap(printer: Printer, fit: Fit) -> Length
part(name: Text, solid: Solid, print: Option<Move>, ..
clearance(first: FitSide, second: FitSide, gap: Gap, pulled: Option<Point3>, ..
line_to_line(first: FitSide, second: FitSide, within: Option<Length>, ..
rests_on(upper: FitSide, lower: FitSide, down: Option<Direction>, within: Option<Length>) -> Result<PartFit>
mass_at_most(part: Part, limit: Mass, density: Density) -> Result<Requirement>
assembly_order(base: List<Part>, steps: List<InsertStep>) -> Result<Requirement>
insert_step(part: Part, approach_direction: Direction, distance: Length) -> Result<InsertStep>
design(parts: List<Part>, fits: Option<List<PartFit>>, requirements: Option<List<Requirement>>) -> Result<Design>
```

- Directions are `X`, `Y`, `Z` and `-X`, `-Y`, `-Z`. The planes `GROUND`, `FRONT` and `SIDE` pass through the origin and face up, -y and x
- `sin`, `cos`, `min`, `max` and `abs` are built in. `polar(radius: 20mm, angle: 60deg)` returns a point on a circle
- Narrow `edges()` with `.along(Z)`, `.round()`, `.convex()`, `.concave()`, `.with_radius(3mm)` and `.beside(faces)`, and `faces()` with
  `.facing(Z)`, `.flat()`, `.cylinder()` and `.named("post")`
- `require width > 2 * wall, "the walls leave no room"` beside the inputs rejects invalid input combinations before anything is built.
  `ensure(gap > 1mm, "the holes are too close")?` does the same inside a function, for values the model computes first. `dbg(value)`
  prints a value and returns it

## Look up the rest

```sh
feruscad guide round edges      # search these docs for a task, a call or an error
feruscad guide how parts go together   # whether each part can be put in place
feruscad calls Drawing          # constructors and methods of a type
feruscad calls thread           # calls with this word in their name, then calls that mention it
feruscad explain no_edge_room   # what an error code means
feruscad guide fit coupon       # find the gap for a fit with a small test print
feruscad fmt sensorbox.fcad     # formats the file
```

[language.md](language.md) is the full language reference, with an example of nearly every feature. `models/` has complete models.
