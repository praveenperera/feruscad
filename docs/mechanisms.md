# Mechanisms

Parts that go together, with proof that they fit.

## Assemblies

An `Assembly` holds parts and groups of parts. Mates compute their positions, so you do not have to calculate where a lid goes.
Parts that screws or glue hold together move as one in a [rigid group](assemblies.md).

```rust
use feruscad::{Assembly, Direction, Mate, Part, Plane, Point3, Seat, Solid, faces, mm};

fn main() -> feruscad::Result<()> {
    // a tray with a pin on its floor, and a wheel that turns on the pin
    let floor = Solid::block(mm(60.0), mm(60.0), mm(4.0), Point3::ORIGIN)?;
    let pin = Solid::cylinder(mm(4.0), mm(12.0), Point3::ORIGIN)?;
    let tray = Part::new("tray", &floor.join(&pin)?)?;
    let hole = Solid::cylinder(mm(4.2), mm(8.0), Point3::new(mm(0.0), mm(0.0), mm(-1.0)))?;
    let wheel = Solid::cylinder(mm(20.0), mm(6.0), Point3::ORIGIN)?.cut(&hole)?;
    let wheel = Part::new("wheel", &wheel)?;

    // select the faces to mate
    let floor_top = Plane::facing(Point3::new(mm(0.0), mm(0.0), mm(2.0)), Direction::Z)?;
    let tray_solid = tray.bodies()[0].solid().clone();
    let top = tray_solid.find_face(&faces().on_plane(floor_top))?;
    let side = tray_solid.find_face(&faces().cylinder().with_radius(mm(4.0)))?;
    let wheel_solid = wheel.bodies()[0].solid().clone();
    let under = wheel_solid.find_face(&faces().facing(-Direction::Z))?;
    let bore = wheel_solid.find_face(&faces().cylinder().with_radius(mm(4.2)))?;

    let mated = Assembly::group("toy")?
        .with(Assembly::of(&tray)?)?
        .with(Assembly::of(&wheel)?)?
        .mated(
            &["tray"],
            &[
                Mate::concentric(&Seat::face(&tray, &side)?, &Seat::face(&wheel, &bore)?)?,
                Mate::distance(&Seat::face(&tray, &top)?, &Seat::face(&wheel, &under)?, mm(0.3))?,
            ],
        )?;
    // the wheel can only turn
    assert_eq!(mated.freedom_of("wheel")?, 1);

    // all parts keep a gap of 0.15 mm, and `parts` can be passed to a design
    let toy = mated.assembly();
    toy.check_clearance(mm(0.15), &[])?;
    assert_eq!(toy.parts()?.len(), 2);

    // larger than the actual gap
    let fault = toy.check_clearance(mm(0.25), &[]).unwrap_err();
    assert_eq!((fault.code.as_str(), fault.subject.as_str()), ("too_close", "tray, wheel"));
    Ok(())
}
```

- `Seat::face` and `Seat::edge` read a plane or an axis from a part. `Seat::plane`, `Seat::axis` and `Seat::point` take known
  geometry. A round face needs at least 12 facets around it
- `Mate::coincident` makes planes coplanar, or places a point on a plane, an axis or another point. `concentric` aligns two axes,
  `distance` keeps a gap, and `angle` is between the normals of two planes
- A distance from a plane is measured along its normal, so it can be negative
- Parts in `held` are fixed. So is everything that no mate moves, and a part of a group moves along with the group
- All mates are solved together, including in a loop. Where several positions satisfy them, a part ends near its initial one. `with_place` specifies an approximate
  initial position
- Contradictory mates are refused with the names of the two parts with the largest error. The solver
  can also miss a position that exists, especially in a loop. In that case, place the parts closer to their final positions
- `check_clearance` measures the faceted parts as printed, not the ideal surfaces. A facet lies up to 0.01 mm
  under a true cylinder and up to 0.02 mm under a true ball or ring, so two cylinders can be 0.02 mm farther apart than modeled and two balls
  0.04 mm. The facets of a hole extend into it by the same amount. Pairs that are meant to touch are named, and even those must not overlap

## Gears

Flanks are involutes, so gears turn evenly and a pair keeps its play over the whole turn. Sizes that cannot run are refused, and the error names
a size that works.

