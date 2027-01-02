# Joints

Hinges, snap fits, slides, latches, ball joints, bayonets and pockets for purchased parts. Each joint takes a few dimensions and returns both halves
in print orientation, with a proof that they can be assembled, move and hold. For parts that you design on your own, use a `Motion` as in
[mechanisms.md](mechanisms.md).

```rust
use feruscad::{
    FaultCode, HingeOptions, HingeSizes, NutOptions, Part, Point3, Pressure, Solid, SnapFitOptions,
    SnapFitSizes, SnapLatchOptions, SnapLatchSizes, SpringMaterial, mm,
};

/// A box by its size and its lowest corner, in mm
fn boxed(size: [f64; 3], corner: [f64; 3]) -> feruscad::Result<Solid> {
    let [x, y, z] = [0, 1, 2].map(|k| mm(corner[k] + size[k] / 2.0));
    Solid::block(mm(size[0]), mm(size[1]), mm(size[2]), Point3::new(x, y, z))
}

fn main() -> feruscad::Result<()> {
    // a flat card box printed in one piece with its lid. The axis is at half the height of the closed box
    let hinge = HingeOptions::new(HingeSizes {
        length: mm(92.0),
        pin: mm(8.0),
        leaf: mm(12.0),
        thickness: mm(2.0),
    });
    let hinge = HingeOptions { wall: mm(2.2), knuckles: 5, clearance: mm(0.3), ..hinge }.print_in_place()?;
    // your own parts lie on the bed too, and overlap the leaves
    let tray = boxed([92.0, 61.0, 10.1], [0.0, -69.0, 0.0])?.cut(&boxed([88.0, 57.0, 10.0], [2.0, -67.0, 2.0])?)?;
    let lid = boxed([92.0, 61.0, 2.0], [0.0, 8.0, 0.0])?;
    let whole = hinge.join_first(&tray)?.join_second(&lid)?;

    // a latch opened with a finger. Strain that the filament takes again and again, not the elongation
    // at break from its data sheet
    let material = SpringMaterial { allowed_strain: 0.01, modulus: Pressure::mpa(2400.0) };
    let sizes = SnapLatchSizes {
        length: mm(26.0),
        thickness: mm(1.6),
        height: mm(12.4),
        lid: mm(2.0),
        grip: mm(0.9),
    };
    let latch = SnapLatchOptions::new(sizes, material).make()?;
    // the front wall is at y = -69
    let whole = whole.with_latch(&latch, Point3::new(mm(17.0), mm(-69.0), mm(0.0)))?;

    // the lid opens with the arm pulled out, keeps its clearance over the whole motion, and stays shut
    whole.check()?;
    // the nose deflects by its grip plus the clearance
    assert!((latch.joint.bend().unwrap().by - mm(1.1)).abs() < mm(1e-9));
    // both halves are one part of a design, because they are printed together
    let part = Part::new("card-box", &whole.first().join(&whole.second())?)?;
    assert_eq!(part.bodies().len(), 1);

    // a hook with a web on its side cannot bend
    let hook = SnapFitOptions::new(SnapFitSizes {
        length: mm(18.0),
        thickness: mm(1.6),
        width: mm(6.0),
        grip: mm(1.0),
        allowed_strain: 0.01,
    })
    .make()?;
    let stiff = hook.join_first(&boxed([9.0, 1.6, 3.0], [-1.0, 0.0, 5.0])?)?;
    assert_eq!(stiff.check().unwrap_err().code, FaultCode::SpringBlocked);

    // a block with a slot for an M4 nut, cut from the top
    let nut = NutOptions::hex(mm(4.0))?.make()?;
    let down = Point3::new(mm(0.0), mm(0.0), mm(14.0) - nut.top);
    let block = boxed([20.0, 15.0, 14.0], [-10.0, 0.0, 0.0])?.cut(&nut.cutter.moved(down)?)?;
    assert!(block.volume() < boxed([20.0, 15.0, 14.0], [0.0; 3])?.volume());
    Ok(())
}
```

| Call | What it makes | How it prints |
| --- | --- | --- |
| `HingeOptions::print_in_place` | Two leaves that fold by 180 degrees, with cones for a pin | Flat and open, in one piece |
| `HingeOptions::with_pin` | The same with a pin that snaps in, a piece of filament, a metal pin or a screw | All three flat |
| `HingeOptions::with_glued_pin` | The same with a pin that is held only by glue | All three flat |
| `BoxHingeOptions` | A hinge between a box of any depth and its flat lid | The box upright, the lid flat |
| `FlatHingeOptions` | Two flat bars that turn side by side by up to about 90 degrees | Flat, in one piece |
| `SnapFitOptions` | A beam with a hook, and a housing with a ledge | On their sides, with the layers along the beam |
| `SnapTongueOptions` | A tongue for your plate, and a window to cut from your wall | Upright, with the layers across the tongue |
| `SnapRingOptions` | A plug with a bead, and a cap that snaps on and turns | Upright, the cap with its opening up |
| `SnapLatchOptions` | A spring arm that keeps a hinged lid shut, for `with_latch` | Beside your wall, with the layers along the arm |
| `DovetailOptions` | A rail, and a slider that stops at one end | Flat, the slider with its slot up |
| `BoltLatchOptions` | A bolt in its housing, and a keeper | Flat, the bolt in place |
| `BallJointOptions` | A socket with fingers, and a ball on a stem | The socket with its opening up, the stem up |
| `BayonetOptions` | A plug with lugs, and a cap that turns to lock | Upright, the cap with its opening up |
| `ScrewLidOptions` | The neck of a jar with a thread, and a lid that screws on | Upright, the lid with its opening up |
| `InsertOptions`, `NutOptions`, `BearingOptions` | A `Pocket` with a `cutter` for your own part | The pocket opens upward |

