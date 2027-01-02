# feruscad-exchange

Portable, offline inspection and conversion of CAD solids, meshes, and 2D drawings for [FerusCAD](https://github.com/praveenperera/feruscad).

`feruscad-exchange` powers both the `feruscad` CLI (`formats`, `inspect`, `convert`, and commercial CAD export) and the browser WebAssembly converter at [feruscad.com/convert](https://feruscad.com/convert/). Every conversion runs inside explicit byte, triangle, and expansion limits (`Limits`), validates selection and transfer plans before writing geometry, and verifies output readback before publishing bytes.

## Formats

- **Always enabled:** STEP (`.step`/`.stp`), Parasolid (`.x_t`/`.x_b`), IGES (`.igs`/`.iges`), FreeCAD (`.FCStd`), 3MF, GLB, binary STL, OBJ, DXF, and SVG.
- **Optional Cargo features:**
  - `fusion`: Fusion 360 (`.f3d`, `.f3z`) reader with `FusionHistory` inspection, plus `write_fusion`, `write_fusion_assembly` and `write_fusion_fixed` writers.
  - `inventor`: Autodesk Inventor (`.ipt`, `.iam`) reader with `InventorHistory` inspection, plus fixed and editable `export_inventor` writers.
  - `solidworks`: SOLIDWORKS (`.sldprt`, `.sldasm`) reader with `SolidworksHistory` inspection, plus `write_solidworks` and `write_solidworks_fixed` writers.

## Translating a parametric model through CADIR

Enable either `fusion` or `inventor` to use the `cadir` module. Pass a model
and its current rebuild to `export_parametric_to_cadir`. The result contains
the neutral document, its canonical JSON and a transfer report.
Use `import_parametric_from_cadir` for a typed document or
`import_parametric_from_cadir_json` to include reader diagnostics.

`CadirTranslationMode::Strict` refuses a translation that loses intent.
`AllowLossy` returns usable geometry and lists what changed. Inspect
`partition_losses(&result.transfers)` for fixed history, unsupported items
and mesh approximations. If no usable part survives import, `NoUsableModel`
includes the recorded losses.

Export reads its own document back before it returns it. Each difference in
parameters, geometry, steps, places or mates is a loss with the reason
`readback_difference`, so a strict export gives a document that a strict import
accepts.

Equations, primitives and the mates of flat assemblies can remain editable. The
primitives are boxes, cylinders, cones, spheres and tori that stand upright at a
fixed place. Their sizes can be numbers or parameters, however the plane or the
sketch is written. These cases keep the solid and report a loss of history:

- A box whose place depends on its size, such as a centred box with a parameter
  as its width. A CADIR box starts at a corner, and a CADIR place cannot hold half
  of a parameter. Every `Solid::block` of the SDK is such a box, because the SDK
  makes its sizes parameters. A centred box with fixed sizes in a `.fcad` model
  stays editable.
- A size from a parameter in a part of an assembly. CADIR lets a dimension use
  only the parameters of its own part, so the part reports
  `parameter_outside_part_scope`. Parts with fixed sizes stay editable. A model of
  one part that is neither held nor moved is no assembly, so its parameters stay.
- A rectangle that does not start at its lowest corner, or does not run
  counterclockwise from there. It reports `feature_history_unsupported`.
- A size that CADIR does not allow, such as a height of zero or less. It reports
  `size_not_positive`. After an import, a size from a parameter refuses such
  values too.

An equation nested more deeply than CADIR allows keeps its value and reports
`expression_replaced_by_value`.

A step replaces the stored solid only when it rebuilds the same faces, edges
and vertices. Otherwise import keeps the stored solid and reports
`feature_geometry_mismatch`.

Import first tries all joints together as mates. If they do not hold, a joint
that contradicts the stored placements is left out. The others form groups that
are connected through occurrences that can move, and each group is checked on
its own. A group that fails loses all its mates, also the valid ones, but takes
none from another group. This happens when a lost mate lets the solver move a
part, such as one that only a `Concentric` mate still holds. It also happens when
the solver does not stay at the places that it found before, as with some loops
of `Concentric` mates. These mates report `joint_placement_mismatch`, and a group
that leads to no fixed part reports `joint_unanchored`.

A step that was inferred or generated reports `step_origin_unsupported`,
because it reads back as authored. A body without steps, such as an imported
solid, passes strict mode in both directions if its step has the name `Imported`.
CADIR does not hold another name, so export reports it as a loss.
An occurrence comes back at the place that the mates gave it, so an imported
model starts from there and not from the places before the mates.
Nested instances export at their solved world poses. Their hierarchy, local
mates and mechanical couplings are reported as losses. Unsupported sketch
relations, split seams and print instructions also appear in the report.
Import composes parent and child placements and skips instances that require
an unavailable external prototype or a non-rigid transform. Parts that no
occurrence uses stay in the model as definitions. Parts, occurrences,
parameters and mates keep their order.

FerusCAD uses millimetres, tonnes, degrees and seconds. CADIR stores canonical
quantities in millimetres, kilograms, radians and seconds. Each literal comes
back as the number that was written. Where the radians of an angle joint do
not determine the degrees, the joint also carries a `feruscad:degrees`
option, which import checks against the stored angle. An evaluable
formula without a cached value stays editable with a
`parameter_value_unverified` report. When the formula disagrees with the
stored quantity, permissive import keeps the usable stored value as a
constant and reports the mismatch.

## Exporting a parametric part

Part exports list omitted subassemblies, occurrences, local mates and mechanical
couplings individually. Local names include their definition, such as
`drive/pinion`. Whole-model Fusion export refuses nested instances because it
cannot verify their placements. For flat models, strict mode refuses couplings.
`AllowFixed` can retain the checked placements and reports each omitted coupling.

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
| Fusion | Extrusions, revolutions, supported cuts and plain drills, circular patterns, threads, straight gears, lofts with straight walls between parallel sections, named fillets and chamfers, whole assemblies | Decoded timeline, sketches, parameter bindings, picked regions, points and edges, stage solids, joints and places |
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

### Fusion body moves

The writer checks that each Move selects one body and owns the expected free
transform. It compares the decoded body, Move mode and matrix with the recipe.
Each component has a distinct range of history state numbers so that identical
sequences of features in different components remain distinguishable.
After joining components it checks the selected body and transform again against
each component's recipe. For a selection decoded only as a native record number,
the browser entry and the stored history must identify the same body through
the feature that created it. Intermediate Moves require stored states with
unchanged body IDs. The final body count guards against unintended copies.

### Fusion rods, worms and springs

A circular pad can follow two moving endpoints in a plane of fixed orientation. A full
revolution about their line keeps the endpoints and radius driven.
When the endpoints travel along a fixed line, a centered disc can extrude in
either direction as the endpoints exchange order. They must remain distinct.
On either end of a signed pad or reversible rod, round and polygonal pockets
positioned by coordinates follow the face when it reverses. Axis-aligned caps
also accept distance dimensions along horizontal or vertical constraints.
If the cap's sketch axes rotate in the plane, as on a diagonal rod, the writer
refuses distance dimensions. Coordinates still work for pockets and round
drills, including counterbores and countersinks.
On a face that cannot reverse, a sketch that a parameter rotates can use a
distance dimension only if the source keeps the distance above 0.
One-sided through cuts preserve the stock behind their starting plane.
Pads and more complex sketches need a face whose normal stays fixed.

On straight planetary gears, a sun or planet bore follows its diameter parameter in the blank sketch.

A worm with one thread (`worm` and `meshed_worm`) is a sketch of its section, a sweep that turns it along the
axis and a cut that trims both ends. Module, diameter, length, wheel thickness, wheel teeth, backlash, pressure
angle, root clearance and the bore stay driven, for either hand and for modules measured square to the thread or in
the plane of the wheel. The worm stays in mesh when they change. It can be moved, also by parameters, and combined
with pads, revolves and other plain solids. Arcs follow the flanks, and the file is within 0.03 mm of the source.
Plain solids that the source moves and combines keep their steps in the same way without a worm.

`Strict` refuses a worm with more than one thread or whose number of threads follows a parameter, a rotation by
parameters that tilts the axis of the worm, and the wheel (`worm_wheel`). `AllowFixed` writes a `CheckedFixedSolid`
for these. In an assembly, a joint can hold a worm whose last motion is such a rotation, and it stays editable. Worms
are checked offline with changed parameters against a rebuild of the source. Autodesk Fusion 2707.1.38 also rebuilt
them after such edits, and again after save and reopen, within 0.009 mm of a fresh build.

Fusion's Compute All rebuilds round Coil sections in an axial plane. FerusCAD
keeps the section perpendicular to the helix. For an open spring with 9 mm coil
diameter, 1 mm wire, 3 mm pitch and four turns, the volume drops from 89.325 to
88.826 mm³. The end faces change on both `Open` and `OpenGround` springs.
Closed springs also need dead turns that a constant-pitch Coil omits.
`write_fusion_spring` therefore refuses editable export in `Strict` mode.
`AllowFixed` attempts a checked fixed solid and reports `coil_section_not_preserved`
for open ends or `closed_spring_dead_turns` for closed ends.

The reader defaults to 128 MiB of expanded data and caps the requested budget at 256 MiB.
The writer checks both the expanded data and the finished ZIP against the default limits.
For separable rational spline surfaces the writer checks an unweighted representation
against a 0.000001 mm tolerance.

### Fusion assemblies

After joining the components, the writer checks shared and renamed equations, including
aliases and unnamed sketch and feature dimensions. It checks which dimensions each
step uses and which parameter drives each dimension. Repeated occurrences of one
component share its equations.

When a part is refused, its refusal covers mates that depend on it. Other parts
still report their own unsupported placements and mates.

`export_parametric_scope(&rebuilt, &ExportScope::WholeModel, ParametricTarget::Fusion, mode)` and
`write_fusion_assembly` write one F3D with a component for each part. Mates that Fusion has a joint
for become native joints, so they still move. Each side of a joint is the origin of its component or a
joint origin with its own offsets and angle as equations, because Fusion computes the frame again from
these. Each joint needs a Z direction along a component axis on **both** sides, up to sign.
The two axes can have different names. A fixed rigid rotation can use any such pair. A driven
turn must keep its axis through edits. The writer uses the component origin, X/Y direction
references where needed, the origin's `AngleZ` and flip, and the joint's `alignAngle` and three offsets.

For sliders the writer tries the supplied frame axes. An askew V-groove may admit another
frame with Z perpendicular to the slide direction that the writer does not try.

Autodesk Fusion 2707.1.38 preserved all 176 tested assembly states across
`quarter_turn` (including the flip between differently named axes), `upside_down`,
`leaning_fixed`, `compound_fixed`, `driven_tilt_fixed` and 15 mated assemblies.
The fixed `Open` and `OpenGround` springs also kept their geometry in all eight
states checked on open, after Compute All, on reopen and after a second Compute All.

Fusion 2707.1.38 opened a rigid placement with two point-only origins and six joint sizes at the
stored pose. Compute All kept the origin but lost the tilt encoded by `alignAngleX` with zero
`alignAngleY`. When the writer finds no supported axis-aligned frame, strict assembly export
includes `joint_axis_not_recomputable` in `FusionExportError::AssemblyRefused`. Whole-model
export reports these items through `ParametricExportError::StrictHistoryRefused`. `AllowFixed`
keeps the current pose without this joint and reports the lost formulas or mates. An authored
fixed placement needs no joint and can have any orientation.

`relationships` on the result counts occurrences with a joint, those that stand at a fixed place and mates that were dropped or not captured. It is
separate from the editability of the parts: a file can have editable parts at fixed places.

### Errors of the Fusion writer

| `FusionExportError` | Meaning | `AllowFixed` |
| --- | --- | --- |
| `StrictHistoryRefused`, `AssemblyRefused` | Strict mode asks for a step or place that the file cannot keep | Not returned for a part with a checked fixed body |
| `Unsupported` | The writer cannot represent a shape | May store a checked simpler body. Returned if no body has an exact form |
| `InvalidInput` | The caller names a part or parameter that is not there | Returned |
| `Internal` | The steps give another solid, or the file does not read back | Always returned, as a fixed body would hide a fault |

### Signs, ranges and divisors in Fusion

Fusion gives no error when an edit takes a dimension through 0. In native runs on 2707.1.38, a
distance of `-(a - b)` came back mirrored after it had been exactly 0, and an arc whose bend changed
its side kept its old shape. A division by 0 and the root of a negative number keep the value before
the edit. The writer therefore needs a proof for each of them:

- The bounds of a parameter come from its declared input range, from requirements that compare
  formulas, and from what the source itself asks of a step, such as a height above 0. The value that
  a parameter has now proves nothing
- A dimension with a proven side is written as it is. Otherwise its point is measured from a helping
  point on the negative side, so the dimension stays above 0 on both sides
- Where Fusion has no such construction, such as for the bend of an arc or an angle between lines,
  an unproven side is refused
- A divisor whose range can reach 0 and a root whose range can go below 0 are refused. If the source has
  words for all of it, the reason shows a requirement for `build` that is enough, such as
  `require a * a - b * b >= 0mm2`. It shows none for an input whose name `build` gives to
  something else, for a gap of the printer, or for a value without a unit in the language, such as
  `1 / b - 1 / a`
- A limit holds for every formula that always has the same value. It does not matter in which order the
  source writes the terms, which names it gives them, or that the writer splits long equations
- A limit on a name that only the requirement reads counts as one on the formula of that name. The file
  does not get the name
- A limit can come through a size of its own, as in `let least = 1mm` with `require a - b >= least`. If
  no step and no place reads that size, the file does not have it, and the limit counts with the value of
  now. Otherwise an edit in Fusion could take it to 0, so it proves nothing. All parts of a file count.
  An input that another part reads does not count for a file with one part either
- Two points that both move, such as neighbors on a path, have no range that keeps them apart, as each
  coordinate of their difference can be 0. A model that divides by their distance, as for a unit vector,
  has to state the least distance: `require from.distance_to(to) >= 1mm`. A limit above 0 is enough, and
  one that allows 0 is not. Only requirements that each rebuild compares exactly count, so one that
  the model can skip, or whose failure it ignores, does not
- The `source_limits` transfer names each divisor that only a requirement or the range of an input keeps
  away from 0, and each root that only they keep from going below 0, in all equations of sizes, steps and
  joints. Fusion does not check these limits, so an edit that breaks one keeps old sizes without an error
- A round through cut can use a native Hole when the stock stays at or above ground.
  If this depends on declared ranges, `source_limits` lists the ranges used in the check
- Fusion cannot keep a parameter whole or inside a range. `integer_limits` and `source_limits` in
  `transfers` name the limits that a person has to keep in Fusion

To keep a part editable, declare the range of its inputs.

## No hacks in native CAD writers

These rules hold for Fusion and for every other commercial format.

- No constant, special case or allowance exists for one sample. A rule has to hold for unrelated
  designs and after edits
- No byte patch can do nothing without an error. A change of a record first matches the whole form
  that it expects, and any other form is refused
- A check is never loosened for a design that fails it. Permitted differences are a closed, typed
  list
- Fixed or baked geometry never passes for editable. `editability` and `transfers` name it
- What a format really requires stands in its adapter, with the native run or reference that shows
  it and a check that fails closed
- A change counts as natively verified only for the exact commit on `master` that native runs
  opened, edited, saved and opened again

`DESIGN.md` lists the native evidence for Fusion.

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
