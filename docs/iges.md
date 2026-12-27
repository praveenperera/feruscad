# IGES 5.3 solid import and export

## Writing solids

Use `feruscad_files::write_iges` to make an IGES 5.3 file in millimeters.
The writer returns the whole file in memory. It needs no clock or file system.

```rust
use feruscad_files::{IgesAssembly, IgesWriteError, write_iges};
use feruscad_kernel::{Painted, Placement};

fn pair(part: &Painted, second: Placement) -> Result<String, IgesWriteError> {
    let mut assembly = IgesAssembly::new();
    assembly.colored("Left bracket".parse().unwrap(), part);
    assembly.place("Right bracket".parse().unwrap(), part, second);
    Ok(write_iges(&assembly)?.into_text())
}
```

Use `part` for an unpainted solid. Each body at each position becomes a
separate manifold solid (186). Each has an outer closed shell (514 form 1)
and one shell per enclosed void. Faces (510) refer to oriented loops (508).
Adjacent faces share entries in the edge and vertex lists (504 and 502).
There are no loose trimmed surfaces (144) to sew.

The writer supports planes (190), cylinders (192), cones (194), spheres
(196), ring tori (198) and B-spline surfaces (128). It writes lines (110),
circular arcs (100), conics (104) and B-spline curves (126). A matrix (124)
places an arc in its plane. Splines retain their degrees, knots, control
points and weights. Each spline edge uses the parameter interval between
its two vertices. This matters on a thread, where several edges can use
different parts of the same spline. A fitted spline can differ from the
design surface.
Read `file.report.max_fit_error` for the largest reported fit error in mm.

The report counts solids, analytic faces and spline faces, including copies.
If a patch needs facets, export fails with the reasons in
`IgesWriteError::Facets`. Unknown mesh surfaces and self-intersecting tori
are unsupported. The writer returns no partial file on failure.

## Names, colors and copies

A name can have up to 60 bytes. The directory label has the first eight
ASCII characters. The name property (406 form 15) holds the full name.
Each non-ASCII character becomes one underscore. The report lists each
changed name. Two names can become identical after this change.
Faces refer to RGB color definitions (314) in percent. A solid with
one color also carries that color on the solid itself.

The writer recovers the surfaces of a shared part once. It applies each
rigid placement to the recovered geometry before writing the copy.
Each copy has its own name and coordinates. The file has no shared
definitions or assembly tree. A reader cannot recover feature history,
equations, mates or verification status from this file.

Open CASCADE 7.9.3.1 read the test assembly as three separate solids.
It kept both bracket names, the pin name, the positions and all 15 face
colors. With shared subfigures (308 and 408), its document reader kept
the two bracket positions but returned face colors for only one bracket.

## Limits

The writer uses the same boundary recovery as STEP. It can reject a
narrow wall, a surface without a known shape or a patch whose borders
do not close. A mesh with known planar faces can still be a valid
polyhedron. The writer cannot recover an original curved surface from
those planes.

Each closed ellipse uses two conic arcs (104). The adjacent faces share
both arcs and both vertices. This keeps the ends of each arc distinct,
including where a slanted plane cuts a cone or cylinder. A full circle
can use one circular arc (100).

When a plane cuts a cone along a hyperbola, the writer uses hyperbolic
arcs (104 form 2). It splits the arc at the vertex if it crosses it.
This reduces volume errors when Open CASCADE projects the edge onto
the cone. On a sphere with several edges around an opening,
the writer uses the borders to keep both poles away from the edges
and the seam away from corners.

The two sides of a seam share an edge in space. When the rim goes around
a cone tip, the outer loop includes the tip vertex and both uses of the
seam. Side holes keep their own loops. The cone tip takes priority when
it shares a rim with a cylinder. The writer can refuse a cone if
it cannot find a seam clear of the other edges. A sphere pole also uses
a vertex in the loop. For cones and tori the writer omits the
optional 2D curves. The reader projects the edges onto the surface.
This avoids differences in how readers measure distance along a cone
and order the two angles on a torus.

