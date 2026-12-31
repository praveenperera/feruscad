# FreeCAD documents

A STEP file has the finished faces of a part. A FreeCAD document has its construction: sketches with constraints and dimensions, and the features
built on them. A FreeCAD user can change the diameter of a hole or the length of a pad there, and the rest of the part updates.

```sh
feruscad export models/ladder/marble-track.fcad --fcstd pin.FCStd --cad-part pin --cad-history strict
```

```text
wrote pin.FCStd: 1 of 1 body is parametric, 1 feature, 0 fixed surfaces
  editable_history, 0 native FreeCAD runs
```

The checks run first, as for all files of an export. If the design is refused, an existing document is left unchanged.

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
transforms, or sweeps) and export via the numeric-feature or fixed-surface fallback below.

Gears and the members of planetary trains keep their sizes in the shared history, with the backlash,
pressure angle, shift, lean, and undercut choice. No CAD file here can rebuild teeth from them, so
strict export refuses a gear, and the fallback writes a fixed solid and lists what became fixed.

Use `--cad-history strict` to stop if any part would lose editable construction.
Use `--cad-part NAME` to export one part in its own coordinates. Without this option
the document includes the whole design. See the [command guide](command.md#editable-cad-documents-and-assemblies).

## Assemblies and joints

An assembly with mates becomes a FreeCAD `Assembly` with a `Joints` group. If you change a size in `Parameters` and recompute, FreeCAD
moves the parts by solving the joints again.

| in the model | in FreeCAD |
|---|---|
| a stationary part in a mated assembly (listed in `held` or moved by no mate) | a grounded joint |
| two flat faces in contact | a distance joint of 0 mm |
| two flat faces with a gap | a distance joint, with an expression if the gap depends on an input |
| two round faces on one axis | a cylindrical joint, which leaves the part free to turn and slide |
| an angle between two flat faces | an angle joint, with an expression if the angle depends on an input |
| a `place` that depends on an input | an expression on the placement of the part |
| any other part | a fixed placement, which is only numbers |

The joints are numbered in the order of the mates, such as `mate_1`. They refer to whole bodies, not to numbered faces. Each side has its own coordinate system on
the mated face, and expressions move it when a size changes.

Strict export refuses an assembly if FreeCAD cannot keep a stationary part grounded, preserve a mate or retain a driven placement.
The following cases can cause a refusal.

- a distance or contact between a flat face and an axis, or a distance between two axes
- an angle of 180°, which the FreeCAD solver does not reach
- a face whose position has no clear formula, such as a side that an input tilts
- a mate without a chain of joints to a stationary part
- a place that depends on an input, on a part that its mates leave free to move

With `--cad-history allow-fixed`, the writer keeps the remaining joints and expressions
and lists the lost relationships in `export.fcstd_history.assembly.unsupported_relationships`.
The same [assembly report](command.md#native-assemblies) lists fixed placements separately.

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
| a drawing with `extrude` or `revolve` as the start of a part | a `PartDesign` body with a sketch and a pad or a revolution |
| `cut`, `drill` and `pocket` on it | pockets, and grooves for cuts that are round along the part's axis. A through hole is a through-all pocket |
| `join` and `boss` on it | more pads and revolutions |
| `box`, `cylinder`, `cone`, `sphere`, `torus` as the start of a part | the matching primitives of the `Part` workbench with their dimensions |
| `join`, `cut` and `common` of those | Booleans that keep each operand editable |
| `fillet` and `chamfer` with one size | the same, where the edge numbers are certain (see below) |
| `moved`, `turned`, `mirrored`, `scaled` | no separate step. The sketches and shapes are in their final position and size |
| a part, and a design of several parts | an `App::Part` in its position, and one that contains all of them |
| names and filaments | labels and colors |

Sketches are fully constrained, without redundant constraints. Connected lines share a point, smooth corners are tangent, and arcs with the
same radius are constrained equal, so one dimension changes all of them. A drawing centered on its origin stays symmetric. Holes of the same step with the same
depth share a sketch. Curves such as an ellipse keep their shape: they have no editable dimension.

A drawing stores the positions of its lines but not the intent. That two circles have equal radii, two lines are tangent or a shape is centered is a
**guess** from the shape. FreeCAD needs such constraints to keep a sketch consistent when a dimension changes, so the document includes them, and their names
start with `inferred_`, such as `inferred_equal_7`. Delete one in FreeCAD if the two sizes only happen to be the same.

A pocket cut from a face keeps its fixed depth even if it reaches or passes the far face. A through pocket cuts in the
specified direction. It cuts both ways only if the tool spans the whole part. If a cutter extends beyond both faces
without a specified through direction, the exporter infers a through pocket. The result counts inferred pockets and
sketch rules separately.

Pockets, bosses and holes in the end of the first pad move with it when the pad gets longer. An expression in the placement of their sketch does this,
which FreeCAD shows under `Placement`. This requires a pad along x, y or z.

## What stays a fixed surface

FreeCAD has no matching feature for some steps, such as a loft, a twisted extrusion, a thread, a texture or a shell. The document stores the result of such a step as a
closed solid. Later features can build on it. A fixed shape can have planes, cylinders, cones, spheres, tori and B-spline surfaces.
The writer keeps flat facets where it cannot recover the surface and its shared edges. It can add seams around a drilled
passage. A straight seam joins the two rims at one longitude. When it cannot close the outer boundary safely, for example on a ball with a square socket, the whole solid
keeps its flat facets. A smooth face has no editable size.
The output names each fixed shape and gives the reason.

```text
wrote hopper.FCStd: 0 of 1 body is parametric, 2 features, 1 fixed surface
  hopper: some of it is a fixed surface (shaped extrude)
```

With `--json`, `export.fcstd` has `parametric`, `mixed` and `fixed` with the number of bodies of each kind, and `bodies` with the features,
sketches, constraints, `inferred_constraints`, `inferred_through_pockets`, reasons and volume of each.
A body with numeric features can count as `parametric`. Check `export.fcstd_history.editability`
for `editable_history` to see if the document keeps the original construction. The transfers explain any losses.

- **A fillet or chamfer** in FreeCAD refers to its edges by number. The numbers are only known for a box and for an extruded drawing without
  holes. The edges must be complete edges of that first shape, and cuts and joins must not touch them. Otherwise the solid with its
  rounds is a fixed surface. Round the drawing itself with `rounded` to keep such corners as arcs of the sketch
- **An outline with several hundred lines or arcs**, such as text, would take FreeCAD minutes to solve. In that case the whole body is a fixed surface
- **A body from a STEP or mesh file** has no known construction steps, so it is a fixed surface. What the model cuts from it or joins to it afterwards is a
  feature. A fillet or a moved face changes the surface itself, which makes the whole body one new fixed surface
- **A fixed surface with more than 4,000 faces** gets no features, because each of them would take too long. The whole body is one surface
- **Colors of individual faces** are omitted, because FreeCAD generates the faces itself. The body has its own color, and the output says so

## In FreeCAD

- Requires FreeCAD 1.0 or later. FreeCAD builds the editable features when it opens the file. If it asks for a
  recompute, accept
- Rounds are exact in FreeCAD. In a model they have facets within 0.01 mm, so the volumes differ slightly, by 0.3 % for a thin pin, for example
- A split part is exported as its pieces, which are fixed surfaces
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

`crates/files/tests/fcstd_assembly_joints.rs` opens an assembly, changes four inputs, solves the joints again and compares every part with
the places in FerusCAD. It repeats this after saving and reopening the file. It passed with FreeCAD 1.0.2. Later versions were not tested.
`FREECAD_PYTHON` names a Python that can import the FreeCAD modules, including those in `Mod/Assembly`:

```sh
FREECAD_PYTHON=python3 cargo test -p feruscad-files --test fcstd_assembly_joints
```

`crates/feruscad/tests/fcstd.rs` opens documents in headless FreeCAD. It recomputes them, inspects every sketch and solid, changes
dimensions as a user would, and compares the new volumes and bounding boxes with the exact ones:

```sh
FREECAD_CMD=freecadcmd cargo test -p feruscad --test fcstd -- --include-ignored
```
