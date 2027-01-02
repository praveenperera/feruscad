# Recipes

35 complete `.fcad` programs for common 3D-printed features. Copy the closest one and adapt it. If you are new to FerusCAD, start with [quick.md](quick.md).

Save any program below under its filename and check or export it:

```sh
feruscad check tray.fcad
feruscad export tray.fcad
```

Use `feruscad calls shell` to inspect any call's signature and arguments, or `feruscad guide round edges` to search from the terminal. Hardware dimensions for screws and magnets are common defaults—measure your parts first. Programs with `input file`, `font`, or `logo` read that asset from the same folder as the `.fcad` file.

- **Boxes and lids:** [a tray with round corners](#a-tray-with-round-corners), [a round box with a lid](#a-round-box-with-a-lid), [a lid that snaps on with clips](#a-lid-that-snaps-on-with-clips), [a small test piece of a joint](#a-small-test-piece-of-a-joint), [a lid that screws on](#a-lid-that-screws-on)
- **Screws, nuts and magnets:** [driven fastener access](#driven-fastener-access), [a hole for a flat head screw](#a-hole-for-a-flat-head-screw), [a hole for a cap screw](#a-hole-for-a-cap-screw), [pockets for a magnet and a nut](#pockets-for-a-magnet-and-a-nut), [a bolt and a nut](#a-bolt-and-a-nut), [hang it on a screw](#hang-it-on-a-screw), [a plate for a motor](#a-plate-for-a-motor)
- **Many of the same:** [rows of holes](#rows-of-holes), [holes in a circle](#holes-in-a-circle), [a honeycomb](#a-honeycomb), [a left and a right one](#a-left-and-a-right-one)
- **Round and bent shapes:** [turned from half of a section](#turned-from-half-of-a-section), [a round at the top, a bevel at the foot](#a-round-at-the-top-a-bevel-at-the-foot), [from square to round](#from-square-to-round), [a bent tube](#a-bent-tube), [a spring](#a-spring)
- **Strong, light, and easy to print:** [a bracket with a round inside](#a-bracket-with-a-round-inside), [a large hole from the side](#a-large-hole-from-the-side), [a slot below a bridge](#a-slot-below-a-bridge), [a light panel](#a-light-panel), [a limit for weight and size](#a-limit-for-weight-and-size), [longer than the bed](#longer-than-the-bed)
- **Letters, pictures and colors:** [a sign](#a-sign), [letters around a cup](#letters-around-a-cup), [a picture from an SVG file](#a-picture-from-an-svg-file), [two colors](#two-colors)
- **Parts that go together:** [a rail and a slide, put in place past a cabinet](#a-rail-and-a-slide), [a hinge with a pin](#a-hinge-with-a-pin), [two gears](#two-gears)
- **More from one file:** [two kinds of one part](#two-kinds-of-one-part), [a knob with a grip](#a-knob-with-a-grip), [change a part from a file](#change-a-part-from-a-file)

## Boxes and lids

### A tray with round corners

`shell` hollows out a block to the given wall thickness. The bottom fillet is larger than the wall, so the inner edge is rounded too.

```fcad tray.fcad
//! An open box that is rounded inside and outside

/// Along x
input width: Length = 80mm in 40mm..=200mm
/// Thickness of the walls and the floor
input wall: Length = 2mm in 1.2mm..=2.2mm

fn build() -> Result<Design> {
    let block = rounded_rectangle(width, height: 50mm, radius: 10mm)?.extrude(25mm)?
    // the bottom fillet is larger than the wall, so the inner edge is rounded too
    let block = block.fillet(edges().beside(faces().facing(-Z)), radius: 2.5mm)?
    let tray = block.shell(open: faces().facing(Z), wall)?
    design(parts: [part("tray", tray)?])
}
```

### A round box with a lid

Two cups fit over each other, and `fit_of` proves that the clearance between them matches the fit you ask for.

```fcad lid.fcad
//! A round box with a lid that goes over it

/// Outer diameter of the box
input across: Length = 50mm in 20mm..=150mm
/// How tight the lid sits
input fit: Fit = .Sliding

let wall = 2mm
let height = 30mm

fn build() -> Result<Design> {
    let outer = across / 2
    let box = cup(outer, height)?
    // the lid is a second cup, wider by the wall and the gap, and turned upside down
    let cap = cup(outer: outer + printer.gap(fit) + wall, height: 12mm)?
    let cap = cap.moved(turn(180deg, around: X))?.moved((0mm, 0mm, height + wall))?

    let box = part("box", box)?
    let lid = part("lid", cap, print: turn(180deg, around: X))?
    design(parts: [box, lid], fits: [fit_of(box, lid, fit, pulled: Z * 1mm)?, rests_on(lid, box)?])
}

/// A cylinder with a floor, open at the top
fn cup(outer: Length, height: Length) -> Result<Solid> {
    let room = cylinder(radius: outer - wall, height, at: (0mm, 0mm, wall))?
    cylinder(radius: outer, height, at: (0mm, 0mm, 0mm))?.cut(room)
}
```

### A lid that snaps on with clips

Two arms bend inward and their hooks jump into windows in the walls; **no check tells whether an arm bends far enough or breaks**, so print it and try.

```fcad snap.fcad
//! A box with a cover whose two arms snap into windows

enum Scene { Whole, TestPiece }
/// The whole box, or only a slice with both arms to try them
input scene: Scene = .Whole
/// Along x
input width: Length = 50mm in 30mm..=120mm

let wall = 2mm
let height = 30mm
/// Clearance between the cover and the box
let gap = 0.2mm
/// How far a hook stands out from its arm
let reach = 1mm
/// What use can take off a hook and the edge of its window, both together
let wear = 0.05mm

fn build() -> Result<Design> {
    let block = box(width, depth: 30mm, height, center: (0mm, 0mm, height / 2))?.named("outer")?
    let body = block.shell(open: faces().facing(Z), wall)?
    // makes room for the rounded roots of the arms
    let rim = edges().between(faces().facing(Z), faces().not(faces().named("outer"))).convex()
    let body = body.chamfer(rim, size: 1mm)?
    // one cutter goes through both walls
    let window = box(width: width + 2mm, depth: 8mm + 2 * gap, height: 5mm, center: (0mm, 0mm, 12.5mm))?
    let body = body.cut(window)?

    // side profile of one arm. Its hook is sloped below to slide in, and flat on top to hold
    let inner = width / 2 - wall - gap
    let side = [
        (inner - 1.6mm, height + 1mm),
        (inner - 1.6mm, 10mm),
        (inner, 11mm),
        (inner + reach, 13mm),
        (inner + reach, 15mm - gap),
        (inner, 15mm - gap),
        (inner, height + 1mm),
    ]
    let arm = polygon(side)?.extrude(8mm, on: FRONT.moved((0mm, 4mm, 0mm))?)?
    let plate = box(width, depth: 30mm, height: wall, center: (0mm, 0mm, height + gap + wall / 2))?
    let cover = plate.join_all([arm, arm.moved(turn(180deg, around: Z))?])?
    // arms crack first in a sharp corner at their root
    let cover = cover.fillet(edges().concave().beside(faces().facing(-Z)), radius: 1mm)?

    let body = part("body", printed(body)?)?
    let cover = part("cover", printed(cover)?, print: turn(180deg, around: X))?
    // the cover can move to one side by the gap, and wear and the nozzle take some off the edges
    let held = part_play(cover, along: Z, at_most: 0.5mm, deeper_than: gap + wear + printer.nozzle())?
    design(parts: [body, cover], fits: [clearance(body, cover, gap)?], requirements: [held])
}

/// All of a solid, or what a test piece keeps of it
fn printed(solid: Solid) -> Result<Solid> {
    match scene {
        .Whole => Ok(solid),
        .TestPiece => solid.common(box(width: width + 2mm, depth: 14mm, height: 80mm, center: (0mm, 0mm, 20mm))?),
    }
}
```

The report notes that this design has no `assembly_order`, and here none can help: an order moves rigid parts in straight lines, so it refuses arms that have to bend
past the wall as a collision. Leave the order out, and print the test piece first.

The roots of the arms are rounded, as a sharp inner corner there cracks first, and the rim of the box is beveled to make room for that. This box has no stop behind
its arms: press them in only as far as the hooks need, or the arms can stay bent. For a clip that is opened often by hand, add a stop.

**Hooks have to catch deep enough.** Each one reaches 0.8 mm under the edge of its window, which is `reach` less the gap. `deeper_than` asks for more than 0.65 mm: 0.2 mm that
the cover can move to the side, 0.05 mm of wear, and one line width of a 0.4 mm nozzle for edges that print less sharp than they are drawn. With `reach = 0.8mm` the check fails, and with a 0.6 mm nozzle
in the printer profile too. A hook that stands out more than 1 mm gets a warning, as its flat top may need supports. This length is for a latch that opens by hand, so it holds while nobody presses the hooks.
[Another length](motion.md#the-length-for-a-latch) is right for one that must never open. The check says nothing about force: open and close the test piece several times, pull on it, and see whether it still holds.

### A small test piece of a joint

Try a joint before you print the whole part. The box above has a scene for it, a slice of 14 mm with both arms and their windows:

```sh
feruscad export snap.fcad scene=TestPiece --out out/snap-test
```

It is the same joint, as `printed` cuts the slice out of the finished parts: the hooks, the windows and the gap are those of the whole box, and the same
checks of the gap and the depth of the hooks run in both scenes. For another joint:

- Add an `enum` with a scene for the test piece, build all parts as usual, and cut them with `common` as the last step. Never draw the joint a second time
- Keep what bends at its full length, with the wall or plate that it starts from
- Print it in the same orientation, with the same filament and settings as the whole part

### A lid that screws on

The thread ridges on the neck and in the lid interlock, and `most_reach` allows the small overhang of each ridge.

```fcad jar.fcad
//! A jar with a lid that screws on

/// Inner diameter of the neck
input across: Length = 40mm in 25mm..=80mm

/// Height of the jar, up to its rim
let height = 50mm
let wall = 2.4mm
/// Thread pitch
let pitch = 4mm

fn build() -> Result<Design> {
    let neck = across / 2 + wall
    let jar = cup(outer: neck, height)?.join(ridge(neck, inward: false)?)?

    // the lid is wider by the ridge plus 0.5 mm. It is modeled with 0.4 mm of air above the rim of the jar
    let inner = neck + 2mm
    let lid = cup(outer: inner + wall, height: 14mm)?.moved(turn(180deg, around: X))?
    let lid = lid.moved((0mm, 0mm, height + wall + 0.4mm))?
    // rotated by half a turn, so its ridge sits midway between two turns of the other one
    let lid = lid.join(ridge(inner, inward: true)?.moved(turn(180deg, around: Z))?)?

    let jar = part("jar", jar, most_reach: 1.6mm)?
    let lid = part("lid", lid, most_reach: 1.6mm, print: turn(180deg, around: X))?
    design(parts: [jar, lid], fits: [clearance(jar, lid, 0.4mm)?])
}

/// A cylinder with a floor, open at the top
fn cup(outer: Length, height: Length) -> Result<Solid> {
    let room = cylinder(radius: outer - wall, height, at: (0mm, 0mm, wall))?
    cylinder(radius: outer, height, at: (0mm, 0mm, 0mm))?.cut(room)
}

/// One and a half turns of the thread, 1.5 mm high, on a round wall
fn ridge(wall: Length, inward: Bool) -> Result<Solid> {
    let turns = thread_ridge(radius: wall, pitch, height: 1.5 * pitch, depth: 1.5mm, half_width: 1.3mm, crest: 0.4mm, inward)?
    turns.moved((0mm, 0mm, height - 9mm))
}
```

## Screws, nuts and magnets

### Driven fastener access

#### Install a driven screw

Use `assembly_order` to drive the bolt before fitting the cover. In the [driver swing example](motion.md#driven-screws-and-driver-swing),
`steps: [drive, close]` leaves room for the 12 mm driver. Use `insert_step_driven` for a clearance bore
or `insert_step_threaded` with `drive.thread_fit()?` for a tapped plate. For a bracket or insert, see
[installation among existing parts](motion.md#install-or-assemble-a-part-among-existing-ones).

#### Take apart for service and removal

The [service order](motion.md#service-order-and-how-to-remove-a-screw) passes with
`.with_removal(order: [cover, bolt])?`. Change only the list to `[bolt, cover]` and check again.
The cover blocks the driver even though it clears the bolt. Check [hand clearance and stepped tools](motion.md#hand-clearance-and-stepped-tools)
separately. For a cover that must tilt on the way out, see [multi-move paths](motion.md#tilt-and-multi-move-paths).

### A hole for a flat head screw

`drill` starts at `at` and cuts in the direction `way`, right through the part if you omit `depth`. `head` adds the countersink.

```fcad countersink.fcad
//! A plate with a hole for a flat head screw of 4 mm

/// Thickness of the plate
input thick: Length = 5mm in 3mm..=20mm

fn build() -> Result<Design> {
    let plate = box(width: 30mm, depth: 30mm, height: thick, center: (0mm, 0mm, thick / 2))?
    let hole = printer.hole(4.3mm) / 2
    let plate = plate.drill(at: (0mm, 0mm, thick), way: -Z, radius: hole, head: .Countersink(4.2mm, 90deg))?
    design(parts: [part("plate", plate)?])
}
```

### A hole for a cap screw

`.Counterbore` recesses the whole head.

```fcad capscrew.fcad
//! A block with a counterbored hole for a cap screw

/// Height of the block
input height: Length = 20mm in 10mm..=60mm

fn build() -> Result<Design> {
    let block = box(width: 24mm, depth: 24mm, height, center: (0mm, 0mm, height / 2))?
    // an M4 screw, whose head is 7 mm wide and 4 mm high
    let hole = printer.hole(4.3mm) / 2
    let head = printer.hole(7.4mm) / 2
    let block = block.drill(at: (0mm, 0mm, height), way: -Z, radius: hole, head: .Counterbore(radius: head, depth: 4.4mm))?
    design(parts: [part("block", block)?])
}
```

### Pockets for a magnet and a nut

`drill` with a `depth` makes a round pocket, and `pocket` cuts any drawing into a face.

```fcad magnet.fcad
//! A plate with a pocket for a round magnet and one for a nut

/// Diameter of the magnet
input magnet: Length = 8mm in 4mm..=20mm

let thick = 8mm

fn build() -> Result<Design> {
    let plate = box(width: 60mm, depth: 30mm, height: thick, center: (0mm, 0mm, thick / 2))?
    // 0.2 mm deeper than the magnet, which is 3 mm high
    let room = printer.hole(magnet) / 2 + printer.gap(.Snug)
    let plate = plate.drill(at: (-15mm, 0mm, thick), way: -Z, radius: room, depth: 3.2mm)?

    // an M4 nut is 7 mm across flats and 3.2 mm high, and its screw enters from below
    let nut = regular(sides: 6, across: 7mm + 2 * printer.gap(.Snug))?.moved((15mm, 0mm))?
    let plate = plate.pocket(faces().facing(Z).on_plane(GROUND.moved((0mm, 0mm, thick))?), nut, depth: 3.4mm)?
    let plate = plate.drill(at: (15mm, 0mm, 0mm), way: Z, radius: printer.hole(4.3mm) / 2)?
    design(parts: [part("plate", plate)?])
}
```

### A bolt and a nut

`threaded_rod` and `thread_cutter` take the same dimensions, so the nut fits the bolt.

```fcad bolt.fcad
//! A bolt with a hexagonal head, and its nut

/// Length of the thread
input length: Length = 20mm in 10mm..=60mm

let across = 12mm
let pitch = 1.75mm
/// Clearance per side between the bolt and the nut. The thread flanks are sloped, so half of it is left between them
let room = 0.4mm

fn build() -> Result<Design> {
    let hexagon = regular(sides: 6, across: 19mm)?
    // the thread starts 1 mm inside the head
    let rod = threaded_rod(diameter: across, pitch, length: length + 1mm, clearance: room)?.moved((0mm, 0mm, 6mm))?
    let bolt = hexagon.extrude(7mm)?.join(rod)?

    // same dimensions as the rod, so the two fit together
    let hole = thread_cutter(diameter: across, pitch, length: 10mm, clearance: room)?
    let nut = hexagon.extrude(10mm)?.cut(hole)?
    // four turns along the thread, where the nut fits
    let nut = nut.moved(Z * (6mm + 4 * pitch))?
    let bolt = part("bolt", bolt, most_overhang: 22mm * length)?
    let nut = part("nut", nut, most_reach: 1mm)?
    design(parts: [bolt, nut], fits: [clearance(bolt, nut, room / 2, within: 0.03mm)?])
}
```

### Hang it on a screw

The screw head goes in at the round opening, and the slot above holds it.

```fcad keyhole.fcad
//! A plate that hangs on the head of a screw

/// Diameter of the screw head
input head: Length = 8mm in 6mm..=12mm

fn build() -> Result<Design> {
    let opening = circle(radius: head / 2 + 0.5mm)?
    let slot = rounded_rectangle(width: 4.5mm, height: head + 12mm, radius: 2.2mm, at: (0mm, head / 2 + 3mm))?
    let keyhole = opening.join(slot)?
    let plate = rounded_rectangle(width: 40mm, height: 60mm, radius: 4mm)?.cut(keyhole)?
    design(parts: [part("plate", plate.extrude(3mm)?)?])
}
```

### A plate for a motor

The plate finds the screw holes in the motor's STEP file, so you do not copy any dimensions from a drawing.

```fcad motor.fcad
//! A mounting plate that takes its hole positions from the manufacturer's STEP file of a motor

/// The motor, from a file next to the model
input file: File = "motor.step"
/// Thickness of the plate
input thick: Length = 4mm in 3mm..=10mm

fn build() -> Result<Design> {
    let motor = file.read_step()?.body("motor")?.solid()?
    // the screw holes of the motor are 2.5 mm wide, for screws of 3 mm
    let holes = motor.find_features(features().holes().with_radius(1.25mm))?
    let screws = for hole in holes { circle(radius: printer.hole(3.2mm) / 2, at: (hole.at().x, hole.at().y))? }
    // the ring around the shaft is 22 mm wide
    let ring = circle(radius: 11mm + 0.3mm)?
    let plate = rounded_rectangle(width: 50mm, height: 50mm, radius: 4mm)?.with_holes([screws, [ring]].flat())?
    design(parts: [part("plate", plate.extrude(thick)?)?])
}
```

## Many of the same

### Rows of holes

Put all holes into one drawing and extrude it once.

```fcad perforated.fcad
//! A plate with rows of holes

/// Number of holes per row
input columns: Int = 7 in 1..=20
/// Number of rows
input rows: Int = 4 in 1..=20

/// Distance between hole centers
let pitch = 10mm

fn build() -> Result<Design> {
    let holes = for i in 0..columns {
        for j in 0..rows { circle(radius: 2.5mm, at: ((i + 0.5) * pitch, (j + 0.5) * pitch))? }
    }
    let (width, height) = (columns * pitch, rows * pitch)
    let outline = rounded_rectangle(width, height, radius: 3mm, at: (width / 2, height / 2))?
    let plate = outline.with_holes(holes.flat())?.extrude(3mm)?
    design(parts: [part("plate", plate)?])
}
```

### Holes in a circle

`polar` returns a point from its radius and angle.

```fcad flange.fcad
//! A round flange with screw holes in a circle

/// Number of screws
input screws: Int = 6 in 2..=12

fn build() -> Result<Design> {
    let holes = for i in 0..screws { circle(radius: printer.hole(5mm) / 2, at: polar(radius: 25mm, angle: 360deg * i / screws))? }
    let ring = circle(radius: 32mm)?.with_holes(holes)?.cut(circle(radius: 12mm)?)?
    design(parts: [part("flange", ring.extrude(5mm)?)?])
}
```

### A honeycomb

Every second row is offset by half a step, and `.turned(90deg)` rotates each hole so a corner points up.

```fcad honeycomb.fcad
//! A grille with hexagonal holes

/// Number of holes per row
input columns: Int = 6 in 2..=20
/// Number of rows
input rows: Int = 5 in 2..=20

/// Width of a hole across flats
let hole = 8mm
/// Distance between hole centers
let step = hole + 1.6mm

fn build() -> Result<Design> {
    // `regular` rests on a flat side, so a quarter turn points a corner up
    let one = regular(sides: 6, across: hole)?.turned(90deg)?
    let holes = for j in 0..rows {
        // every second row is offset by half a step
        for i in 0..columns { one.moved(((i + 0.5 * (j % 2)) * step, j * step * cos(30deg)))? }
    }
    let width = (columns + 0.5) * step + 6mm
    let height = (rows - 1) * step * cos(30deg) + hole + 10mm
    let middle = ((columns - 0.5) * step / 2, (rows - 1) * step * cos(30deg) / 2)
    let grille = rectangle(width, height, at: middle)?.with_holes(holes.flat())?
    design(parts: [part("grille", grille.extrude(3mm)?)?])
}
```

### A left and a right one

`mirror` returns the mirror image of the finished part, including all its features.

```fcad pair.fcad
//! Two feet, one for the left and one for the right side

/// Length of the foot
input length: Length = 60mm in 40mm..=120mm

fn build() -> Result<Design> {
    let outline = polygon([(5mm, 0mm), (length, 0mm), (length, 8mm), (13mm, 8mm), (5mm, 25mm)])?
    let right = outline.extrude(15mm)?.drill(at: (length - 8mm, 8mm, 7.5mm), way: -Y, radius: 2.1mm)?
    let left = right.moved(mirror(through: SIDE))?
    design(parts: [part("left", left)?, part("right", right)?])
}
```

## Round and bent shapes

### Turned from half of a section

Draw the right half of the cross-section with `path`, and `revolve` turns it around the axis.

```fcad sleeve.fcad
//! A knob revolved from half of its cross-section, with a hole for a shaft

/// Diameter of the shaft
input shaft: Length = 6mm in 3mm..=10mm

fn build() -> Result<Design> {
    let hole = printer.hole(shaft) / 2
    // x is the distance from the axis, and y the height
    let half = path(from: (hole, 0mm))?
        .line(to: (12mm, 0mm))?
        .line(to: (12mm, 4mm))?
        .arc(through: (10mm, 9mm), to: (12mm, 14mm))?
        .line(to: (12mm, 18mm))?
        .line(to: (hole, 18mm))?
        .close()?
    design(parts: [part("knob", half.revolve(around: Z, on: FRONT)?)?])
}
```

### A round at the top, a bevel at the foot

Select each edge by an adjacent face. The bevel at the bottom prints without supports.

```fcad oneend.fcad
//! A disk with a rounded top edge and a beveled bottom edge

/// Radius of the top edge
input round: Length = 3mm in 1mm..=6mm

fn build() -> Result<Design> {
    let disk = cylinder(radius: 18mm, height: 14mm, at: (0mm, 0mm, 0mm))?
    let disk = disk.fillet(edges().beside(faces().facing(Z)), radius: round)?
    let disk = disk.chamfer(edges().beside(faces().facing(-Z)), size: 1mm)?
    design(parts: [part("disk", disk)?])
}
```

### From square to round

`loft` blends from a drawing at the bottom to another one at the top.

```fcad adapter.fcad
//! A funnel that goes from a square opening to a round one

/// Diameter of the round opening
input across: Length = 20mm in 10mm..=30mm

let height = 40mm

fn build() -> Result<Design> {
    let outside = funnel(grow: 2mm, from: 0mm, to: height)?
    design(parts: [part("funnel", outside.cut(funnel(grow: 0mm, from: 0mm, to: height)?)?)?])
}

/// The shape between the square and the round opening, enlarged on every side by `grow`
fn funnel(grow: Length, from: Length, to: Length) -> Result<Solid> {
    let square = rounded_rectangle(width: 40mm + 2 * grow, height: 40mm + 2 * grow, radius: 4mm + grow)?
    let round = circle(radius: across / 2 + grow)?
    loft([section(square, on: level(from)?), section(round, on: level(to)?)])
}

/// The horizontal plane at a height
fn level(z: Length) -> Result<Plane> { plane(at: (0mm, 0mm, z), facing: Z) }
```

### A bent tube

`sweep` moves a drawing along a path, and `supports` asks the slicer to support the overhangs.

```fcad hose.fcad
//! A bent tube, open at both ends

/// Inner diameter of the tube
input bore: Length = 16mm in 6mm..=30mm

fn build() -> Result<Design> {
    let path = wire_bent([(0mm, 0mm, 0mm), (0mm, 0mm, 50mm), (60mm, 0mm, 50mm)], radius: 30mm)?
    let tube = circle(radius: bore / 2 + 2mm)?.with_holes([circle(radius: bore / 2)?])?.sweep(path)?
    design(parts: [part("tube", tube, supports: .Everywhere)?])
}
```

### A spring

`compression_spring` makes the shape, but no check knows how strong it pushes.

```fcad spring.fcad
//! A compression spring

/// Free length, without a load
input height: Length = 40mm in 25mm..=60mm

fn build() -> Result<Design> {
    let spring = compression_spring(wire: 2.4mm, coil: 20mm, turns: 6, rise: .Length(height), ends: .ClosedGround)?
    ensure(spring.free_length() > 1.3 * spring.solid_length(), "the spring has hardly any way to go")?
    design(parts: [part("spring", spring.solid()?, supports: .Everywhere)?])
}
```

## Strong, light, and easy to print

### A bracket with a round inside

Name two shapes before you join them, and `named_edges` finds the edge where they meet at every size.

```fcad shelfbracket.fcad
//! A bracket with a wall on a plate, and a fillet where they meet

/// Length of the wall
input width: Length = 60mm in 30mm..=200mm

fn build() -> Result<Design> {
    let plate = box(width, depth: 40mm, height: 5mm, center: (0mm, 0mm, 2.5mm))?.named("plate")?
    // starts 1 mm inside the plate so both merge into one body
    let wall = box(width, depth: 5mm, height: 36mm, center: (0mm, 17.5mm, 22mm))?.named("wall")?
    let bracket = plate.join(wall)?
    let foot = bracket.named_edges("wall".side(0, of: 4), "plate".end())?
    let bracket = bracket.fillet(foot, radius: 8mm)?
    design(parts: [part("bracket", bracket, print: turn(90deg, around: Y))?])
}
```

### A large hole from the side

The round hole gets a 45-degree roof, so no overhang is steep enough to need supports.

```fcad teardrop.fcad
//! A block with a large hole from the side that prints without supports

/// Diameter of the hole
input hole: Length = 14mm in 8mm..=40mm

fn build() -> Result<Design> {
    let radius = hole / 2
    // a square standing on its corner, whose upper sides leave the circle at 45 degrees
    let half = radius * sin(45deg)
    let roof = polygon([(0mm, 0mm), (half, half), (0mm, 2 * half), (-half, half)])?
    let outline = rectangle(width: hole + 16mm, height: hole + 20mm)?
    let block = outline.cut(circle(radius)?.join(roof)?)?
    // seen from the front, with the y axis of the drawing pointing up
    design(parts: [part("block", block.extrude(20mm, on: FRONT)?)?])
}
```

### A slot below a bridge

A flat roof between two walls up to 20 mm apart prints without supports, and the overhang check accepts it.

```fcad bridge.fcad
//! A rail with a slot underneath, whose roof is a short bridge

/// Width of the slot between its walls
input slot: Length = 12mm in 5mm..=20mm

fn build() -> Result<Design> {
    let rail = box(width: slot + 16mm, depth: 60mm, height: 20mm, center: (0mm, 0mm, 10mm))?
    let room = box(width: slot, depth: 62mm, height: 24mm, center: (0mm, 0mm, 0mm))?
    design(parts: [part("rail", rail.cut(room)?)?])
}
```

### A light panel

`infilled` fills a block with a lattice. The check warns about the closed hollows, because support material cannot be removed from them.

```fcad panel.fcad
//! A light panel: a lattice between two closed skins

/// Along x
input width: Length = 40mm in 20mm..=60mm

fn build() -> Result<Design> {
    let block = box(width, depth: 30mm, height: 15mm, center: (0mm, 0mm, 7.5mm))?
    let light = block.infilled(lattice(.Gyroid, period: 8mm, wall: 1mm)?, wall: 1.2mm, cell: 0.4mm)?
    design(parts: [part("panel", light)?])
}
```

```sh
feruscad check panel.fcad
```

```text
..
warns hollows:panel: 2 (should be at most 0) warning: sealed, so nobody sees them and no support can leave. ..
..
```

### A limit for weight and size

`mass_at_most` and `fits_in` are enforced at every size, and a `require` beside the inputs refuses invalid sizes before anything
is built.

```fcad light.fcad
//! A tray with limits on its weight and outer size, to fit a drawer

/// Along x
input width: Length = 80mm in 40mm..=150mm
/// Height of the walls
input height: Length = 20mm in 10mm..=45mm

require width <= 6 * height, "a tray that is so long needs higher walls"

fn build() -> Result<Design> {
    let block = box(width, depth: 60mm, height, center: (0mm, 0mm, height / 2))?
    let tray = part("tray", block.shell(open: faces().facing(Z), wall: 1.6mm)?)?
    let light = mass_at_most(tray, 60g, density: 1.24g/cm3)?
    design(parts: [tray], requirements: [light, fits_in(tray, (160mm, 70mm, 45mm))?])
}
```

### Longer than the bed

`split` cuts a part into pieces that fit on your printer, with holes for alignment pins that join them.

```fcad longrail.fcad
//! A rail that is longer than the bed, split into pieces with pins

/// Length of the whole rail
input length: Length = 600mm in 100mm..=1200mm

fn build() -> Result<Design> {
    let rail = box(width: length, depth: 40mm, height: 20mm, center: (0mm, 0mm, 10mm))?
    let joint: Joint = .Pins(diameter: 6mm, depth: 12mm, count: 2)
    let pieces = printer.pieces_for(length, joint)?
    let seams = rail.seams(along: X, pieces, joint)?
    design(parts: [split("rail", rail, seams)?])
}
```

## Letters, pictures and colors

### A sign

`draw` turns text into a drawing, and the plate width follows the text width.

```fcad nameplate.fcad
//! A plate with raised text on top and engraved text below it

/// The raised text
input text: Text = "Workshop" in 1..=16
/// Font for the letters. Copy a font file next to the model
input font: Font = "letters.ttf"

let thick = 3mm

fn build() -> Result<Design> {
    let words = font.draw(text, size: 14mm)?.centered()?.moved((0mm, 6mm))?
    let small = font.draw("No 7", size: 9mm)?.centered()?.moved((0mm, -8mm))?
    let plate = rounded_rectangle(width: words.bounds().width + 12mm, height: 36mm, radius: 4mm)?.extrude(thick)?
    // raised letters start inside the plate, and engraving cutters extend past its surface
    let plate = plate.join(words.extrude(1.8mm, on: level(thick - 1mm)?)?)?
    let plate = plate.cut(small.extrude(1.8mm, on: level(thick - 0.8mm)?)?)?
    design(parts: [part("plate", plate)?])
}

/// The horizontal plane at a height
fn level(z: Length) -> Result<Plane> { plane(at: (0mm, 0mm, z), facing: Z) }
```

### Letters around a cup

`skin_at` finds a place on the wall, and `raised` wraps the letters around it.

```fcad roundtext.fcad
//! A cup with text around its wall

/// Text on the cup
input text: Text = "TEA" in 1..=6
/// Font for the letters. Copy a font file next to the model
input font: Font = "letters.ttf"

fn build() -> Result<Design> {
    let cup = cylinder(radius: 35mm, height: 60mm, at: (0mm, 0mm, 0mm))?
    let cup = cup.cut(cylinder(radius: 32mm, height: 60mm, at: (0mm, 0mm, 3mm))?)?
    // a place on the front of the cup, with the letters upright
    let front = cup.skin_at(at: (0mm, -35mm, 30mm), up: Z)?
    let cup = cup.raised(font.draw(text, size: 16mm)?.centered()?, on: front, height: 0.6mm)?
    design(parts: [part("cup", cup)?])
}
```

### A picture from an SVG file

`read_svg` reads the drawing, and `scaled` enlarges it to the largest size the part allows.

```svg logo.svg
<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
  <path d="M5 35 L20 8 L30 26 L36 16 L55 35 Z"/>
  <circle cx="46" cy="9" r="5"/>
</svg>
```

```fcad logo.fcad
//! A coaster with a drawing from an SVG file engraved into it

/// The drawing, from a file next to the model
input logo: File = "logo.svg"
/// Diameter of the coaster
input across: Length = 90mm in 50mm..=150mm

fn build() -> Result<Design> {
    let drawing = logo.read_svg()?.drawing()?.centered()?
    // as large as possible with a 10 mm margin
    let size = drawing.bounds()
    let drawing = drawing.scaled((across - 20mm) / hypot(size.width, size.height))?
    let coaster = cylinder(radius: across / 2, height: 4mm, at: (0mm, 0mm, 0mm))?
    let coaster = coaster.cut(drawing.extrude(2mm, on: GROUND.moved((0mm, 0mm, 3mm))?)?)?
    design(parts: [part("coaster", coaster)?])
}
```

### Two colors

`inlaid` returns the button with a pocket and the star that fills it. Each part gets its own filament.

```fcad twocolors.fcad
//! A button with a star of a second color, flush with its face

/// Diameter of the button
input across: Length = 30mm in 20mm..=80mm

fn build() -> Result<Design> {
    let points = for i in 0..10 { polar(radius: across * if i % 2 == 0 { 0.4 } else { 0.17 }, angle: 90deg + 36deg * i) }
    let button = cylinder(radius: across / 2, height: 4mm, at: (0mm, 0mm, 0mm))?
    let top = button.skin_at(at: (0mm, 0mm, 4mm), up: Y)?
    let both = button.inlaid(polygon(points)?, on: top, depth: 0.8mm)?
    let white = filament(slot: 1, name: "white", color: rgb(240, 240, 240))?
    let red = filament(slot: 2, name: "red", color: rgb(200, 30, 30))?
    let button = part_of_bodies("button", [body("base", both.body, white)?, body("star", both.inlay, red)?])?
    design(parts: [button])
}
```

## Parts that go together

### A rail and a slide

Draw the rail once, and the slot is the same drawing offset by the gap on every side. The rail goes into a cabinet that is there already, so the
cabinet is a `reference`, and `assembly_order` proves that both parts can be put in place through its open front.

```fcad dovetail.fcad
//! A holder that slides onto a rail from the end, inside of a cabinet

/// Length of the rail
input length: Length = 40mm in 20mm..=100mm

fn build() -> Result<Design> {
    let gap = printer.gap(.Sliding)
    let tail = polygon([(-6mm, 3mm), (6mm, 3mm), (10mm, 9mm), (-10mm, 9mm)])?.drawing()
    let ground = box(width: 50mm, depth: length, height: 4mm, center: (0mm, 0mm, 2mm))?
    let rail = ground.join(along(tail, by: length)?)?
    // the slot is larger by the gap on every side, and the cutter extends past both ends
    let block = box(width: 50mm, depth: length, height: 10mm, center: (0mm, 0mm, 9mm + gap))?
    let holder = block.cut(along(tail.offset(gap)?, by: length + 2mm)?)?

    let rail = part("rail", rail)?
    let holder = part("holder", holder, print: turn(180deg, around: X))?

    // the back and the top of the cabinet. Nobody prints it, and it is open toward -y
    let back = box(width: 70mm, depth: 4mm, height: 30mm, center: (0mm, length / 2 + 4mm, 15mm))?
    let top = box(width: 70mm, depth: length + 6mm, height: 4mm, center: (0mm, 3mm, 30mm))?
    let cabinet = reference("cabinet", back.join(top)?)?
    // each part starts in front of the cabinet and goes straight along y
    let far = length + 20mm
    let order = assembly_order(base: [cabinet], steps: [insert_step(rail, Y, far)?, insert_step(holder, Y, far)?])?
    design(parts: [rail, holder, cabinet], fits: [clearance(rail, holder, .Sliding)?], requirements: [order])
}

/// Extrudes a drawing seen from the front into a bar along y, centered on the origin
fn along(drawing: Drawing, by: Length) -> Result<Solid> {
    drawing.extrude(by, on: FRONT.moved((0mm, by / 2, 0mm))?)
}
```

A base must have what is there before the first step. With `insert_step(holder, -Z, far)?` the design is refused, as the holder meets the cabinet on its way
down. Steps are straight moves of rigid parts. For screws, add [`check_fastener`](hardware.md#tool-access-and-room-for-a-screwdriver), and see
[how parts go together](motion.md#how-parts-go-together) for what no order can tell.

### A hinge with a pin

The knuckles of the two leaves alternate along the pin. The checks prove the gaps in the modeled position; they do not prove that the hinge turns.

```fcad hinge.fcad
//! A hinge of two leaves with a loose pin

/// Length along the axis
input length: Length = 50mm in 30mm..=120mm

/// Outer radius of the barrel
let barrel = 5mm
/// Radius of the pin
let pin = 2mm
/// Gap between two knuckles
let gap = 0.4mm

fn build() -> Result<Design> {
    let left = leaf([0, 2], way: -1)?
    let right = leaf([1], way: 1)?
    // the pin has a head and passes through all the knuckles
    let head = cylinder_along(from: (0mm, -3mm, barrel), to: (0mm, -gap, barrel), radius: 4mm)?
    let pin = cylinder_along(from: (0mm, -1mm, barrel), to: (0mm, length + 1mm, barrel), radius: pin)?.join(head)?

    let left = part("left", left)?
    let right = part("right", right)?
    let pin = part("pin", pin, print: turn(90deg, around: X), brim: .Width(5mm))?
    let fits = [clearance(left, pin, .Loose)?, clearance(right, pin, .Loose)?, clearance(left, right, gap)?]
    design(parts: [left, right, pin], fits)
}

/// A plate on one side of the axis, with some of the three knuckles
fn leaf(knuckles: List<Int>, way: Int) -> Result<Solid> {
    let plate = box(width: 20mm, depth: length, height: 3mm, center: (way * (barrel + 11mm), length / 2, 1.5mm))?
    let each = (length - 2 * gap) / 3
    let knuckles = for i in knuckles {
        let start = i * (each + gap)
        // an octagon instead of a circle, so it lies flat and has no overhangs
        let round = regular(sides: 8, across: 2 * barrel, at: (0mm, barrel))?
            .extrude(each, on: FRONT.moved((0mm, start + each, 0mm))?)?
        // from the axis into the plate
        round.join(box(width: 8mm, depth: each, height: 3mm, center: (way * 4mm, start + each / 2, 1.5mm))?)?
    }
    let hole = cylinder_along(from: (0mm, -1mm, barrel), to: (0mm, length + 1mm, barrel), radius: pin + printer.gap(.Loose))?
    plate.join_all(knuckles)?.cut(hole)
}
```

To prove that the pin can be put in past the other parts, add an [`assembly_order`](motion.md#the-order-of-assembly) with
`insert_step(pin, Y, length + 10mm)?`, as in [a rail and a slide](#a-rail-and-a-slide). It covers this straight move of a rigid pin and not how the hinge turns.

### Two gears

`mate` makes the second gear to match the first, and `mesh` returns the distance between their axes.

```fcad gears.fcad
//! Two gears that turn on the pins of a plate

/// Teeth of the larger gear
input teeth: Int = 30 in 20..=60

let bore = 6mm

fn build() -> Result<Design> {
    let small = gear(teeth: 18, module: 2mm, backlash: 0.2mm, thickness: 6mm, bore)?
    let large = small.mate(teeth, bore)?
    // proves that both gears turn, and gives the position of the second one
    let mesh = small.mesh(large)?
    let far = mesh.center_distance
    let up: Point3 = (0mm, 0mm, 3mm)

    let pins = for x in [0mm, far] { cylinder(radius: bore / 2 - printer.gap(.Loose), height: 10mm, at: (x, 0mm, 0mm))? }
    let plate = box(width: far + 16mm, depth: 16mm, height: 3mm, center: (far / 2, 0mm, 1.5mm))?.join_all(pins)?
    let plate = part("plate", plate)?
    let small = part("small", small.solid().moved(up)?)?
    let large = part("large", large.solid().moved(mesh.place)?.moved(up)?)?
    design(parts: [plate, small, large], fits: [rests_on(small, plate)?, rests_on(large, plate)?])
}
```

## More from one file

### Two kinds of one part

An `enum` lists the variants, and `match` picks the dimensions for each one.

```fcad kinds.fcad
//! A hook for one screw or for two

/// How the hook is attached
enum Hold { OneScrew, TwoScrews }

/// One screw or two
input hold: Hold = .OneScrew

fn build() -> Result<Design> {
    let height = match hold {
        .OneScrew => 30mm,
        .TwoScrews => 50mm,
    }
    let places = match hold {
        .OneScrew => [8mm],
        .TwoScrews => [-17mm, 17mm],
    }
    let holes = for y in places { circle(radius: printer.hole(4.3mm) / 2, at: (0mm, y))? }
    let plate = rounded_rectangle(width: 24mm, height, radius: 4mm)?.with_holes(holes)?.extrude(4mm)?
    // the hook starts 1 mm inside the plate
    let hook = cylinder(radius: 4mm, height: 20.5mm, at: (0mm, -5mm, 3mm))?
    // it widens at 45 degrees, which prints without supports
    let tip = cone(bottom: 4mm, top: 7mm, height: 3mm, at: (0mm, -5mm, 23mm))?
    design(parts: [part("hook", plate.join_all([hook, tip])?)?])
}
```

### A knob with a grip

`gripped` cuts finger grooves around the knob, and the flat side of the hole transmits the torque of the shaft.

```fcad knob.fcad
//! A knob with finger grooves and a hole for a D-shaft

/// Diameter of the knob
input across: Length = 24mm in 16mm..=60mm

fn build() -> Result<Design> {
    let knob = cylinder(radius: across / 2, height: 16mm, at: (0mm, 0mm, 0mm))?
    let knob = knob.chamfer(edges().beside(faces().facing(Z)), size: 1mm)?
    let side = knob.skin_at(at: (0mm, -across / 2, 8mm), up: Z)?
    let knob = knob.gripped(on: side, length: 10mm)?.solid
    // the shaft is 6 mm wide and has a flat, 4.5 mm from the opposite side
    let shaft = circle(radius: printer.hole(6mm) / 2)?.cut(rectangle(width: 10mm, height: 10mm, at: (0mm, 6.6mm))?)?
    let knob = knob.cut(shaft.extrude(12mm, on: GROUND.moved((0mm, 0mm, -1mm))?)?)?
    design(parts: [part("knob", knob)?])
}
```

### Change a part from a file

`read_stl` reads an existing part, and `resize_feature` widens one of its holes.

```fcad drilled.fcad
//! An existing part with one hole widened and two new ones

/// The part, from a file next to the model
input file: File = "bracket.stl"
/// New diameter of the center hole
input hole: Length = 8mm in 5mm..=12mm

fn build() -> Result<Design> {
    let given = file.read_stl(unit: .Millimeter)?.solid()?
    // the only round through hole
    let old = given.find_feature(features().holes().through())?
    let wider = given.resize_feature(old, radius: printer.hole(hole) / 2)?
    // from the top, wherever it is in the file
    let top = wider.bounds().high().z
    let middle = wider.bounds().center()
    let new = for x in [-20mm, 20mm] with new = wider {
        new.drill(at: (middle.x + x, middle.y, top), way: -Z, radius: printer.hole(3mm) / 2)?
    }
    design(parts: [part("bracket", new)?])
}
```
