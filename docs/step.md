# STEP files

Makers of motors, sensors and bearings offer a STEP file of each. A model reads it, finds the sizes in it and draws a part around
them. CAD programs such as Fusion, FreeCAD and SolidWorks open a STEP file as solids that they can measure, cut and join with
others, and a model can write one for them. For FreeCAD, a [document with sketches and features](freecad.md) can be changed by its sizes.

## A part around something you bought

Do not open the file, since it has thousands of lines of numbers. `listing` says what is in it:

```rust
use feruscad::{Point3, Solid, StepFile, features, mm};

fn main() -> feruscad::Result<()> {
    let bytes = std::fs::read("tests/samples/motor.step").expect("the file is there");
    let file = StepFile::read(&bytes)?;
    println!("{}", file.listing("motor.step"));

    // a cap over the front of the motor, open below: the body is 42.3 mm wide and ends at 40 mm,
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

    // the sizes come from the solid too, which keeps the exact ones, and it shows whether both fit
    let motor = file.body("motor")?.solid()?;
    let holes = motor.find_features(&features().holes().with_radius(mm(1.25)))?;
    assert_eq!(holes.len(), 4);
    assert!((holes[0].at() - Point3::from((mm(0.0), mm(0.0), mm(40.0)))).z.in_mm().abs() < 1e-9);
    let lifted = cap.moved((mm(0.0), mm(0.0), mm(0.5)))?;
    assert!(lifted.common(&motor).is_err_and(|e| e.code.as_str() == "nothing_left"));
    Ok(())
}
```

For the made-up motor of the tests it prints:

```text
motor.step: 2 bodies. Lengths in mm, places as (x, y, z)
whole: 48.3 x 42.3 x 60, from (-21.15, -21.15, 0) to (27.15, 21.15, 60)
body 1 "motor": 42.3 x 42.3 x 60, from (-21.15, -21.15, 0) to (21.15, 21.15, 60), about 71300 mm3
  shaft 5 wide and 18 long, then 22 wide and 2 long, along z, from (0, 0, 60) to (0, 0, 40), with a flat 2 from its middle toward +x from (0, 0, 45) to (0, 0, 60)
  4 holes, each 2.5 wide and 4.5 deep, open toward +z, 31 x 31 apart around (0, 0, 40): (-15.5, -15.5, 40), (-15.5, 15.5, 40), (15.5, -15.5, 40), (15.5, 15.5, 40)
```

and then flat faces and the plug. The largest things come first, the answer stays under 4,000 letters, and what did not fit is counted
in the last line. `listing_of("motor.step", "plug")` tells more about one body, by its name or number.

- **Model with those numbers**, in the places of the file, so that both parts can be compared
- **Add room.** The file has the size that the maker aims for. A printed pocket needs about 0.3 mm on every side to drop over it. A
  threaded hole is in most files as wide as its core, such as 2.5 mm for M3, and an M3 screw goes through a hole of 3.4 mm
- **Measure what you buy**, since makers change parts
- **A line that starts with `NOT READ` names a body that is missing** from all sizes, with the reason and the box around its edges.
  Leave room for that box

`body(..)` gives the `solid()` where it was drawn and `placed()` with one for each place in the assembly. `solids()` has every body at
every place, and fails when one of them cannot be read.

## What can be read

- AP203, AP214 and AP242 in any unit. All lengths come out in millimeters. A body whose unit is not in the file is a fault
- Assemblies, with every copy at its place. A name that is there twice gets a number
- Flat, cylindrical, conical, spherical, ring-shaped and spline faces, and those that a circle, an ellipse or a spline leaves behind
  when it is turned or pulled. A ring whose tube reaches past its axis is there too, as a dome or a spindle
- Many programs write plain faces as splines. Such a face is told as the plane, cylinder, cone, ball or ring that it is, if it
  follows it within 0.0002 mm
- `free-form faces without a radius to name` are all others, such as the soft shell of a housing. Leave room for the box around them
- Not yet: faces at a distance from another one, turned or pulled lines, hyperbolas and parabolas, curves that are cut off and run
  backward, and rare kinds. A body with one of these says so, and the others still come out
