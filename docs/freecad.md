# FreeCAD documents

A STEP file has the finished faces of a part. A FreeCAD document has what made them: sketches with constraints and sizes, and the features
on top of each other. Someone who works in FreeCAD can change the diameter of a hole or the length of a pad there, and the rest follows.

```sh
feruscad export models/ladder/marble-track.fcad --fcstd pin.FCStd --cad-part pin --cad-history strict
```

```text
wrote pin.FCStd: 1 of 1 body is parametric, 1 feature, 0 fixed surfaces
  editable_history, 0 native FreeCAD runs
```

The checks come first, as for all files of an export. A design that is refused leaves an older document as it was.

## Edit shared sizes

When a part uses steps that the shared history captures—rectangles, circles, slots, polygons,
ground-plane and face-mounted extrusions, cuts and pockets, uniform fillets, and shared formulas—the
command writes `Parameters` (`App::VarSet`) along with constrained sketches and `PartDesign`
features driven by those equations. In FreeCAD, open `Parameters` and change an input such as
`p_width`. If the model sets `half = width / 2`, changing the width from 60 to 72 mm moves a hole
at `half` from 30 to 36 mm. A through pocket stays open through the stock, and a blind pocket keeps
its specified depth. Run the model checks again in FerusCAD after a change; FreeCAD does not enforce
them.

A box or cylinder with a base at zero can start on XY. If a parameter can move the base,
the sketch placement keeps the expression even when the base starts at zero. A separate
extruded tool becomes a pad for `join` or a pocket for `cut`. Its sketch keeps the tool's
offset and its length stays finite even if it passes through the stock. This lets a raised
lid and its overlapping tongue stay in one body. Strict export refuses `common` and tools
that need their own sequence of features.

Most models in `models/` still use steps outside shared history capture (such as helpers, loops,
transforms, sweeps, or gears) and export via the numeric-feature or fixed-surface fallback below.

