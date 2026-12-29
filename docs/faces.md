# Faces and edges

A step such as a round or a second hole needs to know which face or edge it works on. Select one by name or by its properties, never by an
index, so that the model still works at other sizes.

```rust
use feruscad::{Direction, FaceName, Point3, Solid, Surface, edges, faces, mm};

fn main() -> feruscad::Result<()> {
    let (width, height) = (mm(60.0), mm(5.0));
    let plate = Solid::block(width, mm(40.0), height, Point3::ORIGIN)?.named("plate")?;
    let post = Solid::cylinder(mm(6.0), mm(12.0), Point3::ORIGIN)?.named("post")?;
    let part = plate.join(&post)?;

    // by name: the end cap of a block is its top, and side 0 of 1 is the wall of a cylinder
    let (post, plate) = (FaceName::feature("post"), FaceName::feature("plate"));
    let foot = part.named_edges(&post.side(0, 1), &plate.end())?;
    let Surface::Cylinder { radius, .. } = part.named_surface(&post.side(0, 1))? else {
        unreachable!("a post is round")
    };
    assert_eq!(radius, mm(6.0));

    // by geometry: the highest flat face with an upward normal
    let top = part.find_face(&faces().facing(Direction::Z).at_distance(mm(12.0), Point3::ORIGIN))?;
    assert_eq!(top.center().z, mm(12.0));
    assert_eq!(part.find_edges(&edges().round().concave())?, foot);

    // no post has this radius, and the fault has the radius that exists
    let fault = part.find_face(&faces().cylinder().with_radius(mm(7.0))).unwrap_err();
    assert_eq!(fault.code.as_str(), "not_found");
    assert_eq!(fault.measured, Some(mm(6.0).into()));
    Ok(())
}
```

## Names

- `solid.named("post")` names a shape. Call it right after creating the shape. Moves, joins and cuts keep the name on its faces
- `start()` and `end()` are where a sweep begins and ends: the bottom and the top of a block, or the floor of a hole that was cut with a
  named cylinder. `side(n, of)` is one wall. A block has four: front, right, back and left
- `with_new_faces_named("pocket", &before)` names the faces that an edit added, and `with_faces_named` a face that you found
- `named_surface` returns the plane, axis or radius, even if the face is in several pieces. `named_faces` and `named_edges` return the selection for a step
- A name never moves to another face. If its face is gone or was merged with a neighbor, or the outline has a different number of sides, you get a
  fault that says so and names what is left

## Descriptions

- `faces()`, `edges()` and `corners()` start a selector. Each call narrows it: `edges().round().with_radius(mm(3.0)).on_plane(top)`
- `find_face` and `find_edge` require exactly one match. `find_faces` and `find_edges` require at least one, for a step that works on all of them
- `facing` uses the mean direction of a round face, so a dome on top faces up. A face that goes all the way around, such as the shoulder
  of a bottle, a rounded rim or a pipe bend, has no direction and never matches
- `not`, `or` and `any_of` combine selectors. `beside` and `between` match by adjacent faces
- `solid.topology()` answers further queries about one solid: `edges_of`, `faces_of`, `names_of`, `drawing_of`, `first_face`

A face, an edge or a selection belongs to the solid that it was found on. After a cut, find it again.
