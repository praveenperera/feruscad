# Sketches, outlines and shadows

Most drawings start with sizes that you know. This page is for the others: points that follow from rules, the outline of a face or of a whole
part, and points from a scanner.

```rust
use feruscad::{Loop, Plane, Point2, Point3, Sketch, SketchRule, Solid, mm};

fn main() -> feruscad::Result<()> {
    // a triangle by its three sides. The points only have to start near their places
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

    // a tray that the wedge drops into, with 0.2 mm around it
    let tray = Solid::block(mm(40.0), mm(30.0), mm(10.0), Point3::new(mm(15.0), mm(7.0), mm(3.0)))?;
    let pocket = wedge.shadow(Plane::ground())?.offset(mm(0.2))?;
    let tray = tray.cut(&pocket.extrude_on(Plane::ground(), mm(20.0))?)?;
    assert!(tray.common(&wedge.moved(Point3::new(mm(0.0), mm(0.0), mm(0.1)))?).is_err());
    Ok(())
}
```

- `freedom` says in how many ways the points can still move. 0 means that the rules fix all of them. Rules that contradict each other are
  refused, and the fault names the one that is farthest from being met
- `shadow` is the outline of the whole part as you see it from the front of a plane. A part fits straight into a pocket of its shadow, with
  all of its undercuts. Holes stay open where you can look through them
- `outline` takes flat faces of a part and gives their drawing and their plane, for a lid, a gasket or a boss right on the face
- `Wire::area_inside` makes a drawing of a closed wire that lies in one plane
- `Loop::near_points` draws a smooth outline close by scanned points. Give it the typical error of a point as `noise`: details that are larger
  stay and the rest goes. It rounds corners, so draw outlines with corners side by side, with `Path::near_points`
- `svg_path` gives a drawing as the text that a `path` element of an SVG file takes. Arcs stay arcs

## Files for a laser cutter

A `Blueprint` is a flat drawing in named layers. It becomes a DXF file for a laser cutter, a router or a CAD program, or an SVG file in its real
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
    // the hole is on the layer plate--holes, and it is a circle and not a row of lines
    assert!(sheet.dxf()?.contains("\nCIRCLE\n"));
    let svg = sheet.svg(SvgLook::Cut)?;
    assert!(svg.contains("width=\"80mm\" height=\"50mm\""));
    // std::fs::write("plate.svg", svg) saves it

    // a solid seen from above gives the same drawing back
    let solid = plate.extrude(mm(3.0))?;
    let seen = solid.projection(Plane::ground())?;
    assert!((seen.drawing().area() - plate.area()).in_mm2().abs() < 1e-6);
    assert_eq!(seen.faceted_curve_count(), 0);
    Ok(())
}
```

- `with(name, &drawing)` adds material, and its holes go on a layer whose name has `--holes` at the end. `with_holes_on` names that layer
- `with_paths` and `with_outlines` add lines that are no edge of a part. Their `LinePurpose` sets the color: `Cut` is red, `Engrave` black, `Fold`
  green and `Construction` gray. Holes are blue. A path that goes once around a circle gives one circle in both files
- The name of a layer has letters, digits, `-`, `_` and `.`. It does not end in `--holes`, so the holes of one layer never
  share the name of another. `plate` and `plate-holes` go side by side, and the holes of both have layers of their own. `Cut` and `cut` count as the same, as they do in a DXF file
- `projection` is the outline of a solid and `cross_section` what a plane cuts of it, both with the true circles, arcs and straight edges. `shadow` follows the
  facets of the printed part instead, so take that for a pocket. `faceted_curve_count()` tells how many curves are rows of short lines, because
  the solid knows no circle or ellipse there. For example, a sphere of radius 5 mm cut 0.5 mm above its center leaves a cap.
  Seen from above, its rim has a radius of about 4.975 mm. Give the drawing itself to the `Blueprint` where you have it
- `SvgLook::Cut` draws hairlines on a page as large as the drawing. `SvgLook::Picture` fills the areas and leaves 5 mm around them
- `verified.blueprint(view, only)?` draws a whole design with a layer for each part, as `feruscad export --dxf` does
- A machine that cuts takes some material away. Neither file has room for that, so set the width of the cut in its program