The writer refuses a spline edge if it cannot match both vertices within
0.0000001 mm or if the edge must cross the start of a closed spline.
For this test the kernel treats a spline whose ends are within 0.0001 mm
of each other as closed.
This can affect imported curves and thread trims.

The file uses printable ASCII, 80 columns per line, LF line endings and
a fixed date. Each section has a seven-digit record count. The whole file,
including line endings, must fit in 512 MiB.

## Reading solids

`feruscad_files::read_iges` takes bytes. It requires no filesystem or external
CAD library. Check the report even when the call succeeds. A wireframe
drawing can produce an empty list of bodies.

```rust
use feruscad_files::{IgesReadError, read_iges};

fn inspect(bytes: &[u8]) -> Result<(), IgesReadError> {
    let model = read_iges(bytes)?;
    for body in model.bodies {
        println!("{} has volume {} mm³", body.name, body.solid.volume());
    }
    for loss in model.report.losses {
        println!("DE {} lost at DE {} (type {}) for {:?}",
            loss.root, loss.entity, loss.kind, loss.issue);
    }
    Ok(())
}
```

Each `IgesBody` contains a kernel solid and its trimmed boundary in world
millimeters. Each `IgesFaceColor` in `face_colors` has a source `face` and an
optional RGB `color`, in the order of `boundary.faces`. This preserves the original
association even when the solid merges coplanar faces. Color comes from the
face, then its shell, solid, or enclosing occurrence, using the standard
palette or 314. Names come from 406 form 15 properties, directory labels
and subscripts, instances or groups. An instance name takes precedence over
the name of its definition. Each body's `groups` lists its enclosing groups,
assemblies and additional selection groups. Look up their names in
`report.group_names`. A zero group member is empty.

The reader expands a 308 definition at each 408 occurrence. It applies the
member matrices of a solid assembly (184) and the placement of each solid
instance (430). Only occurrences appear in the result. The placement includes
unit conversion, global model scale and enclosing transformations. Do not
apply it again. Placements baked into coordinates by the writer remain there.

### Supported geometry

The reader handles the following geometry.

* Closed 186 bodies with outer and void shells (514 form 1), faces (510),
  loops (508), shared edge and vertex lists (504 and 502), including seams
  and pole vertices.
* Trimmed 144/142 and bounded 143/141 faces with model-space curves,
  including composites (102). The reader sews the members of each 402
  group separately. Sibling groups that select the same solid or some of
  its faces without a new placement share one copy. The reader splits the result
  into shells connected by edges. A natural 144 outer boundary can use
  all four sides of a full-domain clamped spline. Trims with only
  parameter-space curves are unsupported. The reader uses all outlines
  to find the face direction. A hole can come before the outer loop.
  A single circle on a 143 spherical face can bound either cap. The
  reader rejects that shell with an `Ambiguous` loss.
* Lines (110), circles (100), ellipses, hyperbolas and parabolas (104 forms
  1 through 3), and rational or polynomial B-spline curves (126), including
  their specified parameter ranges.
* Planes (108 and 190), cylinders, cones, spheres and ring tori (192 through
  198), and rational or polynomial spline surfaces (128).
* Ruled surfaces (118) use equal fractions of arc length for form 0 and
  equal parameters for form 1. Form 0 supports lines, polylines and matching
  translated spline profiles. Form 1 requires matching degrees, normalized
  knots and weights. Other pairs give a surface loss.
* Revolutions (120) and tabulated cylinders (122) with line, ellipse or
  spline profiles. The boundary in model space determines the part of a
  swept surface that is kept.
* Uniform scales, rotations, reflections and translations (124), including
  chained matrices. The unit flag sets the number of millimeters per unit.
  Coordinates are divided by the global model scale. The report records
  the unit name, factor, scale and converted file resolution. An empty unit
  flag means inches. Flag 3 uses the unit name, such as FT for feet. An empty
  model scale means 1. Omitted trailing matrix entries and 408 translation
  coordinates default to zero. The default instance scale is 1.

