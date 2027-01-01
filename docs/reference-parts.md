# Reference parts

A motor, a bearing, a screw, a rail or a circuit board is purchased or already exists. Add it as a `reference`: it is a part of the assembled object
like any other, but it is not checked for printability.

```fcad drive.fcad
//! A bracket for a purchased motor

/// Diameter of the motor shaft
input shaft: Length = 5mm in 3mm..=8mm
/// Clearance around the shaft
input gap: Length = 0.3mm in 0.1mm..=1mm

fn build() -> Result<Design> {
    // the motor stands on the bracket, and its shaft passes down through it
    let can = cylinder(radius: 14mm, height: 25mm, at: (0mm, 0mm, 6mm))?
    let rod = cylinder(radius: shaft / 2, height: 20mm, at: (0mm, 0mm, -10mm))?
    let motor = reference("motor", can.join(rod)?, color: rgb(90, 100, 115))?

    let plate = box(width: 50mm, depth: 40mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    let bore = cylinder(radius: shaft / 2 + gap, height: 8mm, at: (0mm, 0mm, -1mm))?
    let bracket = part("bracket", plate.cut(bore)?)?

    design(
        parts: [bracket, motor],
        fits: [
            // the motor rests on the bracket
            motor.seats(bracket)?,
            // lifted off its seat, the shaft keeps its gap in the bore
            bracket.clearance(motor, gap, pulled: Z * 2mm)?,
        ],
    )
}
```

`reference(name, solid, place, color)` has only these arguments. `place` moves it to its assembled position, as in `place: (0mm, 0mm, 6mm)`.
Without a `color` it looks like bare metal. `print`, `plate`, `brim`, `supports`, `filament` and all other print settings belong to `part`, and
a `split` part cannot be a reference.

## A soft or squeezable part