## The two halves

- `first` stays fixed and `second` moves. Both lie on z = 0 and need no supports. `place` moves the second one to its assembled position in the first
- `extra` is a third part, such as a pin or a keeper. For a split bearing seat it is the other half of the housing
- `join_first`, `join_second`, `cut_first` and `cut_second` modify a half in its print orientation. Do not turn a half over
- `way_in` describes how the halves go together, `travel` how they move afterwards, and `holds` the directions in which they cannot separate. A ball joint
  has a `swing` instead of a `travel`, because it moves in many directions
- `motion` returns one movement of the joint as a `Motion`, for checks against surrounding parts. `assembly` returns all parts in place

## What the check proves

`check` covers the entire path instead of sampled positions. Call it again after you add all of your own parts.

- The halves can be assembled, flexing if they are designed to flex. They approach in a straight line from outside everything on the first half, so nothing is accepted
  inside an enclosed space with no opening. A pin is inserted last, also from outside, and stays in unless it needs glue. It can turn with either half
- All parts keep `clearance` over the whole travel, and no hold gives way. The covered travel is:

| Joint | What is proven |
| --- | --- |
| Hinges | From flat open to folded, 180 degrees. The joint itself does not stop the halves there, only your own parts do |
| Box hinge | From open by 180 degrees to shut. The joint lets the lid fall back by up to 50 degrees more, so add a stop if that matters |
| Flat hinge | From `from` to `to`, where the joint stops |
| Snap ring | A full turn |
| Dovetail | The whole rail, and beyond it until the slider is off |
| Bolt | From in to out, where the joint stops |
| Ball joint | Every tilt of the stem in every direction up to `swing().most()`, with every rotation around its own axis. This includes a head that is not round |
| Snap fit, tongue, bayonet, screw lid | They stay in place after assembly |

- Flexing parts have room to deflect. None of your parts blocks the deflection, or is within 0.2 mm of it on the same half, where a printer would
  fuse them
- With a latch, the lid passes the arm at every position a finger or the lid can push it to. At rest the arm keeps the lid shut, even when the lid
  has slid back as far as the hinge allows
- Each half is one piece

A fault names the joint, the position in the first half, the gap there, and a remedy. Dimensions that cannot work are refused earlier, with the
nearest one that does:

- A wall below 0.8 mm, a clearance below 0.05 mm, or below 0.2 mm where both halves print at once
- Halves that overlap behind each other by less than 0.3 mm
- A part that stretches by more than the allowed strain, and a latch that takes less than 1 N or more than 10 N

## What it does not prove

- **Strength.** `bend` returns the deflection of a hook, a rim or a prong, and its strain from a formula for a straight beam or a thin ring. The
  forces of a latch come from the same formula. Prints break earlier across their layers and after repeated bending. Test one before you make many
- `allowed_strain` is a fraction, so `0.01` is 1 percent. The library has no material data and does not guess. Give the strain that the filament takes each time without staying bent, and **not** the *elongation at break* of its data sheet, which can be 20% for a tough filament such as PLA+. A rough rule for PLA that bends many times is 0.5–1%. That is a cautious limit and no measured yield point, so test your filament. An arm that bends too far often does not break: it stays bent a little and holds less each time
- **Sharp roots and manual over-travel.** The beam formula does not capture stress concentration at sharp 90° inner corners or fingers pushing an arm past its nominal travel. `SnapFitOptions` and `SnapLatchOptions` round the roots of their arms. `SnapTongueOptions` does not, and its check refuses a fillet that you add, as it counts as something that blocks the spring. Fillet the root of an arm that you model yourself. Put a stop behind a latch that a finger opens, so that nobody can bend the arm too far
- The path between rest and full deflection: parts are treated as rigid. The insertion path is proven with a spring at full deflection, and the space for the spring is proven separately
- The path of each prong as it bends. The prongs of a pin are only proven to pass their hole
- Tilting: parts move in a straight line. The check does not detect a lid that jams because it is tilted, or the effect of play in a loose joint
- Other movements: `motion` covers only the one movement that you give it. For a ball joint, join your parts to its halves and use `check`
- Nothing keeps a `SnapFitOptions` from sliding along its width. Use two, or a guide
- Only friction keeps a bolt, a bayonet or a screw lid shut, and only screws hold a split bearing seat together
- First layers often spread. Enable the compensation for this in the slicer, or a print-in-place joint can fuse at the bed
