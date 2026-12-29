# Frames and trusses

A stand, a truss or a cage is defined as a list of round bars between points. Each point gets a ball, so the bars merge into one clean body.

```rust
use feruscad::{Bar, FrameBodies, FrameOptions, Point3, Solid, degrees, mm};

fn main() -> feruscad::Result<()> {
    // a stand for a plate: four legs that lean inward, joined by a ring of bars at the top
    let foot = |x: f64, y: f64| Point3::new(mm(30.0 * x), mm(30.0 * y), mm(0.0));
    let top = |x: f64, y: f64| Point3::new(mm(15.0 * x), mm(15.0 * y), mm(40.0));
    let around = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
    let mut bars = Vec::new();
    for (i, &(x, y)) in around.iter().enumerate() {
        let (nx, ny) = around[(i + 1) % 4];
        bars.push(Bar::new(foot(x, y), top(x, y), mm(2.0)));
        bars.push(Bar::new(top(x, y), top(nx, ny), mm(1.5)));
    }
    // legs with this small lean print without supports
    assert!(bars[0].lean()? < degrees(30.0));

    // cut off the lower half of the balls, so that it stands flat
    let above = Solid::block(mm(100.0), mm(100.0), mm(100.0), (mm(0.0), mm(0.0), mm(50.0)))?;
    let stand = Solid::frame(&bars, &FrameOptions { trim: Some(above), ..FrameOptions::default() })?;
    assert!(stand.bounds().low().z.abs() < mm(1e-9));

    // without the ring the legs would be four bodies, and the fault names the disconnected one
    let legs: Vec<Bar> = bars.iter().step_by(2).copied().collect();
    let fault = Solid::frame(&legs, &FrameOptions::default()).unwrap_err();
    assert_eq!(fault.code.as_str(), "apart");
    let posts = FrameOptions { bodies: FrameBodies::Several, ..FrameOptions::default() };
    assert!(Solid::frame(&legs, &posts)?.volume() < stand.volume() * 2.0);
    Ok(())
}
```

- Bars connect if they start or end at exactly the same point. Nearly identical end points are refused, because they would leave a sliver
- A bar that passes through a point where others end is refused too. End it there, and continue with a second one. Two bars can cross away from
  all points
- `ball` sets one radius for all balls. It must be slightly larger than the radius of the thickest bar, and the fault says by how much
- `trim` keeps what lies inside another solid
- `Bar::solid` is one bar with flat ends
- A bar that hangs from its upper end starts in mid-air when printed, however steep it is. The printer checks detect this
