# feruscad-exchange

Portable, offline inspection and conversion of CAD solids, meshes, and 2D drawings for [FerusCAD](https://github.com/praveenperera/feruscad).

`feruscad-exchange` powers both the `feruscad` CLI (`formats`, `inspect`, `convert`, and commercial CAD export) and the browser WebAssembly converter at [feruscad.com/convert](https://feruscad.com/convert/). Every conversion runs inside explicit byte, triangle, and expansion limits (`Limits`), validates selection and transfer plans before writing geometry, and verifies output readback before publishing bytes.

## Formats

- **Always enabled:** STEP (`.step`/`.stp`), Parasolid (`.x_t`/`.x_b`), IGES (`.igs`/`.iges`), FreeCAD (`.FCStd`), 3MF, GLB, binary STL, OBJ, DXF, and SVG.
- **Optional Cargo features:**
  - `fusion`: Fusion 360 (`.f3d`, `.f3z`) reader with `FusionHistory` inspection, plus `write_fusion` and `write_fusion_fixed` writers.
  - `inventor`: Autodesk Inventor (`.ipt`, `.iam`) reader with `InventorHistory` inspection, plus fixed and editable `export_inventor` writers.
  - `solidworks`: SOLIDWORKS (`.sldprt`, `.sldasm`) reader with `SolidworksHistory` inspection, plus `write_solidworks` and `write_solidworks_fixed` writers.

## Exporting a parametric part

Call `export_parametric(&rebuilt, &part_key, target, mode)` after
`ParametricModel::rebuild()`. The part key selects a definition in local
coordinates. Rebuild again after editing a parameter. `ParametricTarget::Step`
writes AP242. The optional features enable `Fusion`, `Inventor` and
`Solidworks` targets.

`HistoryMode::Strict` requires editable construction. A refusal includes
the affected items and reasons. `HistoryMode::AllowFixed` permits a checked
fixed base with editable later features, or a fixed B-Rep of the rebuilt
part. STEP always requires this mode. Inspect `editability` and `transfers`
on the result for lost dependencies, omitted print instructions and checks
that need to be repeated. A writer that cannot represent or verify the
boundary returns an error without publishing bytes.

## Pipeline

1. Supply raw bytes in `Inputs` (including any explicit sibling files for multi-file assemblies) and open a `Session` with `Exchange::open(inputs, Limits::default())`.
2. Call `session.inspect()` to read the `Inventory` (format, units, available/incomplete/unknown items, selection IDs, targets, and optional commercial history).
3. Validate a `Selection` (`Selection::Whole` or `Selection::Subset(ids)`) with `session.select(...)` and build a checked `Plan` with `session.plan(selected, target, policy)`.
4. Execute the plan with `plan.execute(&mut out, progress)` to write the artifact and inspect the `Report` and `Transfer` log.

For STEP, `Inventory::millimeters_per_unit` is set only when every body has the same known scale. For mixed units, read the per-body `units` transfers. SOLIDWORKS color losses also name the affected body when its source record identifies the owner.

GLB plans count a separate mesh for each copy that needs its original transform applied to the vertices. Copies with rounded 3D rotations share a mesh when the correction fits the readback tolerance for that solid. The writer keeps each translation separate from the shared vertices.

All verification is offline (no native Fusion 360, Inventor, or SOLIDWORKS binaries are invoked). See [docs/convert.md](https://github.com/praveenperera/feruscad/blob/master/docs/convert.md) for format details and limits.

## License

[Apache-2.0](LICENSE)
