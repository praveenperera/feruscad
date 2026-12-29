# Measuring

Measurement calls on a solid return typed values, so a length cannot be mistaken for an area. A measurement that has no answer
returns a fault with the reason, never a number.

```rust
use feruscad::{Balance, Density, Direction, Mass, Point3, Solid, mm};

fn main() -> feruscad::Result<()> {
    let post = Solid::cylinder(mm(6.0), mm(20.0), Point3::ORIGIN)?;

    // the combined center of mass of two materials
    let foot = Solid::block(mm(30.0), mm(30.0), mm(4.0), Point3::new(mm(0.0), mm(0.0), mm(-2.0)))?;
    let steel = foot.balance(Density::grams_per_cm3(7.8))?;
    let all = Balance::together(&[steel, post.balance(Density::grams_per_cm3(1.3))?])?;
    assert!(all.mass() > Mass::grams(30.0) && all.center().z < mm(0.0));

    // the nearest point on the surface
    let beside = Point3::new(mm(10.0), mm(0.0), mm(5.0));
    let gap = post.nearest_to(beside)?.distance_to(beside);
    assert!((gap - mm(4.0)).abs() < mm(0.001));

    // the wall of the post unrolled into a flat drawing, with a wall position for each of its points
    let wall = post.unrolled_at(Point3::new(mm(6.0), mm(0.0), mm(10.0)), Direction::Z)?;
    let around = wall.outline().bounds();
    assert!((around.high().y - around.low().y - mm(20.0)).abs() < mm(0.001));

    // there is no wall here
    let fault = post.unrolled_at(beside, Direction::Z).unwrap_err();
    assert_eq!(fault.code.as_str(), "not_found");
    Ok(())
}
```

- `volume`, `area`, `centroid`, `bounds` and `summary` need only the solid. `balance` takes a density and treats the
  solid as completely filled, ignoring the cavities of a real print
- `main_box` is the bounding box along the principal axes of a part, so a long part at an angle keeps its own dimensions
- `nearest_to` searches the whole surface, and `solid.topology()?.nearest_on(&face, point)` one [face](faces.md)
- `unrolled_at` takes a point on a flat, cylindrical or conical face and the direction that is up there. Lengths in the drawing equal
  those on the wall. A sphere cannot be unrolled, and a point on an edge belongs to no face