### Groups, voids, and tolerances

Named groups and groups with their own placement keep separate solids,
even when one fits entirely inside another. Open CASCADE can put the
outer wall and the cavities of one part in separate unnamed subordinate
402 form 1 groups under a common parent. An inward shell in such a group
becomes a void. An outward shell in a sibling group stays a separate part.
Within a single group or a set of loose faces, a nested shell becomes a
void. If both shells face out, the reader also reports `Ambiguous` because
the file could describe an insert. Check this loss before using the body.

The reader rejects intersecting trimmed shells and their dependent voids.
It keeps unrelated parts. It also rejects multiple levels of nesting
within one part and unresolved shells that could leave a filled cavity.
These include bare surfaces with no trim or face that uses them.
Parts can touch if their interiors are separate. For a cylindrical bore
or spherical seat, the reader checks the insert against the analytic wall.
The seat facets can lie inside that wall by up to 0.01 mm for cylinders
or 0.02 mm for spheres at the standard kernel tolerance.

Sewing uses 0.00001 mm. The two radii calculated from circular arc
endpoints can differ by the file resolution, with a minimum allowance
of 0.0002 mm and a maximum of 0.05 mm. When they show rounding, conic
endpoints can join within 0.0002 mm. Intermediate edge samples must
still agree within 0.00001 mm. The reader requires paired, oppositely
directed edge uses and kernel conversion to a closed solid. The maximum
edge-to-surface gap is 0.05 mm.
The kernel builds facets at `Tolerance::STANDARD`. A new tessellation of a
curved surface can change mesh volume and bounds. IGES does not store the
original triangle choices.

### Reports and limits

`IgesEntity` identifies a directory entry and `IgesKind` identifies a
type. Call `number()` on either for the numeric code. For example,
`report.entity_count(144)` counts trimmed faces before instancing.
`report.losses` identifies skipped sheets, unsupported surfaces and curves,
open or non-manifold boundaries, unplaced definitions and non-solid
entities such as points, wires and annotations. Each rejected set of
trimmed faces lists every affected face as a loss root. The reader skips
blanked occurrences and construction faces with a `Blanked` loss. Visible
faces must still form a closed shell. An invalid transform, out-of-range
coordinate or degenerate curve can prevent its own part from importing.
Other groups can still import. An invalid color gives a `Color` loss. A named group with no returned member gives a `GroupName`
loss. Invalid records, invalid references, unknown units, cycles and hard
size or nesting limits can fail the file. A `Syntax` error gives the
physical line or the first line of the affected section or entity and
the directory number when known.

Input uses ASCII 80-column records, LF or CRLF, ordered S/G/D/P/T sections,
single punctuation delimiters and length-prefixed Hollerith strings. The
reader enforces `MOST_BYTES`, 4,096 start and global records each, 100,000
directory entries, 800,000 parameter records, two million fields, 4,096
bytes per string, 32 levels of matrix or composite nesting, and 64 levels
of assembly references (a 408 and its 308 count as two).
Text after the record delimiter in a parameter record is a comment.
Splines have degree 1 through 25 and at most 16,384 controls, with one
more knot than the control count plus the degree along each axis. Sewing
accepts up to 20,000 trim edges per connected set of nearby faces and
64 edges per pair of corners. Exceeding either limit gives a `WorkLimit`
loss for that set.

The reader has two file budgets. Three million work units cover reference
expansion, sampling, corner and curve comparisons and shell checks.
Exhausting this budget stops expansion and keeps completed bodies.
A separate three million triangle units cover conversions. The reader
reserves space for each possible combination of unresolved face directions,
up to four such faces. Success costs the triangle count times the number
of combinations. A failed conversion costs the full reservation. Reversing
a shell for a second attempt needs a new reservation. Combining cavities
reuses the face directions from the closed shells. If a conversion cannot
fit, it gives a `WorkLimit` loss and smaller parts can still import.
The reader sets no time limit. A caller's kernel `Budget` still applies.
