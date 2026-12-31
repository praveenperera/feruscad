# STEP files

Manufacturers of motors, sensors and bearings publish STEP files of their products. A model can read such a file, extract its dimensions and build a part around
it. CAD programs such as Fusion, FreeCAD and SolidWorks open a STEP file as solids that can be measured, cut and joined with
others, and a model can write one for them. For FreeCAD, a [document with sketches and features](freecad.md) keeps the dimensions editable.

## A part around something you bought

Do not open the file in a text editor, since it has thousands of lines of numbers. `listing` summarizes its contents:

```rust
use feruscad::{Point3, Solid, StepFile, features, mm};

fn main() -> feruscad::Result<()> {
    let bytes = std::fs::read("tests/samples/motor.step").expect("the file is there");
    let file = StepFile::read(&bytes)?;
    println!("{}", file.listing("motor.step"));

    // a cap over the front of the motor, open at the bottom: the body is 42.3 mm wide and ends at 40 mm,
    // with a ring of 22 mm on it and screw holes that are 31 mm apart
    let (room, wall) = (0.3, 3.0);
    let inside = 42.3 + 2.0 * room;
    let outside = inside + 2.0 * wall;
    let block = |side: f64, height: f64, middle: f64| {
        Solid::block(mm(side), mm(side), mm(height), (mm(0.0), mm(0.0), mm(middle)))
    };
    let cap = block(outside, 20.0, 40.0 + wall - 10.0)?.cut(&block(inside, 17.0, 40.0 - 8.5)?)?;
    let ring = Solid::cylinder(mm(11.0 + room), mm(5.0), (mm(0.0), mm(0.0), mm(39.0)))?;
    let screw = |x: f64, y: f64| Solid::cylinder(mm(1.7), mm(5.0), (mm(x), mm(y), mm(39.0)));
    let far = 31.0 / 2.0;
    let screws = [screw(far, far)?, screw(-far, far)?, screw(far, -far)?, screw(-far, -far)?];
    let cap = cap.cut(&ring)?.cut_all(&screws)?;

    // the solid provides the exact dimensions too, and shows whether both fit
    let motor = file.body("motor")?.solid()?;
    let holes = motor.find_features(&features().holes().with_radius(mm(1.25)))?;
    assert_eq!(holes.len(), 4);
    assert!((holes[0].at() - Point3::from((mm(0.0), mm(0.0), mm(40.0)))).z.in_mm().abs() < 1e-9);
    let lifted = cap.moved((mm(0.0), mm(0.0), mm(0.5)))?;
    assert!(lifted.common(&motor).is_err_and(|e| e.code.as_str() == "nothing_left"));
    Ok(())
}
```

For the synthetic motor used in the tests it prints:

```text
motor.step: 2 bodies. Lengths in mm, places as (x, y, z)
whole: 48.3 x 42.3 x 60, from (-21.15, -21.15, 0) to (27.15, 21.15, 60)
body 1 "motor": 42.3 x 42.3 x 60, from (-21.15, -21.15, 0) to (21.15, 21.15, 60), about 71300 mm3
  shaft 5 wide and 18 long, then 22 wide and 2 long, along z, from (0, 0, 60) to (0, 0, 40), with a flat 2 from its middle toward +x from (0, 0, 45) to (0, 0, 60)
  4 holes, each 2.5 wide and 4.5 deep, open toward +z, 31 x 31 apart around (0, 0, 40): (-15.5, -15.5, 40), (-15.5, 15.5, 40), (15.5, -15.5, 40), (15.5, 15.5, 40)
```

followed by flat faces and the plug. The largest items come first, the output stays under 4,000 characters, and the last line counts what did not
fit. `listing_of("motor.step", "plug")` gives more detail about one body, by its name or number.

- **Model with those numbers**, in the coordinates of the file, so that both parts can be compared
- **Add clearance.** The file has the nominal dimensions. A printed pocket needs about 0.3 mm on every side to drop over the part. In most
  files a threaded hole has its core diameter, such as 2.5 mm for M3, and an M3 screw passes through a hole of 3.4 mm
- **Measure the part you buy**, since manufacturers change their products
- **A line that starts with `NOT READ` names a body that is missing** from all measurements, with the reason and the bounding box of its edges.
  Leave room for that box

