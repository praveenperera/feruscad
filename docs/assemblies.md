# Rigid groups in assemblies

A bracket with its pin and its screws consists of several parts that move as one. A rigid group expresses this: its parts keep their positions relative to
each other, and a move of one part moves all of them. Parts that are positioned individually by mates go into a plain `assembly`.
[Gears, mates and motions](mechanisms.md) are covered separately.

## Groups in a model

```fcad carriage.fcad
//! A carriage with a post that slides over a rail as one group

/// Length along the rail
input length: Length = 80mm in 60mm..=120mm

fn build() -> Result<Design> {
    let rail = part("rail", box(width: length, depth: 20mm, height: 6mm, center: (0mm, 0mm, 3mm))?)?
    let base = part("base", box(width: 30mm, depth: 20mm, height: 6mm, center: (0mm, 0mm, 3mm))?)?
    // the post is glued onto the base
    let post = part("post", cylinder(radius: 6mm, height: 14mm, at: (0mm, 0mm, 0mm))?, place: Z * 6mm)?
    let carriage = rigid_group("carriage", parts: [base, post])?

    // the mate positions the post, and the base moves with it
    let foot = plane(at: (0mm, 0mm, 0mm), facing: Z)?
    let top = plane(at: (0mm, 0mm, 6mm), facing: Z)?
    let above = top.seat(of: rail).distance(foot.seat(of: post), gap: 6.3mm)?
    let mated = assembly("slide", parts: [rail], groups: [carriage])?.mated([above], held: [rail])?

    // the post can touch its base, and both keep their distance from the rail
    mated.assembly().check_clearance(least: 0.2mm)?
    design(parts: mated.parts()?)?.with_rigid_group(mated.rigid_group(carriage)?)
}
```

- `rigid_group("carriage", parts: [base, post], groups: [clamp], place: X * 5mm)?` binds each part at its own `place`. Groups in
  `groups` are bound the same way. Every name in a group must be unique, including the names of nested groups, and a group without a part is refused
- `group.move_group(turn(90deg, around: Z))?` rotates or moves the whole group from its current position. `group.parts()?` returns the parts in their positions, and
  `group.place_of(post)?` the position of one part
- A group goes into the `groups:` of an `assembly`, next to other assemblies. In a mate, a seat of any part in the group moves the whole group, and so does a
  seat of the group itself: `foot.seat(of: carriage)`. Listing one of its parts in `held:` holds the rest too
- Mates that would move two parts of one group relative to each other are refused with the code `torn`. Mates that agree with the group are accepted
- `mated.rigid_group(carriage)?` is the group in the position that the mates gave it
- `design(..)?.with_rigid_group(group)?` records in the design which parts belong together

## What is checked in a group

| Check | Two parts of one group | All other pairs |
| --- | --- | --- |
| `assembly.check_clearance(least: 0.2mm)?` | can touch, and must not overlap | keep the gap, unless `touching` names them |
| `assembly.check_inter_group_clearance(least: 0.2mm)?` | not checked | the same |
| `group.check_clearance(least: 0.2mm, touching: [pair(base, post)])?` | keep the gap, unless `touching` names them | are not in the group |

Use the second one for a pin that is pressed into its plate and overlaps it on purpose. Grouping never exempts two different groups, or a group and a loose part,
from the gap. Check the fit of a pressed pair in the design, as in `base.press(post)?`.

## Groups in Rust

```rust
use feruscad::{
    Assembly, Direction, FaultCode, Mate, Motion, Part, PartPlay, Plane, Point3, Pushed, Reach, Requirement, RigidGroup,
    Seat, Solid, mm,
};

/// A box by its size and center, in mm
fn boxed(name: &str, [x, y, z]: [f64; 3], [a, b, c]: [f64; 3]) -> feruscad::Result<Part> {
    Part::new(name, &Solid::block(mm(x), mm(y), mm(z), Point3::new(mm(a), mm(b), mm(c)))?)
}

fn main() -> feruscad::Result<()> {
    // a base with a post, and a wall with an overhanging lip that blocks the post
    let base = boxed("base", [10.0, 10.0, 4.0], [0.0, 0.0, 2.0])?;
    let post = boxed("post", [2.0, 2.0, 6.0], [0.0, 0.0, 7.0])?;
    let wall = boxed("wall", [4.0, 10.0, 10.0], [30.0, 0.0, 13.3])?;
    let rail = boxed("rail", [80.0, 10.0, 4.0], [0.0, 0.0, -2.0])?;
    let carriage = RigidGroup::new("carriage")?.with_parts([&base, &post])?;

    // a mate of one part positions the whole group 0.3 mm above the rail
    let ground = Plane::facing(Point3::ORIGIN, Direction::Z)?;
    let above = Mate::distance(&Seat::plane("rail", ground), &Seat::plane("post", ground), mm(0.3))?;
    let mated = Assembly::group("slide")?
        .with(Assembly::of(&rail)?)?
        .with(Assembly::of(&wall)?)?
        .with_rigid_group(&carriage)?
        .mated(&["rail"], &[above])?;
    let slide = mated.assembly();
    slide.check_clearance(mm(0.2), &[])?;
    let carriage = slide.rigid_group("carriage")?;

    // the base passes below the lip, and the post hits it after 27 mm
    let push = |far: f64| {
        Motion::new(mm(0.0), mm(far))?
            .with_group(&carriage, &[Pushed::along(Direction::X)])?
            .with_part(&rail, &[])?
            .with_part(&wall, &[])
    };
    push(25.0)?.check(mm(0.2))?;
    let fault = push(40.0)?.check(mm(0.2)).unwrap_err();
    assert_eq!((fault.code, fault.subject.as_str()), (FaultCode::Collides, "post, wall"));

    // the travel, as a number and as a design requirement
    let play = carriage.play_along(&[&rail, &wall], Direction::X)?;
    let stop = play.stop.expect("the lip");
    assert_eq!((stop.member.as_str(), stop.part.as_str()), ("post", "wall"));
    assert!((play.travel - mm(27.0)).abs() < mm(0.01));
    let _held: Requirement = PartPlay::group_along(&carriage, Direction::X, Reach::AtMost(mm(28.0)))?.into();
    Ok(())
}
```

