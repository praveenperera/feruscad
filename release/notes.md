# 0.2.0

The second release of FerusCAD adds editable CAD and 2D drawing exports, headless OrcaSlicer profile slicing, fit-coupon
calibration, and stronger geometry and motion checks.

- **CAD and drawing export**
  - **STEP AP242 and smoother B-Rep export:** choose `--step-schema ap242` alongside the default AP214, with exact
    analytic surfaces, smooth B-spline walls, clean seams, and thread bands ready for downstream CAD editing
  - **Parametric FreeCAD export:** `feruscad export --fcstd` writes constrained sketches, `PartDesign` and `Part`
    features, and assemblies, and reports any steps that fall back to fixed surfaces
  - **GLB / glTF 2.0 export and import:** `feruscad export --glb` writes web and AR previews with assembly hierarchy,
    part names, and colors; all sidecar outputs stage and commit atomically
  - **Exact 2D DXF and SVG drawings:** `feruscad export --dxf` and `--svg` write outlines, sections, and projections
    with true circles, arcs, and non-colliding hole layers
- **Slicing, toolpath verification, and print calibration**
  - **Headless OrcaSlicer slicing:** `feruscad slice` slices verified designs with your local printer, filament, and
    process profiles and feeds real slice metrics into design optimization
  - **G-code toolpath checks:** verify sliced G-code against bores, walls, gaps, and firmware extrusion rules
  - **Fit-coupon calibration:** measure printed test coupons and apply real dimensional offsets to future exports
- **Stronger verification**
  - **Motion certificates:** `feruscad certify-motion` proves slide and turn clearance and contact over exported meshes
  - **Range proofs and thin-wall checks:** prove geometry bounds over input ranges and catch narrow walls with
    held-disc checks
  - **Real-world benchmarks and install paths:** four printable multi-part assembly benchmarks, a one-line Bash
    installer, and `cargo binstall feruscad-cli`

- How to install it: [install.md](https://github.com/praveenperera/feruscad/blob/master/docs/install.md)
- How to write a model: [language.md](https://github.com/praveenperera/feruscad/blob/master/docs/language.md)

It is still early and names may change. Inspect parts in your slicer or CAD tool before printing or machining.

`SHA256SUMS` has the checksum of each archive. The programs are not signed.
