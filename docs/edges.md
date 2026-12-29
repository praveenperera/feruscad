# Rounds and chamfers

`fillet` rounds edges and `chamfer` cuts them flat. Both work on edges that you select by name or by a selector, as in [faces.md](faces.md), and on
convex and concave edges alike: a convex edge loses material, and a concave one, such as the base of a post, gains some.

```rust
use feruscad::{Across, Direction, FaceName, FaultCode, Point3, RoundRoom, Solid, degrees, edges, faces, mm};

fn main() -> feruscad::Result<()> {
    let plate = Solid::block(mm(60.0), mm(40.0), mm(6.0), Point3::ORIGIN)?.named("plate")?;
    let post = Solid::cylinder(mm(6.0), mm(20.0), Point3::ORIGIN)?.named("post")?;
    let part = plate.join(&post)?;

    // the four vertical edges of the plate, selected by geometry
    let part = part.fillet(&part.find_edges(&edges().along(Direction::Z))?, mm(5.0))?;

    // the bottom edge and the rim of the post, selected by the names of adjacent faces
    let (post, plate) = (FaceName::feature("post"), FaceName::feature("plate"));
    let foot = part.named_edges(&post.side(0, 1), &plate.end())?;
    let part = part.fillet(&foot, mm(3.0))?;
    let rim = part.named_edges(&post.side(0, 1), &post.end())?;
    let top = part.named_faces(&post.end())?;
    let part = part.chamfer_from(&rim, &top, mm(1.0), Across::Angle(degrees(60.0)))?;

    // a radius that does not fit is refused, and the fault has the position and a radius that fits
    let rim = part.named_edges(&plate.end(), &plate.side(0, 4))?;
    let fault = part.fillet(&rim, mm(8.0)).unwrap_err();
    assert_eq!(fault.code, FaultCode::NoEdgeRoom);
    assert!(fault.place.is_some() && fault.required.is_some());
    assert_ne!(part.fillet_room(&rim, mm(8.0))?, RoundRoom::Enough);

    // fillets can be removed again
    let rounds = part.find_faces(&faces().cylinder().with_radius(mm(5.0)))?;
    let sharp = part.without_faces(&rounds)?;
    assert_eq!(sharp.topology()?.find_edges(&edges().along(Direction::Z))?.len(), 4);
    Ok(())
}
```

- A round is the surface left by a ball that rolls along both faces. The facets of a round are within 0.01 mm of that surface along a
  straight edge and within 0.02 mm along a curved one. At a corner of a box they can deviate by 0.03 mm, and at the tip of a slim spike by more
  than 0.2 mm, with no fixed limit
- A chain of tangent edges counts as one edge, so the rim of a hole or the outline of a rounded box needs only one selected point. The edge ends where one of
  its two faces ends, no matter how small the angle to the next face is, and the round runs out over that next face. Only in a part from a file, whose faces are
  not known, do facets that turn by less than 20 degrees count as one face
- Select all edges that meet at a corner in one step. The ball then rounds the corner too, or a smooth patch does where convex and concave
  edges meet. Rounding them one after the other produces a different corner, or fails
- `fillet_each` takes edges with individual radii. Two of them that meet beside a sharp edge intersect in a line. `fillet_varying` varies the
  radius along an edge that has two ends
- `chamfer_from` measures one distance along the faces that you give, and another distance, or an angle, on the other side
- A size that is too large is never reduced silently. The fault gives the position, the requested size and one that was tried and works.
  `fillet_room` finds the largest one
- Add rounds late. Each one needs room, and the steps after it have to find their edges among more faces
- `without_faces` removes holes, pockets, bosses, rounds and chamfers, if all of their faces are selected. Everything else keeps its name
