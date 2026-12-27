# IGES solid export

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
points and weights. A fitted spline can differ from the design surface.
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

A whole sphere or ring needs a seam. Each side of the seam uses the same
edge in space and a different line on the surface. A cone tip or sphere
pole uses a vertex in the loop. For other edges a reader can need to
project the curve onto the surface. This can affect measurements. In the
test of a cylinder with a slanted end, Open CASCADE measured a relative
volume error of 0.000000406.

The file uses printable ASCII, 80 columns per line, LF line endings and
a fixed date. It supports up to 9,999,999 records in each section.
