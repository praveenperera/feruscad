# Drawings on faces

A label on a knob, an arrow in a lever or a slot in a tube starts as a flat drawing. Apply it to a face, and it follows the
surface at a uniform height. The part is never damaged: anything that does not fit is a fault with the position, and with a
size that works if a size is the cause.

```rust
use feruscad::{Direction, Drawing, Loop, Plane, Point2, Point3, Solid, mm};

fn main() -> feruscad::Result<()> {
    let tube = Solid::cylinder(mm(15.0), mm(40.0), Point3::ORIGIN)?
        .cut(&Solid::cylinder(mm(12.0), mm(42.0), Point3::new(mm(0.0), mm(0.0), mm(-1.0)))?)?;

    // the front wall, with the drawing upright
    let front = tube.skin_at(Point3::new(mm(0.0), mm(-15.0), mm(20.0)), Direction::Z)?;
    let arrow: Drawing = Loop::polygon(&[
        Point2::new(mm(-6.0), mm(-3.0)),
        Point2::new(mm(6.0), mm(0.0)),
        Point2::new(mm(-6.0), mm(3.0)),
    ])?
    .into();
    let marked = tube.raised(&arrow, &front, mm(0.8))?;
    assert!(marked.volume() > tube.volume());

    // the edge of a 12 by 6 mm label, as a 3D curve that follows the wall
    let edge = Loop::rectangle(mm(12.0), mm(6.0))?.on_skin(&front)?;
    assert!(edge.is_closed() && (edge.length() - mm(36.0)).abs() < mm(0.01));

    // the wall is 3 mm thick, so this cut would break through into the bore
    let fault = tube.engraved(&arrow, &front, mm(3.5)).unwrap_err();
    assert_eq!(fault.code.as_str(), "through_wall");
    assert_eq!(fault.measured, Some(mm(3.5).into()));

    // a slot through the wall leaves the opposite side intact
    let slot = Loop::rounded_rectangle(mm(14.0), mm(5.0), mm(2.5))?.drawing();
    let vented = tube.pierced(&slot, &front)?;
    assert_eq!(vented.surface_count(), 1);

    // onto any other shape a drawing is projected along a direction
    let egg = Solid::sphere(mm(20.0), Point3::ORIGIN)?;
    let above = Plane::facing(Point3::new(mm(0.0), mm(0.0), mm(30.0)), Direction::Z)?;
    let marked = egg.engraved_along(&arrow, above, mm(1.0))?;
    assert!(marked.longest_stretch < 1.1 && marked.least_depth > mm(0.9));
    Ok(())
}
```

- `skin_at` takes a point on a flat face or on any surface of revolution: a cylinder, a cone, a sphere, a torus, the side of
  a vase. The second value is the up direction of the drawing. It works the same way inside a hole. One skin can be reused for several
  drawings, and for every part derived from the first one
- A cylinder and a cone bend the drawing like paper, so its lengths are preserved. On a sphere it gets narrower with distance from the point, and can extend 1.13
  radii from it. On other surfaces of revolution the width is exact at the height of the point, and up to 1.25 times wider or
  narrower elsewhere. On a cylinder and a vase it can continue over the edge onto a tangent face
- `skin.place(point, height)` returns where a point of the drawing ends up, and `skin.turn_length()` the maximum length of a drawing around the
  part
- `on_skin` of a `Loop` or a `Path` returns its line on the face as a `Wire`, for a [surface](surfaces.md) that starts there. A path can go around
  the part more than once
- The sides of an engraved or raised drawing follow its lines at every depth, to within 0.03 mm at the standard fineness, even where a slanted
  line crosses a round wall
- `pierced` stops in the first empty space behind the wall. A solid part has none, so cut a long solid out of it instead
- `raised_along` and `engraved_along` work on every shape. The surface can slope until a line of the drawing is stretched by a factor of 1.25.
  `Projection::from(plane).with_stretch(1.6)?` allows more
- The projection starts at the plane. Each area lands on the first surface below it, and anything above the plane is ignored. Place the
  plane above the whole part, or between a roof and a floor to reach the floor. A plane inside the material is refused with `blocked`. Each
  area must land entirely on one continuous surface: an area that is half on a shelf and half on the floor next to it, across a step, or over a hole, is refused with `off_face`
- `solid.unrolled_at` returns the boundary of a face as a drawing. Edit it, and map it back with its `skin()`, for example to make a frame
- Text is a drawing as well: `font.draw_with("MAX", mm(6.0), &options)?`. Around a cone a straight line of text drifts away from the edge.
  Set `bend` of its options to `skin.bend()` to keep it level
- `with_new_faces_named("label", &before)` names the faces of a detail for later steps, see [faces.md](faces.md)
- Pass all areas that belong together in one call. Areas that meet on the surface are refused

Grip grooves and patterns that cover a face are in [textures.md](textures.md). Two-color drawings and the nozzle limits for
fine details are in [inlays.md](inlays.md).