Use `--cad-history strict` to stop if any part would lose editable construction.
Use `--cad-part NAME` to export one part in its own coordinates. Without this option
the document includes the whole design. See the [command guide](command.md#editable-freecad-documents-and-cad-parts).

## Numeric features and fixed surfaces

If editable history is unavailable, the default `--cad-history allow-fixed` keeps the
verified geometry and individual numeric sizes:

```sh
feruscad export models/bracket.fcad --fcstd bracket.FCStd
```

```text
wrote bracket.FCStd: 1 of 1 body is parametric, 8 features, 0 fixed surfaces
  numeric_features, 0 native FreeCAD runs
  bracket: 20 sketch rules and 2 through pockets inferred from the shape, not stated by the model
```

The following table describes this fallback.

| in the model | in FreeCAD |
|---|---|
| a drawing with `extrude` or `revolve` as the start of a part | a body of `PartDesign` with a sketch and a pad or a revolution |
| `cut`, `drill` and `pocket` on it | pockets, and grooves for what is round along its axis. A hole that goes through is a pocket through all |
| `join` and `boss` on it | more pads and revolutions |
| `box`, `cylinder`, `cone`, `sphere`, `torus` as the start of a part | the same shapes of the `Part` workbench with their sizes |
| `join`, `cut` and `common` of those | Booleans that keep each shape for changes |
| `fillet` and `chamfer` with one size | the same, where the edges have a sure number (see below) |
| `moved`, `turned`, `mirrored`, `scaled` | no step of its own. The sketches and shapes lie where they go, in their final size |
| a part, and a design of several parts | an `App::Part` at its place, and one around all of them |
| names and filaments | labels and colors |

Sketches are fully constrained, with no constraint too many. Lines that meet share a point, smooth corners are tangent, and arcs with the
same radius are equal, so one size changes all of them. A drawing around its middle stays symmetric. Holes of the same step with the same
depth share a sketch. Curves such as an ellipse keep their shape: they have no size to change.

A drawing says where its lines are and not why. That two circles are equally wide, two lines are tangent or a shape lies around its middle is a
**guess** from the shape. FreeCAD needs such rules to keep a sketch together when a size changes, so they are in the document, and their names
start with `inferred_`, such as `inferred_equal_7`. Delete one there if the two sizes only happen to be the same.

A pocket cut from a face keeps its fixed depth even if it reaches or passes the far face. A through pocket cuts in the
specified direction. It cuts both ways only if the tool spans the whole part. If a cutter extends beyond both faces
without a specified through direction, the exporter infers a through pocket. The result counts inferred pockets and
sketch rules separately.

Pockets, bosses and holes in the end of the first pad go along when the pad gets longer. A formula in the place of their sketch does that,
which FreeCAD shows under `Placement`. This needs a pad that runs along x, y or z.

## What stays a fixed surface

FreeCAD has no feature for every step, such as a loft, a twisted extrusion, a thread, a texture or a shell. The result of such a step is in the document as a
closed solid. Later features can work on it. A fixed shape can have planes, cylinders, cones, spheres, tori and B-spline surfaces.
The writer keeps flat facets where it cannot recover the surface and its shared edges. It can add seams around a drilled
passage. A straight seam joins the two rims at one longitude. When it cannot close the outer boundary safely, for example on a ball with a square socket, the whole solid
keeps its flat facets. A smooth face has no editable size.
The answer names each fixed shape and gives the reason.

```text
wrote hopper.FCStd: 0 of 1 body is parametric, 2 features, 1 fixed surface
  hopper: some of it is a fixed surface (shaped extrude)
```

With `--json`, `export.fcstd` has `parametric`, `mixed` and `fixed` with how many bodies are of each kind, and `bodies` with the features,
sketches, constraints, `inferred_constraints`, `inferred_through_pockets`, reasons and volume of each.
A body with numeric features can count as `parametric`. Check `export.fcstd_history.editability`
for `editable_history` to see if the document keeps the original construction. The transfers explain any losses.

- **A fillet or chamfer** in FreeCAD names its edges by number. The numbers are known for a box and for an extruded drawing without
  holes. The edges have to be whole ones of that first shape, and cuts and joins have to stay away from them. Otherwise the solid with its
  rounds is a fixed surface. Round the drawing itself with `rounded` to keep such corners as arcs of the sketch
- **An outline with several hundred lines or arcs**, such as text, would take FreeCAD minutes to solve. The whole body is a fixed surface then
- **A body from a STEP or mesh file** has no steps that anybody knows, so it is a fixed surface. What the model cuts from it or joins to it afterwards is a
  feature. A fillet or a moved face changes the surface itself, and all of it is one new fixed surface
- **A fixed surface with more than 4,000 faces** goes with no features, as each of them would take long. The whole body is one surface
- **Colors of single faces** are left out, because FreeCAD makes the faces itself. The body has its own color, and the answer says so

## In FreeCAD

- FreeCAD 1.0 or later. FreeCAD builds the editable features when it opens the file. If it asks for a
  recompute, say yes
- Rounds are exact there. In a model they have facets within 0.01 mm, so the volumes differ a little, such as 0.3 % for a thin pin
- A split part comes as its pieces, which are fixed surfaces
- For STEP or 3MF import, see [step.md](step.md) and [files.md](files.md)
- [history.md](history.md) shows how to get the steps as JSON

## From Rust

```rust
use feruscad::{Drawing, FcstdForm, Loop, Point3, Solid, mm, write_fcstd};

fn main() -> feruscad::Result<()> {
    let outline: Drawing = Loop::rounded_rectangle(mm(40.0), mm(24.0), mm(4.0))?.into();
    let hole = Solid::cylinder(mm(3.0), mm(10.0), Point3::new(mm(0.0), mm(0.0), mm(-2.0)))?;
    let plate = outline.extrude(mm(5.0))?.cut(&hole)?;
    let file = write_fcstd("plate", &plate)?;
    // a pad and a pocket
    assert_eq!((file.feature_count(), file.surface_count()), (2, 0));
    let body = &file.bodies()[0];
    assert_eq!((body.form(), body.sketches), (FcstdForm::Parametric, 2));
    // std::fs::write("plate.FCStd", file.bytes()) saves it
    Ok(())
}
```

`verified.fcstd()?` writes a whole design. Like STEP, only a design that passed its checks has this call.

For each fixed shape, `feruscad_files::FcstdBodyReport` counts the curved and spline faces in `curved_faces` and all planes in
`planar_faces`, including flat facets. The counts are totals for the body. Its reported volume is the kernel mesh volume in mm³.

## Read saved solids from Rust

Use `feruscad_files::read_fcstd(&bytes)` to read a saved document without starting FreeCAD. The result lists objects in file order.
Each object has its internal name, label, FreeCAD type and placement. The `parent` index identifies its enclosing part or body.
The `groups` list gives the indices of the object's organizational groups. A wall can belong to a level and a Draft
layer as well as a part. Only the part moves the wall. The reader uses FreeCAD's geometry and origin group extensions
to identify coordinate frames. It also recognizes built-in containers in documents without extension records.
A nonidentity location at the root of the saved shape takes precedence over the object's local placement. The solids are already in document coordinates.

| `FcstdCache` | Meaning |
|---|---|
| `Solids` | Fixed geometry from the saved shape |
| `Unrecomputed` | A body or feature has no saved result or an empty shape file. Recompute and save it in FreeCAD |
| `Missing` | The archive lacks the named shape file |
| `Fault` | The cache is malformed, has an unsupported format such as binary `.bin`, or exceeds a shape limit. Other objects can still load |
| `NotSolid` | A group, sketch, datum such as an infinite line, or other object without a solid |

A body and its features can contain the same material. Select the result you need before measuring it. A saved shape can be out of date.
The reader does not recompute it or import linked instances (`App::Link`). It never runs Python, macros or expressions. Feature history, sketches, constraints, equations,
materials and verification results do not transfer. Check the imported part again after conversion.

The reader accepts ASCII Open CASCADE V1, V2 and V3 solid caches and compounds with rigid placements. It reads lines, circles,
ellipses, the surfaces listed above and nonperiodic B-splines. It accepts trimmed curves and both right-handed and
left-handed local geometry axes. It uses the space curves to trim faces. Unsupported records include 3D parabolas and
hyperbolas, Bézier and offset geometry, periodic splines, general surfaces of revolution or extrusion, rectangular
trimmed surfaces, polygon tables and stored triangulations. Curved faces are meshed at the kernel's standard tolerance, so measured volumes can differ from analytic volumes.

The archive and the total extracted data each have a 64 MiB limit. A document can have 4,096 ZIP entries,
8 MiB of XML, 8,192 objects and 64 levels of containment. Each cache can have 1,024 solids, 64 levels of compounds,
64 terms per location, 100,000 records per geometry or topology table and 16,384 controls per spline.

| Limit | Per cache | Per document |
|---|---:|---:|
| Expanded references, controls and samples | 500,000 | 4,000,000 |
| Output triangles | 500,000 | 2,000,000 |
| Estimated work units | 32,000,000 | 128,000,000 |

Each use of an edge counts its samples. For a face with `n` boundary samples, the reader charges
`n × (1 + floor(log₂(max(n, 1))))` units for boundary processing. For a spline face it also charges
`(u degree + 1) × (v degree + 1) × (n + 96 × control count)` for boundary projection and interior meshing.
This check runs before surface queries on all targets. Native builds also limit conversion to 30 seconds.
WebAssembly has no wall-clock timer.

A cache that exceeds its allowance gets `Fault(Limit)`. If the document runs out of conversion time or work,
the reader keeps completed objects and reports `Fault(Limit)` on pending caches. Invalid archives, unsafe paths,
invalid document structure and oversized archives or XML stop the read.

## Checked with FreeCAD itself

`crates/feruscad/tests/fcstd.rs` opens documents in FreeCAD without windows. It recomputes them, looks at every sketch and solid, changes
sizes as a person would and compares the new volumes and boxes with the exact ones:

```sh
FREECAD_CMD=freecadcmd cargo test -p feruscad --test fcstd -- --include-ignored
```
