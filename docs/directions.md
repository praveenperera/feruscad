# Print orientation

A solid can compare its possible print orientations, rank them and explain why the first one won.

```rust
use feruscad::{Direction, DirectionOptions, Part, Point3, PrintGoal, Printer, Solid, mm};

fn main() -> feruscad::Result<()> {
    let printer = Printer::unmeasured();
    let leg = Solid::block(mm(20.0), mm(20.0), mm(31.0), Point3::new(mm(0.0), mm(0.0), mm(15.5)))?;
    let top = Solid::block(mm(60.0), mm(40.0), mm(4.0), Point3::new(mm(0.0), mm(0.0), mm(32.0)))?;
    let table = leg.join(&top)?;

    let ways = table.print_directions(&printer, &DirectionOptions::default())?;
    let best = ways.clearly_better().expect("the top lies flat on the bed");
    assert!(best.up.z() < -0.999 && best.places.is_empty());
    let _part = Part::new("table", &table)?.with_print(best.lay)?;

    // a bar loaded along z is stronger with layers along it. This only ranks orientations
    // that fit, are stable and adhere to the bed
    let bar = Solid::block(mm(60.0), mm(12.0), mm(10.0), Point3::new(mm(0.0), mm(0.0), mm(5.0)))?;
    let pulled = DirectionOptions {
        loads: vec![Direction::Z],
        goals: vec![PrintGoal::AlongLayers],
        ..DirectionOptions::default()
    };
    let ways = bar.print_directions(&printer, &pulled)?;
    assert!(ways.best().up.z().abs() < 0.001, "{}", ways.why());
    Ok(())
}
```

It evaluates the current orientation, up to 8 of the part's largest flat faces and up to 8 of the largest faces of its convex hull.
Each `PrintDirection` has these values, so you can apply your own criteria to `ways.all()`:

| Field | Meaning |
| --- | --- |
| `up`, `lay` | The direction of the part that points up, and the move that puts the part on the bed in this orientation, for `with_print` |
| `is_present` | Whether this is the current orientation |
| `fits`, `bed_turn` | Whether it fits the printer, and how far `lay` rotates it on the bed when it only fits that way |
| `contact` | Area on the bed |
| `overhang`, `places` | Area of the overhangs, and their positions, largest first |
| `support` | Volume directly below the overhangs |
| `starts` | Where the part starts in mid-air between steep sides |
| `height` | Height of the part |
| `margin`, `lean` | How far the center of gravity lies inside the outline on the bed, and how far the part can lean before it tips over. For several bodies, the values are those of the first one to tip. Both are negative for a part that tips over immediately |
| `load_angle` | Angle between the layers and the worst load. 0 degrees is along the layers, 90 pulls them apart |

The ranking is a sequence of filters. Each one keeps the orientations that pass, or that are about as good as the best remaining one:

1. It fits the printer, with `margin` around it
2. It can lean by `least_lean` without tipping over, which is 5 degrees
3. It has `least_contact` on the bed, which is 10 mm²
4. `LeastSupport`, within 1 % of the volume of the part
5. `FewestStarts`
6. `AlongLayers`, within 5 degrees, when you name loads
7. `MostContact`, within 10 %
8. `Lowest`

`goals` puts your priorities first among steps 4 to 8. When nothing passes step 2 or 3, the closest orientations remain, and
`why` says so. When several remain, the current orientation wins if it is one of them.

`clearly_better` returns the best orientation only if a change is worthwhile: the current orientation does not fit, tips over or has too little contact, or
the new one saves at least half of the support and 10 % of the volume of the part, or it eliminates all mid-air starts.
`clear_gain` says which of these applies. `with_contact` ranks the orientations again with your own contact area, for example including a
brim.

## The tip in a report

If a part fails a check for the bed, the contact, the foot, an overhang, its reach or a mid-air start, or passes one with a warning,
the report also looks for a clearly better orientation:

```text
note table: with `print: turn(180deg, around: X)` it needs no support, instead of support for 67680 mm3
```

This is only a note, so it changes no answer and does not affect whether the design passes. It uses [language](language.md)
syntax. In Rust, `with_print` takes the same turns.

- The search for a suggestion must be fast. It measures support with coarser samples than `print_directions`, so the values can
  differ by a few percent, and a close case can have a different result
- A part with more than 100,000 triangles is not searched, and the note says so. A failed search is reported as well
- For a part with a `relief`, the contact is the area that its first layer keeps in that orientation. An orientation without room for the relief is not suggested
- The pieces of a split part have no `print` of their own and get no suggestion. If a model explicitly allows a condition, as with
  `with_most_mid_air`, it gets no suggestion for it either

## What the choice does not know

- **Strength.** The load angle is purely geometric. Name the stress directions inside the part: a load on a
  shelf bends its bracket along both legs, so name both
- **Bridges.** A level face between two walls often prints without support, but counts as an overhang here
- **Slicer support.** `support` is the entire volume below the overhangs, and a slicer fills only part of it
- **Appearance.** Layer lines, support marks and the finish on the bed are not compared
- **Bodies above the bed.** They rest on support, which shows only in `overhang` and `support`
- **Other tilts.** An orientation that is 30 degrees from every flat face is not evaluated

No parts were printed to test this ranking. Its values agree with direct computations over random parts, as `stress laid` runs them.