- `group.moved(by)?` continues from the current position of the group, and `with_place` sets a new one. The positions within the group never change, so repeated moves
  do not accumulate drift
- `Motion::with_group` gives all parts of a group the same moves, and `with_fixed_group` none. The parts are joined, so the motion does not compare
  them with each other. Each of them is proven against everything else over the whole range. `with_assembly` does the same for the
  groups in an assembly, and naming one part of a group in `moving` moves the group. If you name two parts of one group, they must have the same moves. Otherwise the
  call is refused with `torn`
- `play_along` and `play_around` return how far a group can move, which of its parts is stopped and by what. Exclude the parts of the group from the obstacles
- `PartPlay::group_along` and `group_around` are the corresponding design requirements. `with_group` moves a group along with a part, and `without_group` excludes
  one that was removed first
- `Design::with_rigid_group` compares the group with the parts of the design. It refuses a group in a different position, and a requirement that moves only
  some parts of the group. A motion of the design must have all parts of the group or none, and treats them as one even if it does not join them itself.
  `Design::rigid_groups` returns the groups, and `member_names` their parts. Groups change the digest only of designs that use them
- Each step in `assembly_order` inserts one part. A group with two or more members must stay entirely in the base or entirely outside the order.
  Inserting one member alone gives `torn`
- `RigidGroup::of` takes all parts and groups at once, and `RigidGroup::new` starts empty so that you can add them. A group without a part is refused wherever it is used

## Insertion, tool access and removal in .fcad