```rust
use feruscad::{FaultCode, Gear, GearOptions, PlanetaryOptions, StepDriveOptions, degrees, mm};

fn main() -> feruscad::Result<()> {
    // 20 teeth of 2 mm with 0.2 mm of play, and a wheel with twice as many
    let size = GearOptions::new(20, mm(2.0), mm(0.2));
    let small = Gear::external(&size, mm(6.0), Some(mm(5.0)))?;
    let large = small.mate(40, Some(mm(5.0)))?;
    let pair = small.mesh(&large)?;
    assert!((pair.center_distance - mm(60.0)).abs() < mm(1e-9));
    assert!(pair.gap > mm(0.18) && pair.contact > 1.2);
    let beside = large.solid().moved(pair.place)?;
    assert!(beside.bounds().low().x > mm(15.0));

    // a ring for the same gear, and a rack that it can drive
    let ring = small.ring_around(50, mm(3.0))?;
    small.mesh(&ring)?;
    small.rack(12, mm(4.0))?.assembly("lift")?.check_clearance(mm(0.15), &[])?;

    // a sun, three planets and their ring
    let slow = PlanetaryOptions::new([18, 18], 3, mm(1.5), mm(6.0), mm(3.0)).make(mm(0.2), None)?;
    assert!((slow.reduction - 4.0).abs() < 1e-9);

    // a wheel that advances by a sixth of a turn for each turn of the crank
    let steps = StepDriveOptions::new(6, mm(40.0), mm(5.0), mm(0.3)).make()?;
    assert!((steps.wheel_turn(degrees(360.0)) - degrees(-60.0)).abs() < degrees(1e-9));

    // too few teeth undercut the flanks, and `required` is the profile shift that prevents it
    let few = GearOptions::new(10, mm(2.0), mm(0.2));
    let fault = Gear::external(&few, mm(6.0), None).unwrap_err();
    assert_eq!(fault.code, FaultCode::Undercut);
    assert!(fault.required.is_some());
    Ok(())
}
```

- `backlash` is the gap on either side of a tooth, half of it taken off each gear. Printed gears need 0.1 to 0.3 mm
- `mesh` returns the position of the second gear, the smallest distance between both over a whole turn (`gap`), and the average number of teeth
  in contact (`contact`). From 1.2 on they run evenly, and below 1 they are refused
- `gap` applies to smooth teeth. Facets of helical teeth and of round corners reduce it by up to 0.02 mm
- `mate` makes a gear with the opposite helix, and `ring_around` a ring whose tips clear the roots of the gear inside
- A rim of less than 0.8 mm is refused, between the teeth and a hole as well as behind the teeth of a ring or rack
- `BevelOptions` is for intersecting axes, and `WormOptions` for a worm and its wheel. Both return a `GearDrive`: two parts, the position of the
  second one and how it follows. `StepDrive` holds its wheel still between the steps. Its pin ends
  one `gap` below the far side of the wheel, to clear a plate there, and a wheel that the pin would engage by less than 0.8 mm is refused
- `throated: true` in `WormOptions` extends the teeth of the wheel toward its faces, where they wrap around the worm in a round
  throat. At half its thickness the wheel stays the same, and the default wheel has straight tips. The flanks are those of a helical gear
  in both, so the teeth still have point contact, and such a wheel is inserted from the side of the worm and not along its own axis
- `PlanetarySetOptions` makes a planetary gear that prints fully assembled, with a gap between all gears. `part` returns it as one part with
  the number of separate pieces
- `Torque` on a sun estimates how much the teeth bend, to compare sizes. It does not guarantee that a printed tooth holds

## Motion

For the same checks in `.fcad`, see [motion.md](motion.md).

A `Motion` moves parts with one drive, such as the angle of a hinge, and proves that they do not collide. The proof covers the whole
range instead of sampled positions, so a thin part cannot pass through a thin wall unnoticed.