`body(..)` returns the `solid()` where it was drawn, and `placed()` with one copy per position in the assembly. `solids()` returns every body at
every position, and fails if one of them cannot be read.

## What can be read

- AP203, AP214 and AP242 in any unit. All lengths are converted to millimeters. A body without a length unit is a fault.
  Different parts of an assembly can use different units. Within one context, the reader allows rounding in repeated
  length or plane angle conversions. For each quantity it uses the smallest scale and rejects the file if the spread
  exceeds `1e-8` times the largest scale. Angles default to radians only when no plane angle unit is declared
- Assemblies, with every copy in its position. Duplicate names get a number
- Flat, cylindrical, conical, spherical, toroidal and spline faces, and faces made by revolving or extruding a circle, an ellipse or a
  spline. A torus whose tube extends past its axis is supported too, as a dome or a spindle
- Many programs write simple faces as splines. Such a face is reported as the plane, cylinder, cone, sphere or torus that it represents, if it
  matches it within 0.0002 mm
- `free-form faces without a radius to name` are all others, such as the curved shell of a housing. Leave room for their bounding box
- Not supported yet: offset faces, revolved or extruded lines, hyperbolas and parabolas, trimmed curves that run
  backward, and rare kinds. A body with one of these is reported, and the others are still read
- Dimensions, axes and radii are exact. The solid has flat facets within 0.01 mm of its surfaces, or 0.014 mm in the middle of a facet on a
  sphere or a torus. A thin facet right next to an edge can deviate by 0.02 mm. The listing therefore rounds volumes and areas to three digits

In a listing, `through` means that the axis of a hole exits the part. A hole that ends on a slope is measured on its axis, and `up to
10 deep` means that an end is uneven. A `flat` on a shaft extends from one round side to the other, and a `groove or step` is
narrower, such as a keyway. Copies in a different orientation have a line that starts with `turned`.

## Write one

You do not need a STEP file for printing: open the exported design in the slicer.

```rust
use feruscad::{Color, Move, Solid, StepAssembly, StepSchema, mm, write_step};

fn main() -> feruscad::Result<()> {
    let plate = Solid::block(mm(40.0), mm(20.0), mm(4.0), (mm(0.0), mm(0.0), mm(2.0)))?;
    let bolt = Solid::cylinder(mm(3.0), mm(12.0), (mm(0.0), mm(0.0), mm(4.0)))?;

    // one part
    let file = write_step("plate", &plate)?;
    assert_eq!((file.body_count(), file.face_count()), (1, 6));

    // several, with colors and copies. The bolt is stored once, with two placements
    let steel = Color::rgb(160, 165, 170);
    let places = [-12.0, 12.0].map(|x| Move::shift((mm(x), mm(0.0), mm(0.0))));
    let mount = StepAssembly::new("mount")?
        .with("plate", &plate)?
        .with_copies("bolt", bolt.painted().with_color(steel), places)?
        .write()?;
    assert_eq!(mount.body_count(), 2);
    // the bolt is stored as an exact cylinder with a radius, not as flat facets
    assert_eq!((mount.exact_curve_count(), mount.faceted_curve_count()), (1, 0));
    assert!(mount.text().starts_with("ISO-10303-21;"));
    // std::fs::write("mount.step", mount.text()) saves it

    // the same part for a program that requires AP242
    let new = StepAssembly::new("plate")?.with("plate", &plate)?.write_as(StepSchema::Ap242)?;
    assert_eq!((new.body_count(), new.schema()), (1, StepSchema::Ap242));
    Ok(())
}
```

