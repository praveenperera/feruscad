# Springs and threads

A spring is defined by its dimensions. `wind` checks that they are consistent and computes its range of lengths, and `solid` makes the body.
Threads are available as a rod, or as the cutter for a threaded hole.

```rust
use feruscad::{
    CompressionSpring, ExtensionSpring, FaultCode, Point3, Solid, SpringEnds, SpringRise, SpringWire, ThreadOptions,
    ThreadSize, mm,
};

fn main() -> feruscad::Result<()> {
    // 2 mm wire on a coil of 16 mm, with 5 active turns and flat ends
    let wire = SpringWire::Round(mm(2.0));
    let sizes = CompressionSpring::new(wire, mm(16.0), 5.0, SpringRise::Length(mm(40.0)));
    let spring = sizes.wind()?;
    assert_eq!(spring.free_length(), mm(40.0));
    // fully compressed, all of its turns touch
    assert!(spring.solid_length() < mm(16.0));
    let solid = spring.solid()?;
    assert!((solid.bounds().size().z - mm(40.0)).abs() < mm(0.001));

    // overlapping coils are refused, and the fault has the minimum pitch
    let short = CompressionSpring { rise: SpringRise::Length(mm(12.0)), ..sizes };
    let fault = short.wind().unwrap_err();
    assert_eq!(fault.code, FaultCode::CoilsTouch);
    assert!(fault.measured.is_some() && fault.required.is_some());

    // open ends, for a spring that sits in two holes, and a spring with a hook at each end
    let open = CompressionSpring { ends: SpringEnds::Open, ..sizes }.wind()?;
    assert!(open.pitch() > mm(5.0));
    let pulled = ExtensionSpring::new(mm(1.6), mm(12.0), 8.0).wind()?;
    assert!(pulled.free_length() > pulled.solid_length());

    // a printed M12 screw, and a plate with a matching hole
    let size = ThreadSize { diameter: mm(12.0), pitch: mm(1.75), length: mm(10.0), clearance: mm(0.4) };
    let options = ThreadOptions::default();
    let screw = Solid::threaded_rod(size, &options)?;
    let plate = Solid::block(mm(30.0), mm(30.0), mm(10.0), Point3::new(mm(0.0), mm(0.0), mm(5.0)))?;
    let nut = plate.cut(&Solid::thread_cutter(size, &options)?)?;
    // screwed in, they do not touch
    assert_eq!(nut.common(&screw).unwrap_err().code, FaultCode::NothingLeft);
    Ok(())
}
```

- The coil diameter is measured between wire centers (mean diameter). Wire is round or `Flat`, and `SpringShape` makes a
  cone or a barrel
- Closed ends add one turn at each end that lies on its neighbor and is joined to it
- Printed coils that touch fuse together. Extension and torsion springs therefore start with 0.4 mm between coils, so they have no initial tension, unlike
  wound steel springs
- A torsion spring has two straight legs. The number of turns sets the angle between them: after 5.25 turns they are at a right angle
- Use the same `clearance` for the rod and the cutter. Each takes half of it. It is measured from crest to groove, and between the flanks of an ISO
  thread half of it is left: 0.2 mm for a clearance of 0.4 mm. A rod and a hole at the same position are in phase
- `ThreadSize::with_flank_gap` sets the `clearance` for a gap between the flanks, measured perpendicular to them, also for a thread with a
  custom `depth`. `thread_flank_clearance` does the same for a known angle: the gap divided by the sine of the half angle
- Threads print best with a pitch of 1.5 mm or more, upright
- `lead_in` tapers the ends of a thread, so that a nut starts easily
- `thread_ridge` is only the ridge, for a thread on a cap or a jar. Join it to a round wall, or cut it with `inward`
