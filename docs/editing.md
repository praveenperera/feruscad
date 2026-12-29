# Holes, pockets and later changes

`drill`, `pocket` and `boss` work on a finished part. The edit calls below them change existing features, even in a part imported from a file
without its history: find the feature, then move it, resize it or change its edge.

```rust
use feruscad::{Direction, Drawing, Drill, EdgeFinish, Loop, Point3, Solid, degrees, edges, faces, features, mm};

fn main() -> feruscad::Result<()> {
    let plate = Solid::block(mm(60.0), mm(40.0), mm(8.0), Point3::ORIGIN)?;
    let top = faces().facing(Direction::Z);

    // a drawing is centered on the face that it is cut into
    let window = Drawing::from(Loop::rectangle(mm(20.0), mm(10.0))?);
    let sunk = plate.pocket(&plate.find_face(&top)?, &window, mm(3.0))?;

    // a countersunk hole for an M4 screw. The drill enters at the top and moves down
    let place = Point3::new(mm(20.0), mm(0.0), mm(4.0));
    let screw = Drill::through(place, -Direction::Z, mm(2.2)).countersunk(mm(4.2), degrees(90.0));
    let part = sunk.drill(screw)?;

    // move the hole with its countersink by 5 mm, then widen it
    let hole = part.find_feature(&features().holes())?;
    let part = part.move_feature(&hole, (mm(5.0), mm(0.0), mm(0.0)))?;
    let hole = part.find_feature(&features().holes())?;
    let part = part.resize_feature(&hole, mm(2.5))?;
    let hole = part.find_feature(&features().holes())?;
    assert_eq!((hole.at().x, hole.radius()), (mm(25.0), Some(mm(2.5))));

    // add 2 mm to the bottom of the plate. The hole gets longer, and the pocket keeps its depth
    let bottom = part.find_face(&faces().facing(-Direction::Z))?;
    let part = part.push_faces(&bottom, mm(2.0))?;
    assert!((part.bounds().size().z - mm(10.0)).in_mm().abs() < 1e-9);

    // replace a fillet with a chamfer
    let upright = part.find_edges(&edges().along(Direction::Z).within((mm(29.0), mm(19.0), mm(-9.0)), (mm(31.0), mm(21.0), mm(9.0))))?;
    let part = part.fillet(&upright, mm(3.0))?;
    let round = part.find_feature(&features().rounds())?;
    let part = part.change_edge(&round, EdgeFinish::Chamfer(mm(2.0)))?;
    assert_eq!(part.find_features(&features().chamfers())?.len(), 1);

    // there is no room for the hole that far out
    let hole = part.find_feature(&features().holes())?;
    let fault = part.move_feature(&hole, (mm(4.0), mm(0.0), mm(0.0))).unwrap_err();
    assert_eq!(fault.code.as_str(), "no_wall_room");
    assert!(fault.place.is_some());
    Ok(())
}
```

- `sketch_plane` returns the plane of the drawing for a `pocket` or a `boss`: its origin is the center of the face. On a level face x and y are parallel to
  those of the part, and on a wall y points up
- `push_faces` moves flat faces outward, and widens or narrows the wall of a hole or a pin. A negative distance moves
  into the material. Adjacent rounds, chamfers and countersinks keep their size and follow. `stretched_at` also moves everything
  in front of the face, see [stretch.md](stretch.md)
- A chamfer around a pin that is wider than about a third of the pin's radius is treated as a cone, and a cone stays in place. The chamfer therefore gets wider
  with a wider pin, and shorter when the end of the pin is pushed in. Use `change_edge` to set the size you want
- `move_feature` closes the old position and opens the new one. Moving along its own axis lengthens a boss and deepens a blind hole. Holes in a boss
  stay where they are, and so does a pin that stands in a hole
- A blind hole cannot get deeper than its part. To make it a through hole, remove it with `without_faces` and drill it through
- `resize_feature` keeps the position, the depth, the floor and the head of a hole, or the height of a boss
- `change_edge` takes `Sharp`, `Round` or `Chamfer`, for a round or a chamfer or the countersink of a hole
- `without_faces(&feature.faces())` removes a feature
- A feature belongs to the solid that it was found on, so find it again after each step
- An edit that would collide with something else is refused with the position of the collision, and never returns a partial result

## Pieces, sizes and roofs

- `halved(plane)` returns the material in `front` of a plane and at the `back`, each `None` without material. `split_by(&tools)`
  returns every piece inside and outside of the tools
- `resized(Resize::x(mm(80.0)).in_proportion())` scales a part to a size, which corrects a file with a wrong unit or scale. Holes
  stretch too. `stretched` preserves them, see [stretch.md](stretch.md)
- `drawing.roof(degrees(30.0))` raises a slope over every edge of a drawing until they meet
