# Sketches, outlines and shadows

Most drawings start with known dimensions. This page covers the other cases: points determined by constraints, the outline of a face or of a whole
part, and points from a scanner.

```rust
use feruscad::{Loop, Plane, Point2, Point3, Sketch, SketchRule, Solid, mm};

fn main() -> feruscad::Result<()> {
    // a triangle defined by its three sides. The points only need approximate starting positions
    let at = |x, y| Point2::new(mm(x), mm(y));
    let mut sketch = Sketch::new();
    let [a, b, tip] = [at(0.0, 0.0), at(30.0, 0.0), at(15.0, 20.0)].map(|p| sketch.pin(p));
    sketch.require(SketchRule::At(a, Point2::ORIGIN));
    sketch.require(SketchRule::Horizontal(a, b));
    sketch.require(SketchRule::Distance(a, b, mm(30.0)));
    sketch.require(SketchRule::Distance(a, tip, mm(18.0)));
    sketch.require(SketchRule::Distance(b, tip, mm(24.0)));
    let solved = sketch.solve()?;
    assert_eq!(solved.freedom(), 0);
    let corners = [solved.place(a)?, solved.place(b)?, solved.place(tip)?];
    let wedge = Loop::polygon(&corners)?.extrude(mm(8.0))?;

    // a tray for the wedge, with 0.2 mm of clearance around it
    let tray = Solid::block(mm(40.0), mm(30.0), mm(10.0), Point3::new(mm(15.0), mm(7.0), mm(3.0)))?;
    let pocket = wedge.shadow(Plane::ground())?.offset(mm(0.2))?;
    let tray = tray.cut(&pocket.extrude_on(Plane::ground(), mm(20.0))?)?;
    assert!(tray.common(&wedge.moved(Point3::new(mm(0.0), mm(0.0), mm(0.1)))?).is_err());
    Ok(())
}
```

- `freedom` returns the remaining degrees of freedom of the points. 0 means that the constraints fix all of them. Contradictory constraints are
  refused, and the fault names the one with the largest error
- `shadow` is the silhouette of the whole part seen from the front of a plane. A part fits straight into a pocket of its shadow, with
  all of its undercuts. Holes stay open where you can see through them
- `outline` takes flat faces of a part and returns their drawing and their plane, for a lid, a gasket or a boss directly on the face
- `Wire::area_inside` makes a drawing from a closed planar wire
- `Loop::near_points` fits a smooth outline to scanned points. Pass the typical error of a point as `noise`: larger details are
  kept and smaller ones are smoothed out. It rounds corners, so build outlines that have corners from separate sides, with `Path::near_points`
- `svg_path` returns a drawing as the `d` attribute of an SVG `path` element. Arcs stay arcs

## Files for a laser cutter

A `Blueprint` is a flat drawing in named layers. Export it as a DXF file for a laser cutter, a router or a CAD program, or as an SVG file at real
size.

```rust
use feruscad::{Blueprint, Drawing, LinePurpose, Loop, Path, Plane, SvgLook, mm};

fn main() -> feruscad::Result<()> {
    let outline = Loop::rounded_rectangle(mm(80.0), mm(50.0), mm(6.0))?;
    let hole = Loop::circle(mm(2.6))?.moved((mm(30.0), mm(0.0)))?;
    let plate = Drawing::from(outline).with_holes(&[hole.into()])?;
    let fold = Path::start((mm(0.0), mm(-25.0)))?.line((mm(0.0), mm(25.0)))?;

    let sheet = Blueprint::new("bent plate")?
        .with("plate", &plate)?
        .with_paths("fold", LinePurpose::Fold, &[fold])?;
    // the hole is on the layer plate--holes, as a true circle and not as line segments
    assert!(sheet.dxf()?.contains("\nCIRCLE\n"));
    let svg = sheet.svg(SvgLook::Cut)?;
    assert!(svg.contains("width=\"80mm\" height=\"50mm\""));
    // std::fs::write("plate.svg", svg) saves it

    // projecting a solid from above returns the same drawing
    let solid = plate.extrude(mm(3.0))?;
    let seen = solid.projection(Plane::ground())?;
    assert!((seen.drawing().area() - plate.area()).in_mm2().abs() < 1e-6);
    assert_eq!(seen.faceted_curve_count(), 0);
    Ok(())
}
```

- `with(name, &drawing)` adds material, and its holes go on a layer with the suffix `--holes`. `with_holes_on` sets a different name for that layer
- `with_paths` and `with_outlines` add lines that are not edges of a part. Their `LinePurpose` sets the color: `Cut` is red, `Engrave` black, `Fold`
  green and `Construction` gray. Holes are blue. A path that goes once around a circle becomes one circle in both files
- A layer name can contain letters, digits, `-`, `_` and `.`. It cannot end in `--holes`, so the holes of one layer never
  share the name of another. `plate` and `plate-holes` can coexist, and the holes of both have their own layers. `Cut` and `cut` count as the same name, as they do in a DXF file
- `projection` is the outline of a solid and `cross_section` its intersection with a plane, both with true circles, arcs and straight edges. `shadow` follows the
  facets of the printed part instead, so use that for a pocket. `faceted_curve_count()` returns how many curves are approximated by short lines, because
  the solid stores no circle or ellipse there. For example, a sphere of radius 5 mm cut 0.5 mm above its center leaves a cap.
  Seen from above, its rim has a radius of about 4.975 mm. If you have the original drawing, pass it to the `Blueprint` directly
- `SvgLook::Cut` draws hairlines on a page as large as the drawing. `SvgLook::Picture` fills the areas and leaves a 5 mm margin
- `verified.blueprint(view, only)?` draws a whole design with a layer for each part, as `feruscad export --dxf` does
- A cutting machine removes some material (the kerf). Neither file format stores the kerf, so set it in the software of the machine