A reference is as rigid as every other part, also when the real thing is foam, rubber or fabric. Ask whether each size was measured loose or under load,
such as pressed between calipers. Make it an input whose range covers both, as in `input pad: Length = 9mm in 7mm..=9mm`, and ask for the play of the
reference with [`part_play`](motion.md#whether-one-part-is-free). `feruscad check` with `--ends` then checks both: a pad that is held at 9 mm can be loose at 7 mm.

## What counts it and what does not

| Included in | Excluded from |
| --- | --- |
| `overlap`: a printed part that overlaps the motor stops the export | All printability checks, such as `overhang`, `body-width`, `contact`, `foot`, `mid-air` and `bed` |
| Fits: `clearance`, `press`, `rests_on` and `seats` | Plates, and the space on them |
| Motions and play, in the library | `NAME.3mf`, `plate-1.3mf`, `parts/` and `part-order.json` |
| `assembly.3mf`, `assembled/motor.stl`, the STEP file and the GLB file | `pictures/parts/`, and the limit of twelve parts in `pictures/overview.png` |
| `pictures/assembled.png` and `viewer.html` | |

- Its solid must still be valid, so an open edge or intersecting triangles are detected in it too
- A design needs at least one printed part. A design with only references is refused, because there would be nothing to print
- `parts.json` and `report.json` have a `role` for each part, `"printed"` or `"reference"`, and `part_counts` with the number of each. A
  split part counts once there
- A `volume` or `mass` requirement on a reference uses its solids, and the overlap between several bodies of one part counts once.
  `report.json` has the same volume
- `viewer.html` draws references with fine diagonal hatching and lists them below the printed parts. The button **Hardware**, or the H key, hides
  and shows all of them. They are not on the build plate

## Parts that touch

Printed parts need a gap, but a purchased part usually has a seat of exactly its own size: a motor on its flange, a bearing in its bore, a rail in
its groove. `motor.seats(bracket)?` requires the two to touch. They can be up to 0.02 mm apart, or overlap by that much, which covers the facet error of round
walls. A deeper overlap fails as usual, and so does a larger gap.

A round part in a bore of the same radius is such a seat. Both are faceted, so the edges of one extend a few thousandths of a millimeter into
the other, unless their facets are aligned. `feruscad ready` and `feruscad-check parts` measure the files again and do not know the fits,
so `parts.json` lists the allowed overlaps:

```json
"overlaps": [{ "parts": ["bracket", "motor"], "at_most_mm": 0.02 }]
```

- Only a `seats`, a `line_to_line` or a `press` between two parts adds a pair there. Any other two parts that share material fail in the files too
- `at_most_mm` is the limit of the fit: 0.02 for a seat, the `within` of a `line_to_line`, and the overlap plus its `within` for a press. Where walls meet in a corner, two parts
  overlap more deeply than at the walls, and the value is the depth that the fit check has proven for the corner
- A pair with a deeper overlap in the files fails, and so does a list that names an unknown part, repeats a pair or omits a depth
- A design without such a fit has no `overlaps` in its `parts.json`

`seats` requires at least one reference. Two printed parts that are drawn with the same size meet
[`line_to_line`](feedback.md#line-to-line-fits-with-no-gap). Whether they go together depends on the printer, so try a
[coupon](feedback.md#print-a-fit-coupon) first, or use a `clearance` or a `press`.

| Relationship between the two parts | Use |
| --- | --- |
| They touch, and have the same size there | `motor.seats(bracket)?` |
| One rests on the other by its weight | `motor.rests_on(bracket)?` |
| They have a gap | `bracket.clearance(motor, gap: .Sliding)?` |
| They have a gap next to a seat | the same with `pulled: Z * 2mm`, which lifts the motor off first |
| They are pressed together with force | `ring.press(bearing)?` |
| Both print, and have the same size there | `block.line_to_line(tab)?` |

## From Rust

```rust
use feruscad::{
    Clearance, Color, Design, Exceptions, Part, PartFit, PartRole, Point3, Printer, Solid, Subject, mm,
};

fn main() -> feruscad::Result<()> {
    let round = |radius: f64, height: f64, low: f64| {
        Solid::cylinder(mm(radius), mm(height), Point3::new(mm(0.0), mm(0.0), mm(low)))
    };
    let shaft = Part::reference("shaft", &round(4.0, 60.0, -20.0)?)?.with_color(Color::rgb(200, 205, 210))?;
    assert_eq!(shaft.role(), PartRole::Reference);

    // the sleeve must keep 0.2 mm to the shaft
    let sleeve = |bore: f64| Part::new("sleeve", &round(12.0, 20.0, 0.0)?.cut(&round(bore, 22.0, -1.0)?)?);
    let ask = |bore: f64| {
        let sleeve = sleeve(bore)?;
        let fit = PartFit::clearance(&sleeve, &shaft, Clearance::new(mm(0.2))?)?;
        Design::new(&Printer::unmeasured(), vec![sleeve, shaft.clone()], vec![fit], vec![])
    };
    let verified = ask(4.2)?.verify(&Exceptions::none()).expect("it fits");
    assert_eq!(verified.pieces().len(), 1);
    let refused = ask(4.1)?.verify(&Exceptions::none()).unwrap_err();
    assert!(refused.report.open().all(|a| a.subject == Subject::Clearance));

    // it is not printed, so it is on no plate
    assert!(shaft.with_plate(1).is_err());
    // a design without printed parts has nothing to export
    assert!(Design::new(&Printer::unmeasured(), vec![shaft], vec![], vec![]).is_err());
    Ok(())
}
```

- `part.as_reference()` converts a part of several bodies. It is refused if the part has a filament, seams or any other print setting
- A `Motion` or a `PartPlay` accepts a reference like any part, whether it moves or stays fixed. A seat does not transfer motion, so a motion does not move the
  other part along: name both in it
- `Assembly::check_clearance` compares parts without a design, even if all of them are references
- A reference has one color, even if it has several bodies
