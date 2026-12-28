# Convert CAD files in your browser

Open [the converter](https://feruscad.com/convert/) and choose one file, or drop it anywhere on the page.
Dropping another file replaces the current job and its downloads.
You can also try the sample drawing without a file.

The browser reads **Fusion 360 F3D** documents, **F3Z** packages with all referenced documents inside,
and single **Inventor IPT** and **SOLIDWORKS SLDPRT** parts.
Fusion conversion uses the saved solids. Check the report for changes to colors, joints and feature history.
Other solid CAD inputs are STEP (STP), Parasolid XT/XB, IGES (IGS) and FreeCAD FCStd.

| Input | Output | What changes |
| --- | --- | --- |
| Solid CAD, including IPT and SLDPRT | STEP, Parasolid XT/XB, IGES or FCStd | Exact solid transfer with placements and colors where supported. Parasolid output is unverified in licensed Parasolid software, and FCStd writes fixed solids without editable feature history. |
| STEP, STP, F3D, F3Z, IPT or SLDPRT | Inventor IPT | Select one placement of one closed solid with supported analytic faces and no facets. The part has fixed geometry and no editable feature history. |
| Solid CAD, 3MF, GLB, STL or OBJ | Core 3MF | Shared meshes, placements and plain colors in millimeters with Z up. No printer settings, bed layout or compensation. |
| Solid CAD, 3MF, GLB, STL or OBJ | GLB | Shared meshes, rigid placements and plain colors in meters with Y up. |
| Solid CAD, 3MF, GLB, STL or OBJ | Binary STL | One file with all placed triangles. No names, colors or units. Read the coordinates as millimeters with Z up. |
| Solid CAD, 3MF, GLB, STL or OBJ | OBJ | One object per placed solid in millimeters with Z up. No material library or unit record. |
| DXF | SVG | Choose **Cut** for paths or **Picture** for display. The page origin and direction of the Y axis change. |
| SVG | DXF | The writer uses millimeters. Styles can change and some elements can be omitted. |

## Check the plan

1. Check the scale. Solid CAD files, 3MF and GLB supply their own units. Choose **Source unit** for STL, OBJ or a drawing without a scale. For example, choose **in** if a distance of 1 means one inch.
2. Check the counts. A part can have several placements. **Incomplete** means the reader found an item it cannot use. **Unknown** means the reader could not determine the contents. Missing references stay unresolved.
3. Choose a target. To export a subset, select parts, individual placements or layers. If a whole assembly is incomplete, use **Use all available items** to leave out the missing items. Review any STEP repairs before you accept them.
4. Read the plan. It lists where each property came from, what will change, and any available remedy. Select **Convert** to write and check the result.
5. Drag to turn a mesh or move a drawing. Use the wheel or the zoom buttons to change the view. Download the file and **report.json** separately.

The report uses `feruscad.exchange` version 1. A plan has no output. A written report includes the result of reading the output back. This check does not verify design requirements or printability. STEP, Parasolid, IGES, FCStd, IPT and 3MF previews use a local GLB copy made from the output. The OBJ preview uses a local binary STL copy. For DXF the preview is an SVG made from the output. A preview error leaves the checked download available. The drawing preview darkens the lines for visibility. The downloaded SVG keeps the original stroke widths and colors.

When converting exact CAD to meshes, curved surfaces become triangles. Mesh conversion requires closed solids and does no Boolean union or hole filling. Nested groups become placed parts. A shared 3MF mesh uses one name for all copies. Check the report for changes to labels, gradients, material names and transparency.

## Privacy and limits

The browser requests the page, fonts, scripts and WebAssembly modules from the same site.
It loads extra support when you open an Inventor or Fusion file or choose Inventor IPT as the output.
Conversion runs in a local worker. The converter sends no file contents, names, previews or analytics.
It does not fetch external parts. The report can include file and part names. The command you copy includes the file name.

Use the [local command](#use-the-local-command) for multi-file Inventor IAM and SOLIDWORKS SLDASM assemblies.
When the browser reads one of these assemblies with external references,
it lists the missing files and shows a command you can copy. It does not export a partial assembly.

The browser accepts files up to 25 MiB (up to 128 MiB of unpacked stream data inside compound Inventor and SOLIDWORKS files), 500,000 placed triangles, and 500,000 encoded output triangles (shared meshes count once for GLB and 3MF, and once per placed copy for STL and OBJ).
Fusion limits unpacked structural data to 8 MiB per member and 32 MiB in total, including embedded documents.
The local command has the same archive and assembly limits.
WASM callers that embed the module directly can pass `"preview": "none"` to skip building a separate preview mesh.
For an STL or OBJ file above 25 MiB and up to 64 MiB, choose **Source unit**
to show the local command with the correct scale.
A complex file can exhaust browser memory before either limit. During a job, **Cancel** stops the worker and clears the job.
If the worker stops unexpectedly, you can still copy the local command.
The local CLI accepts files up to 64 MiB. For larger files, export a smaller selection from the source application first.
There is no server fallback.

## Use the local command

With [FerusCAD installed](install.md), open a shell in the folder with the file.
Copy the command on the page or use these examples.

```sh
feruscad inspect motor.step --json
feruscad convert motor.step --to glb -o motor.glb
feruscad convert motor.glb --to 3mf -o motor.3mf
feruscad convert motor.3mf --to obj -o motor.obj
feruscad convert motor.obj --unit mm --to stl -o motor.stl
feruscad convert motor.step --to stl -o plug.stl --select body-2 --report report.json
feruscad convert plate.dxf --to svg -o plate.svg --unit mm --svg-look cut
feruscad convert plate.svg --to dxf -o plate.dxf
```

Use `--dry-run --json` to read the plan first. The CLI has its own limits.
It cannot recover a missing part.

The CLI reads [Fusion and Inventor files](command.md#fusion-and-inventor-solids)
and [SOLIDWORKS parts and assemblies](command.md#solidworks-parts-and-assemblies).
For an assembly, put all parts and subassemblies in the same folder as the top assembly.

```sh
feruscad inspect plate.f3d --json
feruscad inspect frame.f3z --json
```

Read `fusion_history` to inspect the saved Fusion design. It lists parameters,
literal values, formulas, planar sketches, 3D `spatial_sketches`, sketch entities,
constraints with typed operands (`entity`, `frame`, `model`), distance axes and
centerline `linear_diameter` flags, angle sectors, sketch pattern layouts and
instances, native relation values, features, joints with their connected
targets (`occurrence`, `in_context` with its enclosing `assembly`, `definition`,
`owner` when resolved to the owning definition, and `unresolved` with any stored
native name, without motion limits or offsets) and articulation roots. Each product definition has its own timeline with rollback flags and any
problems with the step order. A dependency goes from the reader to its target.
An `imported` reference comes from the file. An `inferred` state dependency points
to the earlier model state of the referenced scope (`state`) instead of repeating
every preceding feature. In a translated formula, `$0` names the first entry in
`references`. Cached lengths use mm and angles use radians. The declared unit can
differ from the cache unit.

The reader keeps hidden parts in their saved positions. It excludes suppressed,
inactive and rolled-back occurrences. A missing linked file or placement stops
the import. Conversion omits the design history. It does not evaluate formulas,
rebuild sketches or solve joints.

History inspection allows up to 512 features and 2,048 parameters per scope, and up
to 2,048 features, 8,192 parameters, 32,768 design records including articulations,
and 32,768 direct dependencies across an archive or package. If only the dependency
graph exceeds its limit or cannot be read, `dependencies` is `null` and the transfer
log records `fusion_dependencies_unavailable` while keeping the rest of
`fusion_history`. If another history limit prevents extraction, the reader omits
`fusion_history` and records `fusion_history_unavailable` while still importing the
saved solids. A timeline that exceeds the [assembly traversal limits](../DESIGN.md#fusion-parts-and-assemblies)
records `fusion_timeline_limit` and stops the import because rollback can change
which parts are present.
Verification used offline readers only. **0 native Fusion runs**.

For Inventor parts and assemblies, use these commands.

```sh
feruscad inspect plate.ipt --json
feruscad inspect frame.iam
feruscad convert frame.iam -o frame.step
feruscad convert plate.ipt -o plate.FCStd
feruscad convert block.step --to ipt -o block.ipt
feruscad inspect plate.sldprt --json
feruscad convert plate.sldprt --to step -o plate.step
feruscad inspect frame.sldasm
feruscad convert frame.sldasm --to glb -o frame.glb
```

## Inventor parts and assemblies

The reader supports RSe metadata version 8 with zlib or Zstd compression,
including Zstd streams used by Inventor 2026. It reads part parameter headers
for segment versions 15–22, 23–24, 25–27 and 28–30 (Inventor 2011–2026).
IAM import supports only link schema 12, typical of Inventor 2021 and earlier.
The reader refuses schema 15 assemblies from Inventor 2022 and later.
Offline checks used a NIST Inventor 2021 part and synthetic files.
All IAM tests used synthetic assemblies.

Put all referenced IPT and IAM files in the same folder as the top assembly.
The CLI matches filenames without regard to ASCII case. It ignores folders in saved
paths and skips symbolic links. Missing or ambiguous files (including two distinct
parts sharing a filename under different document IDs), cycles, missing placements
and non-rigid transforms stop the import. The reader accepts empty assembly
geometry records and omits wire-only cosmetic welds. It stops if the assembly names
or contains a changed solid body, such as a part with an assembly cut or a weld bead.
In parts with body kind descriptors, the reader imports finished solid bodies and
reports skipped construction, mould, surface or source bodies. Suppressed assembly
occurrences flagged in `AmDc` are omitted and reported in the transfer log.
Use an occurrence ID from `inspect` with
`--select` to export one placed body.

The reader imports the saved solids and rigid placements. It flattens nested groups.
Use `inspect --json` to see read-only part parameter values in source units and sketch and
feature record numbers, members and input slots under `inventor_history`. The report
identifies omitted assembly design records and incomplete or unavailable part
inventories. If a sketch or feature list is unreadable, the reader keeps the
parameters it can read. Equations, constraints, mates, model
states, colors, materials and annotations do not transfer. Check the report for any
curved faces that became facets. Available outputs include STEP, IGES, Parasolid XT
and XB, FCStd, GLB, 3MF, STL and OBJ. IPT output requires one supported solid and
has no editable timeline. Validation is offline only. **0 native Inventor runs**.

## SOLIDWORKS parts and assemblies

Use `feruscad inspect` or `feruscad convert` for `.sldprt` and `.sldasm` files.
In the Rust library, enable `solidworks` in `feruscad-exchange`. Use `solidworks_format` to identify
SLDPRT parts and SLDASM assemblies by their contents. Use `solidworks_members`
for one assembly. For nested assemblies, set `remaining` to `limits.expanded_bytes`
once and pass `&mut remaining` to `solidworks_members_within` for every lookup,
starting with the top assembly. Stop lookups on `Refusal::LimitExceeded` or
when no bytes remain. Supply the files, including any that failed lookup, to `Exchange::open`
in `Inputs.dependencies`. The reader uses only the last name in each path and
ignores ASCII case. It never opens paths from the assembly.
If two saved paths end in the same filename, the reader uses the same supplied
file for both and reports the match. Check that the two paths refer to the
same component. Conflicting creation times or two supplied files with the
same name stop import.

The reader imports saved solids in mm, with supported analytic surfaces,
names and face colors. It skips non-solid bodies and suppressed occurrences
and lists them in the report. Hidden active components become visible and
the report identifies them. The reader requires at least one solid. It uses saved
rigid placements and flattens nested assemblies. You can select each copy
separately. Components must use the default configuration. Missing or ambiguous
files, cycles, mirrors, scale changes, virtual parts and flexible components
stop import. If the parent lists the contents of a subassembly, its members,
suppression states and placements must agree with the supplied file.
The reader allows small rounding differences and a fully suppressed
subassembly if another component supplies a solid. A component with an
unreadable Features index stops import. Without this index, a part must
have only configuration 0.

The reader checks plain and compressed `__ZLB` streams. It scans document
settings in `Config-N`, feature indexes and `ResolvedFeatures`, and refuses
assembly solids, non-empty `Config-N-FeatureBodies` streams, detected cuts or
welds, unknown feature classes and unreadable assembly indexes. Only the active
configuration's `ResolvedFeatures` archive or a populated `KeyWords` index
clears the cut check; otherwise the report includes
`solidworks_assembly_features_unchecked` to warn that assembly cuts could not
be ruled out. The reader skips an empty ghost partition, checks a nonempty one
for solids and reports any non-solid bodies it omits. It also checks recorded
`swCreationTime` values against supplied components when both are present.

Check `solidworks_history` for feature names, displayed dimensions and equation
text. Missing, unreadable or oversized indexes can leave this list incomplete
when you open a part on its own.
The total byte limit still applies. No feature replay, mates,
materials or annotations transfer. Outputs include STEP, IGES, Parasolid XT
and XB, FCStd, GLB, 3MF, STL and OBJ. With `inventor` enabled, one supported
solid can also become a fixed IPT part.

Supported saved partition schemas are `SCH_1300000_13006` and embedded
`*_32001_13006`; newer partition schemas (such as 36001 and 37102) and parts
with non-empty imported `Config-N-FeatureBodies` streams are refused. Offline
checks used generated parts, a CC0 blind-cut part and synthetic assemblies.
**0 native SOLIDWORKS runs**.

## Run the converter locally

To serve a local copy, install the Rust target with `rustup target add wasm32-unknown-unknown`
and run `site/build-convert.sh` from the repository root. Serve the whole `site/` folder over HTTP.
The generated modules are excluded from Git. See [the site instructions](../site/README.md).