- Sizes, axes and radii are exact. The solid has flat facets within 0.01 mm of its surfaces, or 0.014 mm in the middle of a facet on a
  ball or a ring. A thin facet right beside an edge may be 0.02 mm off. So the listing gives volumes and areas to three digits

In a listing, `through` means that the axis of a hole leaves the part. A hole that ends on a slope is measured on its axis, and `up to
10 deep` means that an end is uneven. A `flat` on a shaft reaches from one round side to the other, and a `groove or step` is
narrower, such as one for a key. Copies that lie another way round have a line that starts with `turned`.

## Write one

For printing you do not need a STEP file: give the slicer the exported design.

```rust
use feruscad::{Color, Move, Solid, StepAssembly, StepSchema, mm, write_step};

fn main() -> feruscad::Result<()> {
    let plate = Solid::block(mm(40.0), mm(20.0), mm(4.0), (mm(0.0), mm(0.0), mm(2.0)))?;
    let bolt = Solid::cylinder(mm(3.0), mm(12.0), (mm(0.0), mm(0.0), mm(4.0)))?;

    // one part
    let file = write_step("plate", &plate)?;
    assert_eq!((file.body_count(), file.face_count()), (1, 6));

    // several, with colors and copies. The bolt is in the file once, at two places
    let steel = Color::rgb(160, 165, 170);
    let places = [-12.0, 12.0].map(|x| Move::shift((mm(x), mm(0.0), mm(0.0))));
    let mount = StepAssembly::new("mount")?
        .with("plate", &plate)?
        .with_copies("bolt", bolt.painted().with_color(steel), places)?
        .write()?;
    assert_eq!(mount.body_count(), 2);
    // the bolt is a cylinder with a radius in the file, not a ring of flat faces
    assert_eq!((mount.exact_curve_count(), mount.faceted_curve_count()), (1, 0));
    assert!(mount.text().starts_with("ISO-10303-21;"));
    // std::fs::write("mount.step", mount.text()) saves it

    // the same part for a program that asks for AP242
    let new = StepAssembly::new("plate")?.with("plate", &plate)?.write_as(StepSchema::Ap242)?;
    assert_eq!((new.body_count(), new.schema()), (1, StepSchema::Ap242));
    Ok(())
}
```

