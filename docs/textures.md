# Grips and textures

A knob needs grip grooves, and a vase may need waves, scales or leather over its whole surface. Both follow a face as drawings do
(see [detail.md](detail.md)) and close around the part without a seam. A pattern that does not fit is refused with a size that works.

```rust
use feruscad::{
    Direction, FreeSurface, Grip, GripEnd, GripPattern, HeightMap, Length, OpenEnds, Point3, Solid, SurfaceOptions, Texture,
    TextureSpan, WallSide, degrees, mm,
};

fn main() -> feruscad::Result<()> {
    let knob = Solid::cylinder(mm(15.0), mm(20.0), Point3::ORIGIN)?;
    let side = knob.skin_at(Point3::new(mm(0.0), mm(-15.0), mm(10.0)), Direction::Z)?;

    // crossed grooves 0.6 mm deep in a 16 mm band, fading out at both ends
    let grip = Grip {
        pattern: GripPattern::Diamond(degrees(30.0)),
        pitch: mm(2.5),
        ..Grip::new(mm(16.0))
    };
    let gripped = knob.gripped(&side, grip)?;
    assert_eq!(gripped.grooves, 38);
    assert!(gripped.overhang < degrees(45.0));

    // straight grooves over the whole side, open at both ends
    let coin = Grip {
        pattern: GripPattern::Straight,
        ..Grip::new(mm(22.0)).ending(GripEnd::Open, GripEnd::Open)
    };
    assert!(knob.gripped(&side, coin)?.solid.volume() < knob.volume());

    // a height map: 24 bumps around the part and 5 along it, from end to end
    let bump = |x: f64, y: f64| (16.0 * x * (1.0 - x) * y * (1.0 - y)).min(1.0);
    let map = HeightMap::from_formula(24, 24 * 5, |x, y| bump(x, (5.0 * y).fract()))?;
    let whole = knob.whole_skin_at(Point3::new(mm(0.0), mm(-15.0), mm(10.0)), Direction::Z)?;
    let bumps = Texture {
        relief: mm(0.8),
        ..Texture::new(TextureSpan::Around(24), whole.length)
    };
    let dented = knob.engraved_texture(&map, &whole.skin, bumps, OpenEnds::Both)?;
    assert!(dented.solid.volume() < knob.volume() && dented.triangles < 200_000);

    // a patch of it that fades out over 2 mm, so that it has no visible edge
    let patch = Texture {
        fade: mm(2.0),
        ..Texture::new(TextureSpan::Width(mm(12.0)), mm(12.0))
    };
    let raised = knob.raised_texture(&map, &side, patch)?;
    assert!(raised.solid.volume() > knob.volume());

    // a cover with a round ridge, which is not a simple shape, and a texture over its whole front
    let ridge = |along: f64, up: f64| {
        let height = mm(4.0) * (std::f64::consts::PI * along).sin();
        Point3::new(mm(30.0) * along, mm(20.0) * up, height)
    };
    let cover = FreeSurface::along(3, 9, SurfaceOptions::default(), ridge)?;
    let wall = cover.with_thickness(mm(2.0), WallSide::Back)?;
    let front = cover.whole_skin(Length::ZERO)?;
    let size = front.size();
    let scales = Texture::new(TextureSpan::Width(size.x - mm(0.1)), size.y - mm(0.1));
    let covered = wall.raised_free_texture(&map, &front, scales)?;
    assert!(covered.solid.volume() > wall.volume());
    Ok(())
}
```

- A grip works on every surface of revolution, outside or in a hole, with the up direction along the axis. It never protrudes,
  so the part still fits where it fitted before. `gripped.pitch` is the pitch, adjusted to a whole number of grooves
- Grooves fade out at the ends of the band. `GripEnd::Open` is for a band that passes the end of the part on that side.
  There the grooves continue through a lid, a bevel, a shoulder or a slanted, coped or notched end. The grip is refused if the grooves would break into the inside of a
  tube, or run over a hole, a groove around the part or a step that is lower than they are deep
- A height map has rows of numbers from 0 to 1, from top to bottom. `HeightMap::stretched` accepts any numbers, such as the gray values of a
  photo
- `TextureSpan::Width` applies one map around the point, on every face that has a skin. `TextureSpan::Around` repeats copies side by side all the way
  around, so the left edge of the map must match its right edge. On a closed ring, the top must match the bottom too
- `whole_skin_at` measures a whole surface of revolution from end to end, with its tangent neighbors: the side of a vase, a sphere or a ring
- `raised_texture` ends at the edge of the face. `engraved_texture` can also run off the part, with `OpenEnds`, so that no rim is left
- `cell` is the resolution. Cells merge where the map is flat, so a finer one costs little there. On a face that narrows, the cells do too, and
  `least_cell` and `largest_cell` give the range
- `overhang` gives the steepest overhang angle when the part stands upright
- The solid does not store a skin for a free surface, so take it from the surface itself: `skin_at` at fractions of its rows and columns, or
  `whole_skin` centered on all of it. Both take the offset of the part's face in front of the surface: 0 for a filled one, and
  minus the wall thickness for the other side of `WallSide::Back`. `raised_free_texture` and `engraved_free_texture` apply the map to it. The map
  stretches with the surface, and `skew` gives how far its corners deviate from a right angle. Put drawings on such a face with `raised_along`
- A relief or a depth must be larger than the facet error of the part, a few hundredths of a mm. The fault gives the minimum