```rust
use feruscad::{
    Axis, Direction, FaultCode, Follow, Motion, Point3, Pushed, Solid, StepDriveOptions, degrees, mm,
};

fn main() -> feruscad::Result<()> {
    // a flap of 30 mm on an axis along y, and a shelf above it
    let flap = Solid::block(mm(30.0), mm(20.0), mm(2.0), Point3::new(mm(15.0), mm(0.0), mm(0.0)))?;
    let shelf = Solid::block(mm(10.0), mm(20.0), mm(2.0), Point3::new(mm(25.0), mm(0.0), mm(15.0)))?;
    let hinge = Axis { through: Point3::ORIGIN, direction: -Direction::Y };
    let open = |to: f64| {
        Motion::new(degrees(0.0), degrees(to))?
            .with_moving("flap", &flap, &[Follow::around(hinge)])?
            .with_still("shelf", &shelf)
    };
    open(20.0)?.check(mm(0.5))?;
    let fault = open(90.0)?.check(mm(0.5)).unwrap_err();
    assert_eq!((fault.code, fault.subject.as_str()), (FaultCode::Collides, "flap, shelf"));

    // the exact range, computed instead of guessed
    let way = flap.play_around(&[("shelf", &shelf)], hinge)?;
    assert!(way.travel > degrees(24.0) && way.travel < degrees(35.0));
    assert_eq!(way.stop.expect("the shelf is in the way").part, "shelf");

    // a sled slides on its table, and can touch it over the whole range
    let table = Solid::block(mm(100.0), mm(30.0), mm(4.0), Point3::new(mm(0.0), mm(0.0), mm(-2.0)))?;
    let sled = Solid::block(mm(10.0), mm(10.0), mm(4.0), Point3::new(mm(-40.0), mm(0.0), mm(2.0)))?;
    let slide = Motion::new(mm(0.0), mm(80.0))?
        .with_moving("sled", &sled, &[Pushed::along(Direction::X)])?
        .with_still("table", &table)?
        .with_touching("sled", "table", mm(0.0))?;
    slide.check(mm(0.2))?;
    slide.check_rest(&["table"], Direction::Z, mm(0.05))?;

    // drives provide their own motion, and accept your own parts too
    let steps = StepDriveOptions::new(6, mm(40.0), mm(5.0), mm(0.3)).make()?;
    let housing = Solid::block(mm(80.0), mm(4.0), mm(20.0), Point3::new(mm(20.0), mm(50.0), mm(10.0)))?;
    steps.motion(degrees(0.0), degrees(360.0))?.with_still("housing", &housing)?.check(mm(0.2))?;
    Ok(())
}
```

- The drive is an angle or a length. With an angle, a part follows by `Follow`: a turn by a ratio, or a slide by a length `per_turn`. With a
  length it follows by `Pushed`. A screw needs both moves, and a planet turns around its own axis first
- A positive turn is counterclockwise when the axis points at you. Around z, x goes to y. Around y, z goes to x
- `check` requires a gap, `closest` returns the smallest one, and `collisions` the first contact of every pair. A fault names both parts,
  the position, and the drive value
- `with_path` takes a function for a part whose movement is not a uniform turn or slide, such as a connecting rod. The function is sampled
  at 4,000 even steps of the range, and at more where it bends, and the part is followed to within 0.004 mm at those positions. The proof is
  for the path as sampled: a bump shorter than 1/1000 of the range can be missed, so give such a stretch its own `Motion`
  over a shorter range
- `with_assembly` adds all parts of an `Assembly` under their names
- Parts that slide on each other need `with_touching`, with the maximum depth by which they can overlap. That is proven over the whole range
  as well, and also for two parts that stand still or move alike. A rib thinner than this depth is never reported as too deep. `with_joined` is
  for glue, screws and press fits, and disables the comparison between the two
- `play_along` and `play_around` return how far a solid can move before another one stops it. It can slide along those that it touches
- `check_rest` lets loose parts sink onto each other and proves over the whole range that none climbs by more than you allow, and that
  each of them is always supported, however narrow a hole or a rib is. Parts move straight down. They do not tilt or roll, as the
  planets of a gearbox on its edge do. The climb is that of the facets. Each round part adds an error of up to 0.01 mm, and a ball or a
  ring up to 0.02 mm
- Parts are rigid. Forces and wear are not checked
- `GearDrive`, `StepDrive` and `PlanetaryGears` have a `motion` over the range that you specify, for your own parts next to them. The
  proof holds only for that range: a rack or a part on a wheel may hit something a turn later. `turn_for` returns the turn that
  moves a rack by a given distance, and `PlanetaryBase` sets whether the ring or the carrier is fixed. Their `check` proves only the gap of the teeth,
  for all of them
- `PlanetarySet::check` also proves that its teeth hold it together

### Motion in a design

A design can require a motion in the same way as a fit. The report then includes the measured gap, and no files are written if the check fails:

```rust
use feruscad::{Axis, Design, Direction, Exceptions, Follow, Motion, Part, Point3, Printer, Solid, degrees, mm};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let flap = Solid::block(mm(30.0), mm(20.0), mm(2.0), Point3::new(mm(15.0), mm(0.0), mm(0.0)))?;
    let wall = Solid::block(mm(2.0), mm(20.0), mm(20.0), Point3::new(mm(-4.0), mm(0.0), mm(10.0)))?;
    let (flap, wall) = (Part::new("flap", &flap)?, Part::new("wall", &wall)?);
    let hinge = Axis { through: Point3::ORIGIN, direction: -Direction::Y };
    let opens = Motion::new(degrees(0.0), degrees(90.0))?
        .with_part(&flap, &[Follow::around(hinge)])?
        .with_part(&wall, &[])?;
    let rules = vec![opens.keeps_clear(mm(0.5))?];
    let design = Design::new(&Printer::unmeasured(), vec![flap, wall], vec![], rules)?;
    let done = design.verify(&Exceptions::none())?;
    // motion:flap+wall: 2mm (should be at least 0.5mm) from 0deg to 90deg, flap and wall come closest at 90deg
    assert!(done.report().answers.iter().any(|a| a.id() == "motion:flap+wall"));
    Ok(())
}
```

- `with_part` adds a part of the design at its position in the finished object. A motion that has another solid under the name of a part is
  refused, so a proof always refers to the shape in the files
- `keeps_clear` requires a gap as `check` does, and `stays_down` limits the climb as `check_rest` does. Exceptions name them `motion:flap+wall` and
  `rest:sled+table/lying`
- `stays_down(&["base"], &[("standing", Direction::Z), ("on its back", Direction::Y)], mm(0.05))` checks each orientation in which the object is
  used, and returns an answer for each. `skips_rest("the planets roll")` skips that check, and its reason is a warning in the report
- Parts with a `press` fit in the design are joined in its motions, so they have to move alike. Use `with_touching` for two that slip
- `with_bent` gives a part another shape for one motion, such as a box whose latch is held open by a finger. Most of the part has to keep its
  position, and the bent section keeps its volume
- The report names the parts of the motion that are not in the design, such as a screw that you buy, and the parts of the design that are
  not in the motion

### How far a part can go

A design can also limit how far a part can move:

```rust,no_run
use feruscad::{Direction, Part, PartPlay, Reach, Requirement, SnapLatch, mm};

fn rules(lid: &Part, screw: &Part, front: &Part, latch: &SnapLatch) -> Result<Vec<Requirement>, feruscad::Fault> {
    Ok(vec![
        // the screw holds the lid. Without it the lid comes off, and shifts by at most 0.5 mm to the side
        PartPlay::along(lid, Direction::Z, Reach::AtMost(mm(1.0)))?.into(),
        PartPlay::along(lid, Direction::Z, Reach::Free)?.without(&[screw])?.into(),
        PartPlay::along(lid, Direction::X, Reach::Locked(mm(0.5)))?.without(&[screw])?.into(),
        // the report includes the force needed to pull it open
        latch.in_part(front),
    ])
}
```

- `Reach::Free` means that nothing stops the part: a slide takes it out of the object, and a turn completes a full circle. `AtMost` and `AtLeast` limit
  the distance, and `Locked` limits it in both directions, which returns two answers
- `PartPlay::around(part, axis, reach)` turns it. `with` names parts that move along, and `without` parts that were removed before. All others
  are fixed obstacles. A part held by a `press` fit cannot move without the other one
- It starts at its modeled position and moves straight or in a circle. A part that has to tilt on its way out does not count as free. Parts are rigid, so a
  snap fit stops where its hook meets the edge

### What counts as a collision

The proof treats these as collisions:

- Parts that must not touch: any distance below 0.0001 mm, and a part that lies entirely inside another one. That distance counts
  as contact from the start of the motion, so it does not matter whether a position was written as 0.3 or summed from 0.1 and 0.2. Only a gap
  between 0.00009 and 0.0001 mm can count as either. The gap that you require is a hard limit between the facets, which lie up to 0.01 mm
  inside round parts and up to 0.02 mm inside balls and rings
- Parts that move alike: anything that extends 0.02 mm deep into both
- Parts that are allowed to touch: anything that extends 0.02 mm deep into both. Anything thinner than that is contact, because facets of round parts
  extend into each other by about half as much. Something up to a tenth thinner can count as well
- A moving part in `play_along`, `play_around` and `PartPlay`: anything that extends 0.02 mm deep into both. An overlap just under that lets the part
  slide on. From there on, the proof covers overlaps of 0.026 mm and more. Overlaps between the two depths are looked for every 0.2 mm, or at 720 places on a
  long way, so a short one can be missed. The answer of `PartPlay` also has a `stop_depth`, which says
  [how deep the contact is](motion.md#whether-one-part-is-free). Faces that meet within 0.05 mm of the stop belong to it
- When two parts stay too close together for too long for the proof to separate them, the fault is `undecided` and names the drive value where this starts. This does not
  prove that they are free. A slightly larger gap helps
