# Screws, motors, bearings and springs

Standard hardware has built-in dimensions from its tables, so you do not need to look up the head diameter of an M4 screw. Each item provides a solid for
an assembly, and most provide the hole to cut for it. A checked screw or spring adds answers to the report, as a fit does.

## A screw that holds two parts

```fcad lid.fcad
//! A lid fastened to a base with two countersunk screws

fn build() -> Result<Design> {
    let s = screw(.Countersunk, .M3, 14mm)?
    let (lid_height, base_height) = (5mm, 18mm)
    // the hole is narrower below the lid, so that the screw cuts its thread there
    let hole = s.hole(grip: lid_height)?
    // a countersunk screw is measured from the top of its head, which is flush with the face
    let seats = for x in [-15mm, 15mm] { (x, 0mm, base_height + lid_height) }
    let holes = for at in seats { hole.moved(s.place(at, into: -Z)?)? }

    let outline = rectangle(width: 50mm, height: 20mm)?
    let top = outline.extrude(lid_height)?.moved(Z * base_height)?
    let lid = part("lid", top.cut_all(holes)?)?
    let base = part("base", outline.extrude(base_height)?.cut_all(holes)?)?
    let held = for at in seats {
        check_fastener(s, at: at, into: -Z, under: lid, last: base, medium: .Plastic)?
    }
    design(parts: [base, lid], fits: [rests_on(lid, base)?], requirements: held)
}
```

The solids of a screw are centered on the z axis with the head up. The origin is the point it is measured from: under the head, or at the top of a
countersunk head, whose `length` includes the head. `place` moves the solids there, and `seat_below` computes that placement from a point on the face.
`.SocketHeadCap`, `.ButtonHead` and `.HexBolt` get a counterbore, or sit on the face with `recessed: false`.

`check_fastener` returns these answers, each with its measured value, its limit and its position:

| ID | Requirement |
| --- | --- |
| `fastener:../head` | The head rests on its face with clearance around it, and does not protrude from its counterbore or countersink. `may_stand_out: true` allows it. A countersink has 90 degrees |
| `fastener:../hole` | The screw passes freely through all parts that it clamps, which are all except the one with the thread |
| `fastener:../thread` | The thread engagement is long enough: 1.5 diameters in plastic, 1 in metal, 2 in wood, and the full depth of an anchor, insert or nut. `thread: 5mm` sets another length. Plastic and metal must clear the screw core. Wood uses the pilot range below. A nut must fit in its pocket across the corners |
| `fastener:../tip` | The hole extends at least one pitch below the tip, or `tip_room`, and is nowhere too narrow for the screw. Otherwise the screw bottoms out before it clamps |
| `fastener:../wall` | 1.6 mm of material around the head, the hole and the thread, or `wall`. Around an insert it is the wall its manufacturer specifies, from 1.3 mm at M2 to 4.5 mm at M8 |
| `fastener:../floor` | 1.6 mm under the head, or `wall`, and the same below a hole that ends in the last part. Under a countersunk head it is measured at the edge of the hole, where the material is thinnest |
| `tool-access:..` | A hex key or a socket can reach the head in a straight line from 40 mm above it, or from `access`. The answer names each part in its way and where the obstruction starts |

- `under` is the part below the head and `last` the one with the thread. Both can be the same. Parts between them go into `through: [..]`
- The check does not support washers. Measure from the face below the washer, and use a screw whose thread is long enough with it
- The check measures the parts along straight lines from the axis of the screw, in 48 directions and at 12 heights of each zone. It can
  miss a slit that lies between them. It does not check the holding force of the screw, or whether the screw can reach its hole

### Wood and wall anchors

`medium: .Wood` and `medium: .Anchor(..)` need version `0.4.0`.

Suppose a 12 mm M3 socket head screw sits on a 4 mm plate with a 3.4 mm clearance hole.
With the screw measured from the underside of the head at `seat`, 8 mm of thread reach the panel.

For wood, the pilot diameter can range from **60% of the nominal screw diameter**
up to **the nominal diameter minus one thread pitch**, inclusive. For M3 this is
1.8–2.5 mm. For M4 it is 2.4–3.3 mm, so a 2.5 mm softwood pilot fits.
`insert_step_threaded` expects the standard thread hole because narrower softwood pilots can pass
`check_fastener` on its own yet exceed the assembly's thread overlap limit.
For the M3 example, model a 2.5 mm pilot hole 12 mm deep in a 20 mm wooden panel. Use
`check_fastener(s, at: seat, into: -Z, under: plate, last: panel, medium: .Wood)?`.
The default minimum engagement is **twice the nominal diameter**, or 6 mm here.
Use `thread:` to set another minimum. Choose the actual pilot and engagement for the screw and wood species.

