# feruscad-exchange

Portable, offline inspection and conversion of CAD solids, meshes, and 2D drawings for [FerusCAD](https://github.com/praveenperera/feruscad).

`feruscad-exchange` powers both the `feruscad` CLI (`formats`, `inspect`, `convert`, and commercial CAD export) and the browser WebAssembly converter at [feruscad.com/convert](https://feruscad.com/convert/). Every conversion runs inside explicit byte, triangle, and expansion limits (`Limits`), validates selection and transfer plans before writing geometry, and verifies output readback before publishing bytes.

## Formats

- **Always enabled:** STEP (`.step`/`.stp`), Parasolid (`.x_t`/`.x_b`), IGES (`.igs`/`.iges`), FreeCAD (`.FCStd`), 3MF, GLB, binary STL, OBJ, DXF, and SVG.
- **Optional Cargo features:**
  - `fusion`: Fusion 360 (`.f3d`, `.f3z`) reader with `FusionHistory` inspection, plus `write_fusion` and `write_fusion_fixed` writers.
  - `inventor`: Autodesk Inventor (`.ipt`, `.iam`) reader with `InventorHistory` inspection, plus fixed and editable `export_inventor` writers.
  - `solidworks`: SOLIDWORKS (`.sldprt`, `.sldasm`) reader with `SolidworksHistory` inspection, plus `write_solidworks` and `write_solidworks_fixed` writers.

## Exporting an assembly

Call `export_solidworks_assembly` or `export_inventor_assembly` with a rebuilt
model and a history mode. Save each part with its returned file name beside
the assembly. Pass those same names and bytes to `read_solidworks_assembly`
or `read_inventor_assembly` for offline readback.

Use `AssemblyReport::from(&export.relationships)` or
`AssemblyReport::from(&fcstd.assembly)` for the common account of native
joints, driven placements, fixed placements and losses. Strict mode refuses
a dropped mate. Allow-fixed mode lists each loss.

Strict Inventor and SOLIDWORKS exports refuse every parameter-driven placement
formula, even when mates fully determine the part. Both store numeric component
transforms. FreeCAD can keep placement expressions on grounded or unmated
parts. For a moving mated part it accepts a redundant starting formula only
when the part has zero degrees of freedom and every mate in its connected
group survives as a joint. The group includes mates up to each stationary
part and stops there. A part is stationary if explicitly held or never
named as the moving side of a mate.
SOLIDWORKS also refuses stationary occurrences in strict mode. Allow-fixed keeps
their transforms and reports the missing holds.

The commercial exports list the remaining Windows checks in `native_checks`.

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

### Editable history and offline checks

The writers check the actual sketch, equations, supports and feature order
for each part. The table lists candidates for editable export. Unsupported
combinations still require a fixed base or a refusal.

| Target | Editable candidates | Offline evidence |
| --- | --- | --- |
| STEP AP242 | None | Reopened bodies, placements, curved supports, bounds and volume |
| Fusion | XY stock extrusion, supported cuts and plain drills, named fillets and chamfers | Decoded timeline, sketches, parameter bindings, edge selections and stage solids |
| Inventor | XY stock and joined extrusions, supported cuts and plain drills, named fillets and chamfers | Feature graph, dimensions, supports and ACIS boundaries |
| SOLIDWORKS | Origin-based rectangular stock, supported cuts, linear and rectangular cut patterns, named corner finishes | Feature records, dimensions, equations, persistent face names and Parasolid partition |

For a SOLIDWORKS `Work::Pattern`, use a circular prism cut from the XY
datum with positive depth within the stock. The seed is the first
instance. Use literal counts from 2 to 100 per direction and positive
X or Y spacing, with perpendicular directions for a grid. Spacing may
reference a parameter. Centering, staggering, circular placement and
driven counts require fixed geometry. A translated `authored_cut_pattern`
retains the seed cut and its native pattern.

Headed drills, computed profiles (including ellipses), revolutions, lofts,
sweeps, beveled extrusions, shells, face edits, filtered edge selections and
mechanical primitives require fixed geometry. A named edge finish can stay
editable where the same finish selected by a query cannot. Inspect the
operation and profile reasons alongside the feature names, including
nested tools and secondary sections. Print settings are local intent and
are reported separately from construction history.

## Pipeline

1. Supply raw bytes in `Inputs` (including any explicit sibling files for multi-file assemblies) and open a `Session` with `Exchange::open(inputs, Limits::default())`.
2. Call `session.inspect()` to read the `Inventory` (format, units, available/incomplete/unknown items, selection IDs, targets, and optional commercial history).
3. Validate a `Selection` (`Selection::Whole` or `Selection::Subset(ids)`) with `session.select(...)` and build a checked `Plan` with `session.plan(selected, target, policy)`.
4. Execute the plan with `plan.execute(&mut out, progress)` to write the artifact and inspect the `Report` and `Transfer` log.

For STEP, `Inventory::millimeters_per_unit` is set only when every body has the same known scale. For mixed units, read the per-body `units` transfers. SOLIDWORKS color losses also name the affected body when its source record identifies the owner.

GLB plans count a separate mesh for each copy that needs its original transform applied to the vertices. Copies with rounded 3D rotations share a mesh when the correction fits the readback tolerance for that solid. The writer keeps each translation separate from the shared vertices.

All verification is offline (no native Fusion 360, Inventor, or SOLIDWORKS binaries are invoked). See [docs/convert.md](https://github.com/praveenperera/feruscad/blob/master/docs/convert.md) for format details and limits.

## License

[Apache-2.0](LICENSE) · [Third-party notices](NOTICES.md)