Export a whole design for a CAD program with `verified.step_assembly()?.write()?`. Every part is in its assembled position, with its name and the colors
of its filaments. Parts with the same shape and color are stored once, as copies with individual names. When you read the file back with `StepFile`,
such copies are one body with several positions, under the name of the first. Only a verified design has this call, so the checks must pass first.
For a web page or a phone, `verified.glb()?` writes the same parts as a [GLB file](files.md#a-glb-file-for-a-page-or-a-phone).

The STEP assembly keeps the nominal shape of each piece, including cuts for joints and loose pins.
First-layer relief compensates for the spread of a print. It changes the STL and 3MF files, including plates,
and the checks on the print. It leaves STEP unchanged. For example, the bore of a gear keeps its modeled
diameter all the way through in STEP. The print can have a wider bore in the first layer.

### What is exact, and what is not

- **Cylinders, cones, spheres and tori are exact**, with the radius of the model. A CAD program can read the diameter of a hole, find its
  axis and change it. Their edges are lines, circles, ellipses and hyperbolas, or, where two round faces
  intersect, a spline within 0.0000001 mm of both faces
- A hemisphere or a spherical zone uses the axis of its circular rims. When two openings have room around
  opposite poles, a seam joins the rims. The file gives both sides of the seam in surface coordinates.
  On a sharp bend between two narrow openings, up to 45 degrees from axis to rim, both lie along the
  equator and the seam runs behind them. This lets a CAD program repair the bead chain without separating
  the beads. When one of them is wider, such as the flat side of a dome with a hole beside its axis, one
  pole is on the axis of the wide opening. The seam then runs from the other pole to the wide rim, behind
  the small opening
- A thread root, crest or conical lead-in can wind around the axis more than once. The file divides the face
  into shorter pieces so a cut or a join can follow each turn separately. A section must stay inside the face
  and clear any slots. If the divided solid fails its checks, the exporter checks the original faces again.
  The pitch, diameters and flank surfaces stay the same
- **Smooth B-spline surfaces are exported as open `B_SPLINE_SURFACE_WITH_KNOTS`** (or rational NURBS for circular spring wire coils)
  on compression springs, helical threads, worm screws, spur/internal/helical gear flanks, and smooth lofts (`LoftCourse::Smooth`).
  A smooth loft through three or more sections without tips has cubic walls with C2 continuity along the loft.
  Each interior section has a single knot. The loft keeps the straight sides and corners of drawn polygons.
  For a curved tooth flank, draw tangent curves between its root and tip and select `course: .Smooth(bulge: 0.1mm)`
  with a bulge limit that fits the design
- The kernel's `loft` joins drawn edges in order. For each twisted wall between straight edges, it writes a degree-one
  B-spline in both directions, with a knot at every section. Flat walls stay planes. The SDK's `Solid::loft` and the
  language's `loft` do the same for ruled lofts without tips when the outlines match edge by edge. A direct call to
  the kernel's `loft_shaped` with `LoftCourse::Ruled` keeps the twisted walls as facets
- For a smooth loft, the fit includes the space between adjacent points on each matched outline. For round spring wire, it
  includes the space between rings. A short last stretch can share more rings with the preceding stretch to keep the fit cubic.
  For screws and helical gears, the error includes the fit to the flank, the turn around the axis and the rise along it.
  A worm can use more intervals from root to tip than the print mesh to follow the involute more closely. Fitting a spline to a gear tooth keeps
  the original facet error bound for tolerance checks. If the bound exceeds the chord tolerance, the affected
  surface uses facets
- **Other curved faces are flat facets**, within 0.01 mm of the curve: a wall along a general free-form surface without an exact patch,
  and a curved face whose edge touches or nearly touches another one, such as a hole tangent to a side. `faceted_curve_count()` returns
  their number. Tell the recipient their dimensions
- A solid from an STL file or another mesh has no curved faces, so all of its faces are flat
- Flat faces are not divided. The top of a plate with ten holes is one face with ten holes in it. Different colors in one plane split it into one face
  per color
- A corner of the solid between two facets moves onto the exact surface, usually by less than 0.01 mm. In the file, corners, edges
  and faces match within 0.0000001 mm. `off()` returns the largest difference
- Every separate body is a separate solid, and cavities are preserved
- The file uses millimeters and the AP214 format, which almost all programs read. `write_as(StepSchema::Ap242)` on a `StepAssembly`, or
  `--step-schema ap242` of the command, writes AP242 instead, with the same solids, surfaces, placements, names and colors. It declares the first
  edition, of 2014. It has no tolerances or notes, because a design does not contain any

`with_group` places an assembly inside another one. A placement can only rotate and translate. A mirrored part is a different part, so
mirror the solid itself.

### Large files

A curved surface that is not exact costs about 0.7 kB for each facet. If a file would exceed 45 MB, the writer tries to save space
by listing only the corners of flat faces. It starts with the part that has the most faces. Parts with exact or smooth curved surfaces
always keep full edges (`ADVANCED_BREP_SHAPE_REPRESENTATION`). In AP242, parts with enclosed hollows also keep full edges.

`is_short()` tells you if any part uses corner lists. `is_mixed()` tells you if the file has both forms.
Open CASCADE reads both forms, and so does FreeCAD, which uses it. Other programs were not tested with the shorter form. If one refuses it, use fewer
cells for a texture.

## Change a file and write it again

`whole()` reads every body of a file with its name, color, positions and IDs, so that you can change some of them and write the complete file again:

```rust
use feruscad::{Drill, Direction, Solid, StepAssembly, StepFile, StepSchema, mm};

fn main() -> feruscad::Result<()> {
    let plate = Solid::block(mm(30.0), mm(20.0), mm(4.0), (mm(0.0), mm(0.0), mm(2.0)))?;
    let bought = StepAssembly::new("bought")?.with("plate", &plate)?.write()?;

    let whole = StepFile::read(bought.text().as_bytes())?.whole()?;
    let hole = Drill::through((mm(8.0), mm(0.0), mm(4.0)), -Direction::Z, mm(2.5));
    let drilled = whole.solid("plate")?.drill(hole)?;
    let file = whole.with("plate", &drilled)?.assembly("changed")?.write_as(StepSchema::Ap242)?;
    // six flat faces and an exact cylinder
    assert_eq!((file.face_count(), file.exact_curve_count()), (7, 1));
    Ok(())
}
```

- **`whole()` fails if anything is unreadable.** It returns the names and reasons of all bodies that cannot be read, so an incomplete file cannot pass
  as complete. In the language, `file.read_step()?.whole()?` does the same. `lost()` lists such bodies. To continue without
  them, read each `body` that you need
- **Points, curves and axes outside the bodies do not count as lost.** Designers often leave the axis of a hole or a sketch in a file. `references()` and
  the listing count them, and they are not written again
- Any edit of a solid works: `drill`, `resize_feature` for a bore, `push_faces`, `fillet`, `cut` and `join`. Faces that the edit does not
  touch keep their exact surface. See [editing.md](editing.md)
- **A change applies to every copy or to one.** `with(name, solid)` replaces the body at all of its positions, including those where `with_copy` set a different
  solid. `with_copy(name, 2, solid)` changes only the second copy. `with_other_copies(name, solid)` changes all copies without an individual
  solid. The last call wins
- **IDs are preserved.** `definition(name)` is the part ID in the file, and `copies(name)` has the ID and position of each copy. Both are in the new
  file. A copy with its own solid becomes a new part there, with the ID `part@copy`. An ID has at most 250 bytes. A longer combined ID
  is truncated, and a digest at its end keeps it unique
- Format data other than bodies is not written again: groups of parts, notes, tolerances, layers and materials. Names are truncated to 60 bytes
- The body of a file has no construction steps. In a [FreeCAD document](freecad.md) it is a fixed surface of flat facets, and only what you cut or join
  afterwards is an editable feature

When a `.fcad` model uses one body from a file that also has an unreadable one, `feruscad export` with `--step`, `--fcstd`, `--history`, `--ipt`, `--sldprt` or `--f3d` warns that
none of the resulting files is complete. With `--json`, `export.bought` has `is_whole`, `unread` and `beside` for each STEP file.

## Faults

When reading:

- `bad_file` and `file_too_large` with the line, when the file itself is damaged. Damage in one body does not affect the others
- `empty_file` when it contains no body
- `not_found` when no body has the name, with the available names, and `several` when more than one matches
- `unread_content` for a body with an unsupported kind of face or edge, or with only surfaces that enclose no volume. `whole()` fails with it when any body is lost
- `undecided` when surfaces are nested and the file does not say which of them is a cavity
- `bad_file` with `measured` and `required` when an edge does not lie on its face
- `open_surface`, `tangled` and others with a position when the faces do not form a solid
- `bad_place` when the assembly stretches or mirrors a body

When writing:

- `file` when there is no part
- `file_too_large` when an AP242 file with enclosed hollows still exceeds 45 MB after the other parts compact. Use fewer facets
  or write the parts to separate files
- `bad_mesh` with the position where an edge, a wall or a slit is thinner than about 0.0000003 mm. A program would merge both sides
  and produce a broken solid
- `bad_place` for a placement that stretches or mirrors
