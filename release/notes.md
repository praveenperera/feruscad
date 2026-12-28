# 0.3.0

FerusCAD 0.3.0 adds editable commercial CAD export, offline CAD format conversion and inspection across CLI and browser, and standalone G-code toolpath checks.

- **Editable CAD export and part-scoped history**
  - **Inventor, SOLIDWORKS, Fusion 360, and FreeCAD:** `feruscad export` writes editable `.ipt`, `.sldprt`, `.f3d`, and `.FCStd` files with `--cad-part` and `--cad-history strict|allow-fixed`, preserving parameters, constrained sketches, extrusions, pockets, and edge finishes while reporting every loss inline
  - **Scoped part capture:** selecting a part keeps its editable history even when an unrelated sibling part uses unsupported features, and constant-zero offsets stay clean without dropping live parameter dependencies
  - **FreeCAD CLI history policy:** `--fcstd` now follows `--cad-history` with automatic readback verification and checked fallback reporting
- **CAD conversion and inspection (`feruscad convert` and `feruscad inspect`)**
  - **Commercial and neutral formats:** read and convert Fusion 360 (`.f3d`/`.f3z` including saved timeline and sketch history inspection), Autodesk Inventor (`.ipt`/`.iam`), SOLIDWORKS (`.sldprt`/`.sldasm`), Parasolid (`.x_t`/`.x_b`), IGES (`.igs`/`.iges`), FreeCAD (`.FCStd`), STEP, 3MF, GLB, STL, OBJ, DXF, and SVG
  - **Local browser converter:** `feruscad.com/convert/` runs locally in WebAssembly with a 1.92 MiB core download and on-demand loading for Fusion and Inventor, with zero uploads
  - **Bounded memory and readback checks:** streaming mesh checks, shared expansion budgets, and explicit refusal reports protect against corrupt or oversized archives
- **G-code toolpath verification**
  - **Standalone CLI check:** `feruscad check-toolpath` checks sliced G-code against design geometry, bores, walls, gaps, and firmware rules directly from the command line

- How to install it: [install.md](https://github.com/praveenperera/feruscad/blob/master/docs/install.md)
- How to write a model: [language.md](https://github.com/praveenperera/feruscad/blob/master/docs/language.md)

It is still early and names may change. Inspect parts in your slicer or CAD tool before printing or machining. Native CAD rebuild checks for Fusion, Inventor, and SOLIDWORKS remain separate from the offline checks run in CI.

`SHA256SUMS` has the checksum of each archive. The programs are not signed.
