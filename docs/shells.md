# Walls, plates and offsets

`shell` hollows out a part and leaves a wall of uniform thickness. The faces that you select stay open.

```rust
use feruscad::{Direction, FaultCode, Length, Point3, Solid, WallWay, edges, faces, mm};

fn main() -> feruscad::Result<()> {
    // a box with rounded corners and 2 mm walls, open at the top
    let block = Solid::block(mm(60.0), mm(40.0), mm(20.0), Point3::ORIGIN)?;
    let block = block.fillet(&block.find_edges(&edges().along(Direction::Z))?, mm(6.0))?;
    let top = block.find_faces(&faces().facing(Direction::Z))?;
    let tray = block.shell(&top, mm(2.0))?;
    assert_eq!(tray.bounds(), block.bounds());

    // a cover that fits over it with 0.2 mm of clearance on every side
    let room = block.offset(mm(0.2))?;
    let floor = room.find_faces(&faces().facing(-Direction::Z))?;
    let cover = room.shell_around(&floor, mm(1.6))?;
    assert!(cover.volume() < block.volume());

    // the top raised by 5 mm, and a separate 3 mm plate on it
    let taller = block.move_faces(&top, mm(5.0))?;
    assert!((taller.bounds().size().z - mm(25.0)).in_mm().abs() < 1e-9);
    let plate = block.thicken(&top, mm(3.0))?;
    assert!((plate.bounds().size().z - mm(3.0)).in_mm().abs() < 1e-9);

    // a wall that does not fit is refused
    let fault = block.hollow(mm(15.0)).unwrap_err();
    assert_eq!(fault.code, FaultCode::NoWallRoom);

    // `any_shell` always reports the method that it used, and the error of a grid
    let made = block.any_shell(&top, mm(2.0), None)?;
    match made.way {
        WallWay::Exact => assert_eq!(made.solid.grid_error(), Length::ZERO),
        WallWay::Grid { error, left_out, .. } => assert!(error < mm(0.5) && left_out == Length::ZERO),
    }
    Ok(())
}
```

## Steps

- `shell` puts the wall inside the surface, so the outer dimensions stay the same. `hollow` does the same without an opening
- `shell_around` puts the wall outside and removes the original part, as for a case or a mold. It ends flush with the open faces
- `offset` grows or shrinks the whole part. Convex edges are rounded when it grows, and concave ones when it shrinks
- `move_faces` moves some faces and keeps edges sharp, for more clearance in a hole or a taller boss. `move_all_faces` moves the others too
- `thicken` makes a plate over some faces, on the outside, or on the inside for a negative thickness

## How even a wall is

- The corners of the facets on the new surface are exactly at the wall thickness from the old one. The middle of a facet over a round face or a
  rounded edge is closer, by up to half a percent of the thickness, which is 0.01 mm at 2 mm and 0.05 mm at 10 mm. Where sharp
  edges meet in a corner it can be 0.04 mm closer at any thickness
- The sides of a plate from `thicken` continue along the adjacent faces, so it is flush with them instead of being a straight prism. Next to a face that
  turns by less than 20 degrees they are perpendicular at the edge. The end of a wall from `shell_around` next to an open face does the same
- A face ends at the next edge, no matter how small the angle to the next face is. Only a face that continues without an edge, such as a round into its walls, is
  included with it
- Where two faces meet at less than 30 degrees, their walls meet in a corner without a round. It protrudes by up to 4 percent of the
  thickness
- A wall that cannot be uniform is refused. The fault has the position, the thickness the wall would have there, and the call that can still build it

## When a wall is refused

- `no_wall_room` means that the wall is too thick for the part. Use a thinner one
- `no_exact_wall` means that no exact wall exists for the faces of the part, for example where they bend more sharply than the wall is thick. `any_shell`,
  `any_hollow`, `any_shell_around` and `any_offset` try the exact method first and then a grid
- A shoulder that meets a neck, or any round part on another, can leave ledges of a few thousandths of a mm2 between the facets of the two.
  They also face along the axis, so `faces().facing(Direction::Z)` opens them too, and leaves no wall there. Open one face, as with
  `topology()?.first_face(&top, Order::Largest)?`, or revolve the whole outline in one step
- A grid rounds its result by its cell size, about a quarter of the thickness. `WallWay::Grid` gives the resulting error, and the
  extent of the features that are too narrow for the grid. Checks that need more accuracy answer `not_clear`
- Round edges after hollowing, or choose rounds that are larger than the wall. A round smaller than the wall leaves a sharp inner
  edge
