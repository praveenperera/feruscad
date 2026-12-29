# Play and displacement

A gap in a model assumes that the parts are exactly where they are drawn. A worn bearing, a shaft that is off-center in its bore and an arm that sags
all reduce it. These checks determine whether the gap still holds at every position the parts can reach.

## In a model

```fcad
//! A plate with a hole, and a shaft with play in it

/// Radial play of the shaft in its bearing
input worn: Length = 0.1mm in 0mm..=0.4mm

fn build() -> Result<Design> {
    let hole = cylinder(radius: 4mm, height: 20mm, at: (0mm, 0mm, -10mm))?
    let plate = part("plate", box(width: 30mm, depth: 30mm, height: 6mm, center: (0mm, 0mm, 0mm))?.cut(hole)?)?
    let shaft = part("shaft", cylinder(radius: 3.5mm, height: 20mm, at: (0mm, 0mm, -10mm))?)?

    // the shaft shifts in its bearing, and its load pulls it to the right
    let bearing = Z.bearing_play(radial: worn)?
    let pull = load_displacement((0.05mm, 0mm, 0mm))?
    let loose = play_of([shaft], sources: [bearing, pull])?

    let clear = [plate, shaft].keeps_clear_with_play(least: 0.2mm, play: [loose])?
    design(parts: [plate, shaft], requirements: [clear])
}
```

- `bearing_play` is a part that shifts by up to `radial` in any direction perpendicular to an axis and by up to `axial` along it, either way. With `tilt` it also
  tilts, around the point that defines the axis
- `shaft_clearance` is a shaft in a bore, with the `gap` on each side of it. The `length` of the bore determines how far it can tilt
- `load_displacement` shifts a part by up to a given amount in one direction, and `load_displacement_between` from a `least` to a `most` along each axis
- `play_of` combines them for the parts that move together, such as a shaft with its wheel
- `check_play_clearance` does the same for an `assembly`, and stops the model if the gap is not proven
- Use Rust to check play over the full range of a [motion](motion.md)

## In Rust

```rust
use feruscad::{
    Basis, BearingPlay, Direction, LoadDisplacement, Motion, PlayEnvelope, PlayEvidence, Point3, Pushed, ShaftClearance, Solid,
    Verdict, degrees, mm,
};

fn main() -> feruscad::Result<()> {
    let block = |x, y| Solid::block(mm(4.0), mm(4.0), mm(4.0), Point3::new(mm(x), mm(y), mm(0.0)));
    // a slider moves 20 mm to the right past a post, with a gap of 0.5 mm
    let slider = block(0.0, 0.0)?;
    let passes = Motion::new(mm(0.0), mm(20.0))?
        .with_moving("slider", &slider, &[Pushed::along(Direction::X)])?
        .with_still("post", &block(10.0, 4.5)?)?;

    // 0.1 mm of play on its rail, and up to 0.05 mm of spring deflection toward the post
    let rail = ShaftClearance::radial_gap(Direction::X, mm(0.1))?;
    let spring = LoadDisplacement::toward((mm(0.0), mm(0.05), mm(0.0)))?;
    let fine = passes.clone().with_play("slider", [rail.into(), spring.into()])?;
    let found = fine.check(mm(0.2))?;
    assert!(matches!(found, PlayEvidence::Proven { .. }));

    // with a rail worn by 0.6 mm, it hits the post on the way
    let worn = ShaftClearance::radial_gap(Direction::X, mm(0.6))?;
    let found = passes.with_play("slider", worn)?.evidence(mm(0.2))?;
    assert_eq!(found.verdict(), Verdict::Fails(Basis::Sampled));
    if let PlayEvidence::Collides { at_drive, off_center_pose, .. } = found {
        assert!(at_drive.is_some_and(|at| (at.value - 6.0).abs() < 0.01));
        assert_eq!(off_center_pose.parts[0].part, "slider");
    }

    // the maximum displacement of any point of a part, for your own checks
    let bearing = BearingPlay::new(Direction::Z, mm(0.1))?.with_tilt(degrees(0.5))?;
    let loose = PlayEnvelope::new("slider", bearing)?;
    assert!(loose.max_point_shift(slider.bounds()) < mm(0.14));
    Ok(())
}
```

- `Assembly::check_clearance_with_play` is for stationary parts, and `Requirement::clearance_with_play` is the corresponding design requirement
- Call `Motion::with_play` last, after adding all parts. `check` and `evidence` of the result cover the whole range of the drive.
  `Motion::keeps_clear_with_play` is the corresponding design requirement
- `check` returns a fault for anything that is not proven, and `evidence` returns the result

## What an answer rests on

| Kind | Verdict | Meaning |
| --- | --- | --- |
| `Proven` | holds | The gap holds for every position that the play allows, and at every drive position |
| `Collides` | fails | A pose violates the gap. The answer gives the position, the drive and the displacement of each part |
| `Sampled` | not clear | All sampled extreme poses keep the gap. Poses between them were not checked |
| `NotProven` | not clear | The check could not decide, for the reason that it gives |

The proof takes the smallest gap as modeled and subtracts the maximum distance that the play moves any point of the two parts, the facet error of round shapes,
and 0.004 mm for a part that follows a path. A rotation moves a point by twice its distance from the pivot times the sine of half of the angle, so a long
part with a little tilt needs a large gap. This is more than any single position requires. If the proof fails, the check therefore samples extreme poses: the parts
moved straight toward each other, each play alone in all directions, and all of them together toward the faces, edges and corners of a cube. In a motion, each
pose is followed over the whole range, without steps.

The `nominal_min_gap` of `Sampled` is `None` where the modeled gap is only known to be at least the required gap. For programs, `play_evidence`
has the same fields and values in `feruscad check --json` as in `report.json`.

Sampled poses never count as a proof, however many there are. To get a proof, increase the gap, reduce the play, or move the pivot closer to where the
parts meet.

## Assumptions

- You supply the values. FerusCAD has no model of bearing wear or arm stiffness. The report lists the values with each answer
- `radial` is measured from the center to one side, which is half of the total side-to-side reading of a gauge. `ShaftClearance::diametral` takes the difference
  of the two diameters
- The play, the tilt and the load of one part are added at their combined maximum. The only exception is a shaft with a given bore length: a shaft that
  touches the side of the bore has no room left to tilt, so the two are never at their maximum together
- A bearing or a shaft moves with its part, like the bushing in a carriage, and a load keeps its direction wherever the part is. `in_frame`
  changes that, for example for a rod in a wall. Axes and directions are those of the assembled object, with the drive at zero
- Parts in `touching` are compared at their modeled positions, not at the positions that play allows, since play is what brings them together. Name only the shaft
  and its bearing there
- Parts that are held together by a press fit or `with_joined` belong in one envelope
- Parts are rigid, and gaps are measured between facets, as in all other checks