A whole design goes to a CAD program as `verified.step_assembly()?.write()?`, with every part where it belongs, its name and the colors
of its filaments. Parts with the same shape and color are in the file once, as copies with a name each. Read back with `StepFile`,
such copies are one body with several places, under the name of the first. Only a verified design has this call, so the checks come first.
For a web page or a phone, `verified.glb()?` writes the same parts as a [GLB file](files.md#a-glb-file-for-a-page-or-a-phone).

The STEP assembly keeps the nominal shape of each piece, including cuts for joints and loose pins.
First-layer relief compensates for the spread of a print. It changes the STL and 3MF files, including plates,
and the checks on the print. It leaves STEP unchanged. For example, the bore of a gear keeps its modeled
diameter all the way through in STEP. The print can have a wider bore in the first layer.

### What is exact, and what is not

- **Cylinders, cones, balls and rings are exact**, with the radius of the model. A CAD program reads the diameter of a hole, finds its
  axis and can change it. Their edges are lines, circles, ellipses and hyperbolas, and a spline within 0.0000001 mm of both faces
  where two round ones cross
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
  and a curved face whose edge touches another one or nearly does, as a hole that just meets a side. `faceted_curve_count()` says how
  many there are. Tell the other person their sizes
- A solid from an STL file or another mesh has no curved faces, so all of it is flat
- Flat faces are whole. The top of a plate with ten holes is one face with ten holes in it. Colors in one plane split it into a face
  for each
- A corner of the solid between two facets moves onto the exact surface, mostly by less than 0.01 mm. In the file, corners, edges
  and faces fit within 0.0000001 mm. `off()` has the largest difference
- Every separate body is a solid of its own, and hollows stay hollow
- The file is in millimeters, in the format AP214, which almost all programs read. `write_as(StepSchema::Ap242)` on a `StepAssembly`, or
  `--step-schema ap242` of the command, writes AP242 instead, with the same solids, surfaces, places, names and colors. It names the first
  edition, of 2014. It has no tolerances or notes, as a design has none to give

`with_group` puts an assembly into another one at a place. A place only turns and moves. A mirrored part is another part, so
mirror the solid itself.

### Large files

A curved surface that is not exact costs about 0.7 kB for each facet. If a file would exceed 45 MB, the writer tries to save space
by listing only the corners of flat faces. It starts with the part that has the most faces. Parts with exact or smooth curved surfaces
always keep full edges (`ADVANCED_BREP_SHAPE_REPRESENTATION`). In AP242, parts with enclosed hollows also keep full edges.

`is_short()` tells you if any part uses corner lists. `is_mixed()` tells you if the file has both forms.
Open CASCADE reads both, and with it FreeCAD. How other programs take the shorter form is not tested. If one refuses it, use fewer
cells for a texture.

## Change a file and write it again

`whole()` takes every body of a file with its name, color, places and ids, so that you can change some of them and write all of it again:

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

- **It is all or nothing.** `whole()` fails with the names and reasons of all bodies that cannot be read, so no file passes for the whole
  with a part missing. In the language, `file.read_step()?.whole()?` asks for the same. `lost()` lists such bodies. To go on without
  them, take each `body` that you need
- **Points, curves and axes beside the bodies are no loss.** Designers leave the axis of a hole or a sketch in a file. `references()` and
  the listing count them, and they are not written again
- Any edit of a solid works: `drill`, `resize_feature` for a bore, `push_faces`, `fillet`, `cut` and `join`. Faces that the edit does not
  touch keep their exact surface. [editing.md](editing.md) has more
- **A change goes to every copy or to one.** `with(name, solid)` replaces the body at all of its places, also where `with_copy` put another
  solid before. `with_copy(name, 2, solid)` changes only the second copy. `with_other_copies(name, solid)` changes all that have no solid of
  their own. The last call wins
- **Ids stay.** `definition(name)` is what the file calls the part, and `copies(name)` has the id and place of each copy. Both are in the new
  file. A copy with a solid of its own is a new part there, with the id `part@copy`. An id has at most 250 bytes. A longer one
  that is put together like this is cut, and a digest at its end keeps it apart from others
- What the format has beyond bodies is not written again: groups of parts, notes, tolerances, layers and materials. Names are cut after 60 bytes
- The body of a file has no steps. In a [FreeCAD document](freecad.md) it is a fixed surface of flat facets, and only what you cut or join
  afterwards is a feature with sizes

When a `.fcad` model takes one body from a file that has an unreadable one, `feruscad export` with `--step`, `--fcstd`, `--history`, `--ipt`, `--sldprt` or `--f3d` warns that no
file from it is whole. With `--json`, `export.bought` has `is_whole`, `unread` and `beside` for each STEP file.

## Faults

When reading:

- `bad_file` and `file_too_large` with the line, when the file itself is damaged. Damage in one body alone does not stop the others
- `empty_file` when there is no body in it
- `not_found` when no body has the name, with the names that there are, and `several` when more than one fits
- `unread_content` for a body with a kind of face or edge that is not read yet, or with only surfaces that enclose nothing. `whole()` fails with it when any body is lost
- `undecided` when surfaces lie inside each other and nothing says which of them is a hollow
- `bad_file` with `measured` and `required` when an edge lies beside its face
- `open_surface`, `tangled` and others with a place when the faces do not make a solid
- `bad_place` when the assembly stretches or mirrors a body

When writing:

- `file` when there is no part
- `file_too_large` when an AP242 file with enclosed hollows still exceeds 45 MB after the other parts compact. Use fewer facets
  or write the parts to separate files
- `bad_mesh` with the place where an edge, a wall or a slit is thinner than about 0.0000003 mm. A program would take both sides for
  one and make a broken solid of it
- `bad_place` for a place that stretches or mirrors