For a wall anchor, model the wall as a reference part with a plain 6 mm bore 12 mm deep. Use
`check_fastener(s, at: seat, into: -Z, under: plate, last: wall, medium: .Anchor(hole: 6mm, depth: 8mm))?`.
Both dimensions must be positive and the bore must be at least as wide as the screw.
FerusCAD measures the 8 mm of embedment from the substrate entry face. It samples the bore
away from a chamfer or curved mouth and checks the bottom of the embedment.
By default the tip must reach that depth with thread up to the entry face or the underside
of a countersunk head that extends into the bore. A `thread:` override specifies the actual
thread overlap required within the same 8 mm. A through hole needs no floor below it.
For a hollow wall, count only the supported bore depth in the panel. The check does not model expansion behind it.

Both examples check head seating and flushness, clearance through the plate and any `through` parts,
wall and floor thickness, tip room and tool access. Anchor pull-out strength depends on the anchor
rating and substrate, such as drywall, masonry or a stud. Check the manufacturer's load and installation limits separately.

### Tool access and room for a screwdriver

For screwdriver access during assembly, put the modeled screw in an
[`assembly_order`](motion.md#the-order-of-assembly). For example, use
`insert_step_driven(bolt, screw_type, 25mm, at: seat, into: -Z, under: plate, last: plate, medium: .Metal, tool: .Round(4mm))?`.
The tool approaches from outside even if `access` is shorter than the distance to a
blocking part. The order supplies every obstacle. A driven step rejects `without`.

For a tapped hole use `insert_step_threaded` with the same arguments. Include
`drive.thread_fit()?` in `fits` for the overlap of the thread crests. Only the
threaded length may engage the last part. For a nut, insert or anchor use
`insert_step_driven`. Add `drive.with_handle(bar, turn: -90deg)?` to check a
handle in screw coordinates through approach, signed swing and withdrawal.
Positive angles turn counterclockwise looking down on the head.

Keep `check_fastener` for seating, engagement, wall thickness and a separate check
of the specified tool envelope. Its `tool-access:..` answer uses the following rules.

- All parts of the design count as obstacles for the tool, with the reference parts around it. `without: [cover]` excludes one that is installed later,
  and also the screw itself if the design has it as a part
- The default tool is a hex key, or a socket for a hex bolt. `tool: .Round(25mm)` is the handle of a screwdriver with a diameter of 25 mm
- `access: 100mm` asks for a straight way of that length above the head, for a longer tool
- It knows nothing about hands, or about a tool that comes at an angle. Whether the parts themselves can be put in place is another
  question, which [`assembly_order`](motion.md#how-parts-go-together) answers

## Brass inserts and nuts

```fcad insert.fcad
//! A cover on a post with a brass insert

fn build() -> Result<Design> {
    let s = screw(.SocketHeadCap, .M3, 10mm)?
    let insert = heat_set_insert(.M3)?
    let (cover_height, post_height) = (4mm, 14mm)
    let top = Z * post_height

    // the post has the width that the insert needs, and its hole is deep enough for the tip of the screw
    let post = cylinder(radius: insert.boss_diameter() / 2 + 0.4mm, height: post_height, at: (0mm, 0mm, 0mm))?
    let foot = rectangle(width: 24mm, height: 24mm)?.extrude(3mm)?
    let base = post.join(foot)?.cut(insert.hole(spare: 2mm)?.moved(top)?)?

    // the head rests on the cover
    let at = (0mm, 0mm, post_height + cover_height)
    let hole = s.hole(recessed: false)?.moved(s.place(at, into: -Z)?)?
    let cover = rectangle(width: 24mm, height: 24mm)?.extrude(cover_height)?.moved(top)?.cut(hole)?

    let (base, cover) = (part("base", base)?, part("cover", cover)?)
    let held = check_fastener(
        s, at: at, into: -Z, under: cover, last: base,
        medium: .HeatSetInsert(insert, grip: cover_height),
    )?
    design(parts: [base, cover], fits: [rests_on(cover, base)?], requirements: [held])
}
```

- `grip` is the distance from the measuring point of the screw to the top of the insert, or to the first face of the nut that the screw reaches. It
  starts below a countersunk head
- No standard covers heat-set inserts. The table has the common lengths of one manufacturer (ruthex) from M2 to M8, with their hole, knurls and
  required wall. Compare them with yours
- `nut(.M4).pocket(gap: 0.15mm, height: 4mm)?` is the pocket for a nut. `check_fastener` requires clearance around the nut and a face for it to pull against. A nut is
  thinner than the screw diameter, and holds over its full height

## Motors and bearings

```fcad motor.fcad
//! A plate for a NEMA 17 motor with clearance for its screws

fn build() -> Result<Design> {
    let motor = nema_motor(.Nema17, body: 34mm)
    let thick = 5mm
    let holes = motor.mount(plate: thick, fit: .Coarse)?
    let plate = rounded_rectangle(width: 50mm, height: 50mm, radius: 4mm)?.extrude(thick)?
    design(parts: [part("plate", plate.cut(holes)?)?])
}
```

- The width, the screws and the pilot of a motor follow NEMA ICS 16. The body and shaft lengths vary by manufacturer, so set `body`
  and `shaft`
- `ball_bearing("608")?` supports 608, 623 to 626, 6000 to 6004 and 6800 to 6805. `inner()`, `outer()` and `width()` return its dimensions

## Springs that buckle

```fcad spring.fcad
//! A base with a post for a long spring

fn build() -> Result<Design> {
    let spring = standard_spring(outer: 8mm, wire: 0.8mm, length: 40mm, turns: 12)?
    let foot = rectangle(width: 24mm, height: 24mm)?.extrude(4mm)?
    // the post leaves 0.3 mm to the coil, and the last 12 mm of the spring stay exposed
    let post = cylinder(radius: 2.9mm, height: 28mm, at: (0mm, 0mm, 4mm))?
    let base = part("base", foot.join(post)?)?
    design(parts: [base], requirements: [check_spring(spring, at: (0mm, 0mm, 4mm), on: base)?])
}
```

A compression spring that is more than 4 times as long as its mean coil diameter buckles sideways. `check_spring` looks for a
post inside it or a channel around it, and measures the longest section without either. A guide can be off the coil by a tenth of the coil's
diameter, or by `play`.

The space of the coil itself must be empty, so a post that is too wide or a channel that is too narrow fails. Only a flat face can
end that space, such as a cover that holds the spring under load. The check then uses the free length of the spring, and its coils must not touch.
`without: [part]` excludes the spring itself if the design has it as a part.

## In a Rust program

The Rust types are `Fastener`, `FastenerInstall`, `HexNut`, `Washer`, `HeatSetInsert`, `NemaMotor`, `BallBearing`, `StandardSpring` and
`SpringInstall`. An install converts to a `Requirement` of a `Design`.

```rust
use feruscad::{Fastener, FastenerKind, HoleFit, HoleOptions, MetricSize, mm};

fn main() -> feruscad::Result<()> {
    let screw = Fastener::new(FastenerKind::SocketHeadCap, MetricSize::M4, mm(16.0))?;
    assert_eq!(screw.head().height, mm(4.0));
    assert_eq!(MetricSize::M4.clearance_hole(HoleFit::Medium), mm(4.5));
    let hole = screw.hole(&HoleOptions::default())?;
    assert!(hole.volume() > screw.solid()?.volume());
    Ok(())
}
```

## Where the sizes come from

| Piece | Standard |
| --- | --- |
| Socket head cap, button head and countersunk screws | ISO 4762, ISO 7380-1 from M3 on, ISO 10642 |
| Hex bolts | ISO 4014, and ISO 4017 when `thread` goes up to the head |
| Nuts and washers | ISO 4032, ISO 7089 |
| Clearance holes, pitches | ISO 273, ISO 262 |
| Sockets | ISO 2725-1 for a drive of 6.3 mm |
| Motors | NEMA ICS 16 |
| Ball bearings | ISO 15 |

Sizes range from `.M2` to `.M10`, with `.M2_5` for M2.5. Heads and nuts use the maximum dimensions that their standard allows, so a real one has slightly more clearance. A real
countersunk head has no sharp edge and ends slightly below the face.
