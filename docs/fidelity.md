# Cross-format fidelity tests

Run the suite from the repository root. The package has a separate Cargo workspace and lockfile.
It builds its own test parts and needs no input files. The default run uses Rust only.

```sh
cargo run --locked --manifest-path tools/fidelity/Cargo.toml -- --out _scratch/baseline
cargo run --locked --manifest-path tools/fidelity/Cargo.toml -- \
  --out _scratch/current --compare _scratch/baseline/scorecard.json
```

Each run saves the exported files in `files/`, the measurements in `scorecard.json` and a Markdown
summary beside it. Use a separate output folder for each baseline. A normal run records all
findings, including refusals. A comparison returns a nonzero exit code for a missing row, a new
refusal, a new readback or fidelity failure, fewer editable features, more faceted patches, loss of
an oracle result, loss of more than 0.0001 mm² of a source color on any copy, or a relative
volume error that increases by more than 1e-10. It writes the new
reports before it returns the differences. Use the same oracle options for both runs.

## Coverage

The 16 cases include a box, cylinder, plate with through and blind holes, angled cut, cone,
cross-drilled cone tip, sphere, sphere with an octant or quarter removed, spherical cavity,
box with an internal void, torus, two painted copies of a bracket, threaded rod, spring and loft.
The second bracket turns 90 degrees and moves in all three axes. One face has its own color.

- The suite writes STEP AP214, STEP AP242, IGES 5.3, FCStd with construction history, FCStd with
  fixed surfaces, 3MF, GLB, binary STL and OBJ for each case.
- Each STEP version goes through the exchange library to STL and GLB. The suite selects the whole
  assembly and permits recorded repairs. It checks the version 1 `feruscad.exchange` report,
  target readback, byte count, selection and transfer entries. The report must account for
  tessellation, units, axis changes, placements, names and colors. A `silent:` finding marks
  missing evidence or a loss that the report did not disclose.
- A 30 by 20 mm panel has a circular hole and an open line and arc on a separate layer.
  The suite writes DXF and SVG, converts each into the other and converts it back. It checks
  the three layers, open and closed paths, curve types, relative positions, dimensions, total
  path length and net area. The tolerance is 1e-5 in mm or mm². SVG can move the page origin.
- A complete run produces 214 rows. A writer refusal prevents conversion of that file.

## Rust measurements

A successful write and a successful read are separate results. The final column counts written
files with findings. A read alone does not establish fidelity. The JSON keys use the case name
and route. Each row holds either an error or the written file measurements.

| Measurement | Check |
|---|---|
| Closure | Decode all occurrences. Require closed, oriented solids and compare the Euler characteristic of each with the source. |
| Volume | Compare total volume in mm³ with the source mesh. The absolute relative error limit is 1e-5 for direct meshes and 1% for STEP readback and its conversions, which can use a different tessellation. |
| Placement | Compare each coordinate of each bounding box. Limits are 0.0001 mm for meshes and 0.05 mm after STEP tessellation. For 3MF, apply the expected translation to the center of the printer bed with the lowest point at zero. |
| Mesh and metadata | Check direct triangle counts, names and painted areas by RGB value to 0.0001 mm² where supported. Flag unexpected colors. GLB can use its default gray (`#C8C8C8`) on an unpainted part. STL has no names or colors. This OBJ writer has names only. The assembly 3MF test permits zero bed contact so round parts can be exported. |
| IGES | Check section order, record sizes, sequence numbers, parameter pointers, totals, solid and shell counts, face count, name properties and face color references. |
| FCStd | Read the ZIP, both XML documents and referenced BREP entries. Check labels, copy transforms, feature counts, body color and declared face color loss. The thread, spring and loft have no matching feature recipe and use reported fixed surfaces in both modes. |

The comparison measures each source color separately on each copy. It counts at most the area
of that color on the source. Restoring a missing accent can thus reduce the area of the base
color without causing a regression. A further loss is a regression even when the baseline
already reports a color error.

## Independent checks

Put `python3` with `cadquery-ocp==7.9.3.1` on the search path for `--ocp`. The separate
`--cadmpeg` option requires the `cadmpeg` executable. Either option can run alone.

```sh
cargo run --locked --manifest-path tools/fidelity/Cargo.toml -- \
  --ocp --cadmpeg --out _scratch/oracle
```

OCP loads STEP and IGES without an extra repair step. For fixed FCStd it reads the embedded
Open CASCADE surfaces in their local coordinates. Rust checks the document placements.
The suite requires BRepCheck validity, the expected solid and shell counts, closed shells,
zero loose faces and maximum edge and vertex tolerances of 0.0001 mm. It checks the bounding
boxes against the source mesh within 0.05 mm, or 0.00001 mm for fixed surfaces.

For valid solids, OCP integrates volume against a fixed plane. The relative error limit is 1e-6
against the geometric formulas. For the transverse bore, the reference integrates horizontal
strips of the cone over the drill diameter. The spring, thread and smooth loft use a source mesh
reference with a 2% limit. Fixed FCStd surfaces use the mesh volume with a 1e-6 limit. Invalid
imports receive no volume score.

For each solid the oracle cuts a blind bore of radius 0.25 mm. The positive volume removed must
agree with a separate Boolean intersection within 1e-6 relative error. It rounds the new bottom
edge with a radius of 0.05 mm. The added volume must agree within 1e-4 relative error with the
volume of the revolved corner, `2π ((0.25 − r) r² (1 − π/4) + r³/6)`. Each edit must leave one
valid closed solid. This tests local edits on the imported surfaces.

The cadmpeg check records its own verdict. A format the installed version cannot read has no
cadmpeg verdict on geometry. Neither offline tool opens a native CAD application. Only a native
test can confirm that FreeCAD rebuilds a feature tree, that changing a dimension updates the
part, or that a particular CAD application shows the expected colors and assembly structure.