Use the same named parts for the [driven step](hardware.md#tool-access-and-room-for-a-screwdriver)
and the [service order](motion.md#service-order-and-how-to-remove-a-screw).
For a plate tapped at the origin, a modeled screw and a cover, the end of
`build` can read as follows.

```text
let drive = insert_step_threaded(bolt, screw_type, 24mm, at: (0mm, 0mm, 0mm),
    into: -Z, under: plate, last: plate, medium: .Plastic, tool: .Round(4mm))?
let tighten = drive.with_handle(bar, turn: -90deg)?
let close = insert_step(cover, -Z, 32mm)?
let order = assembly_order(base: [plate], steps: [tighten, close])?
    .with_removal(order: [cover, bolt])?
design(parts: [plate, bolt, cover], fits: [drive.thread_fit()?], requirements: [order])
```

Removing the bolt first leaves the cover in the driver's path. Change the removal
order to test that alternative. An exclusion on a separate `check_fastener`
cannot change either path. The project stores the handle geometry, signed turn,
driver dimensions and part sequence for the next rebuild.

## Insertion, tool access and removal in Rust

Use `AssemblyOrder` as a design requirement. Put the parts that stay in place in the base.
For each insertion, the obstacles are the base and the earlier steps. For removal, they
are the parts still in place. The first blocked step ends the check.

```rust
use feruscad::{AssemblyOrder, Design, Direction, FastenerInstall, InsertStep, Part,
    Printer, Solid, degrees, mm};

fn service(plate: &Part, bolt: &Part, cover: &Part, install: FastenerInstall,
           handle: &Solid) -> feruscad::Result<Design> {
    let seated = install.clone().without(&[bolt, cover])?;
    let (drive, fit) = InsertStep::threaded(bolt, install, mm(30.0))?;
    let tighten = drive.with_handle(handle, degrees(-60.0))?;
    let close = InsertStep::new(cover, -Direction::Z, mm(40.0))?;
    let order = AssemblyOrder::new(&[plate], vec![tighten, close])?
        .with_removal(&[cover, bolt])?;
    Design::new(&Printer::unmeasured(), vec![plate.clone(), bolt.clone(), cover.clone()],
                vec![fit], vec![seated.into(), order.into()])
}
```

- Use the placed screw from `install.solid()?` for the bolt. For a direct thread
  in plastic, metal or wood, cut the standard thread hole with
  `screw.hole(&options)?` at the seat. Set
  `options.grip` to the length of the clearance section, for example
  `Some(mm(8.0))` for an M3 × 16 screw with 8 mm of thread engagement.
- `InsertStep::threaded` returns the step and a `PartFit::press_by` for the bolt
  and the last part of the stack. Include that fit in the design. It accounts
  for the radial overlap of the modeled thread crests with the standard thread
  hole, 0.25 mm for M3. The static overlap check uses this fit for the pair.
  During insertion and removal, only the threaded length gets the allowance
  against the thread owner. The head and any plain shank keep the usual
  0.02 mm limit, even at a ledge on that same part. For a nut, insert,
  anchor or clearance hole, use `InsertStep::driven` without a direct thread fit.
- Supply the step with the installation without exclusions. The order determines
  which parts are present. For the separate seat, engagement, wall and tool checks,
  use a copy that excludes the bolt itself and parts fitted later, here the cover.
- The tool envelope comes from `FastenerRules`. It represents a hex key, socket or round
  driver. The check slides it from outside to the seated head. For an offset handle,
  give its solid in screw coordinates with +Z out of the head. The check sweeps the
  handle along the approach, through the specified turn, then out at the final angle.
  Positive angles are counterclockwise as seen from above the head. Removal retraces
  this path. For each sweep the check reports the first confirmed collision,
  measured outward from the head for straight tool access or from the start
  angle for a turn. If no collision is confirmed and a pair is unresolved,
  the answer is `NotClear`. The check covers one stroke. It does not model
  hands, thread engagement, torque or a tool moving with a turning screw.
- Name every inserted part once in `with_removal`. Each part leaves along its insertion
  line. The report identifies the first obstacle encountered outward from the seat.
  The removal sequence is part of the answer ID, such as `/remove:cover+bolt`.
  One design can check two removal sequences for the same insertion order.
  A different order can trap a part or block the tool even if insertion succeeded.
- A driven step or a removal sequence requires the complete design. Each straight path
  extends at least far enough to clear the projection of all obstacles on the approach
  axis. A short distance cannot conceal a trapped start. Plain insertion orders retain
  their stated distances and warnings.
- The assembly answer uses bounded evidence for the faceted sweeps. The part paths use
  the existing 0.02 mm penetration threshold and press-fit allowances. Tool sweeps
  require separation. Missing geometry, omitted parts or an unresolved sweep give
  `NotClear`. Playback shows only the declared insertions.

## Check the positions of a mechanism

Use one motion for the entire drive range. Add `keeps_clear` for the path and
`stays_down` for continuous support in each required orientation. Add an
`aligns_at` requirement for each index and a `play_at` requirement for each position
where travel or retention matters.

```rust
use feruscad::{Angle, Direction, Motion, Part, PartPlay, Point3, Reach, Requirement, degrees, mm};

fn index(motion: &Motion<Angle>, wheel: &Part, mark: Point3, beam: Point3)
    -> feruscad::Result<Vec<Requirement>> {
    let capture = PartPlay::along(wheel, Direction::Z, Reach::Locked(mm(0.5)))?;
    Ok(vec![
        motion.keeps_clear(mm(0.2))?,
        motion.aligns_at(degrees(90.0), wheel, mark, beam, mm(0.1))?,
        motion.play_at(degrees(90.0), capture)?,
    ])
}
```

The mark is a point in the part's own coordinates. The target is a world point.
The report gives the driven point and its distance from the target. The check rounds
both the distance and the tolerance to six decimal places in mm before comparison.
The drive position and local coordinates identify the mark, so several marks
can share a position. Asking
twice about the same mark there gives `asked_twice`. An index on a
rigid analytic track has exhaustive evidence for that one position. The caller
identifies the feature that the mark represents.

For play, include exactly the design parts in the motion. The check moves each part
to its driven pose, then applies the usual play rule along a world direction or about
a world axis. A press fit holds while both displacements agree to within 0.02 mm
across both solids. If the motion permits more relative movement, the check uses
the driven geometry. Use `AtLeast` for required travel, `AtMost` for a stop and `Locked`
for retention in both directions. A lock tests geometric holding with the drive
off and the other parts fixed. It does not establish holding force, friction or
stability under load. An unresolved initial overlap cannot count as a stop.

Play retains its usual evidence at that position. Interpolated paths limit both
checks to sampled evidence. Neither check covers positions between the ones you
specify. See [motion certificates](motion-certificates.md) for replay of continuous
clearance and chained paths.
