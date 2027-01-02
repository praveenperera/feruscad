# Convert CAD files and export editable CAD

Use FerusCAD to convert existing CAD, mesh, and drawing files either in your browser at [feruscad.com/convert](https://feruscad.com/convert/) or locally with `feruscad convert`, or use `feruscad export` to generate editable parametric CAD directly from a `.fcad` model.

## Browser vs. local CLI

Both the browser converter and the local CLI run the same offline engine with zero server uploads. Choose whichever fits your file size and workflow:

| Feature | Browser ([feruscad.com/convert](https://feruscad.com/convert/)) | Local CLI (`feruscad convert` / `inspect`) |
| --- | --- | --- |
| Install required | None | [Install FerusCAD](install.md) |
| Execution | 100% local in a Web Worker (zero uploads) | 100% offline local process |
| WebAssembly download | Core WASM for neutral/mesh/SLDPRT formats; extended WASM loads on demand only for Fusion (`.f3d`/`.f3z`) or Inventor (`.ipt`/`.iam`) | Native binary (all formats included) |
| Max input file size | 25 MiB (up to 128 MiB unpacked compound streams) | 64 MiB (up to 128 MiB unpacked compound streams) |
| Triangle budget | 500,000 placed and 500,000 encoded triangles | 4,000,000 placed and 4,000,000 encoded triangles |
| Multi-file assemblies (`IAM`, `SLDASM`) | Lists missing sibling files and prints the CLI command to copy | Supported when all referenced parts sit in the same folder |
| Editable parametric CAD output | No (fixed solids only) | Use `feruscad export` on a `.fcad` model (see below) |

## Convert in your browser

Open [feruscad.com/convert](https://feruscad.com/convert/) and choose one file, or drop it anywhere on the page. Dropping another file replaces the current job and its downloads. You can also try the built-in sample drawing without a file.

The browser reads **Fusion 360 F3D** documents, self-contained **F3Z** packages, single **Inventor IPT** and **SOLIDWORKS SLDPRT** parts, and neutral solid CAD (**STEP/STP**, **Parasolid XT/XB**, **IGES/IGS**, **FreeCAD FCStd**), plus **3MF**, **GLB**, **STL**, **OBJ**, **DXF**, and **SVG**. Fusion conversion uses the saved solids; check the report for changes to colors, joints, and feature history.

| Input | Output | What changes |
| --- | --- | --- |
| Solid CAD, including IPT and SLDPRT | STEP, Parasolid XT/XB, IGES, or FCStd | Exact solid transfer with placements and colors where supported. Parasolid output is unverified in licensed Parasolid software, and FCStd writes fixed solids without editable feature history. |
| STEP, STP, F3D, F3Z, IPT, or SLDPRT | Inventor IPT | Select one placement of one closed solid with supported analytic faces and no facets. Output has fixed geometry and no editable feature history. |
| Solid CAD, 3MF, GLB, STL, or OBJ | Core 3MF | Shared meshes, placements, and plain colors in millimeters with Z up. No printer settings, bed layout, or compensation. |
| Solid CAD, 3MF, GLB, STL, or OBJ | GLB | Shared meshes, rigid placements, and plain colors in meters with Y up. |
| Solid CAD, 3MF, GLB, STL, or OBJ | Binary STL | One file with all placed triangles in millimeters with Z up. No names, colors, or units. |
| Solid CAD, 3MF, GLB, STL, or OBJ | OBJ | One object per placed solid in millimeters with Z up. No material library or unit record. |
| DXF | SVG | Choose **Cut** for hairlines or **Picture** for display. Page origin and Y direction change. |
| SVG | DXF | Written in millimeters. Styles can change and unsupported elements may be omitted. |

## Check the browser plan

1. Check the scale. Solid CAD, 3MF, and GLB carry units. Set **Source unit** for STL, OBJ, or scaleless drawings (for example, **in** if `1` means one inch).
2. Check the counts. A part can have multiple placements. **Incomplete** means an item could not be used; **Unknown** means its contents could not be identified. Missing references stay unresolved.
3. Choose a target and optional selection. Select specific parts, placements, or layers to export a subset. For an incomplete assembly, click **Use all available items** to omit missing members. Review any STEP, Parasolid, or SOLIDWORKS geometry repairs before accepting them.
4. Read the plan. It lists property origins, changes, and remedies. Select **Convert** to write and read-back-check the output.
5. Orbit a 3D preview or pan/zoom a 2D drawing, then download the converted file and **report.json**.

Reports use `feruscad.exchange` version 1. A plan has no output; a written report includes read-back verification of the output (not printability or design checks). Previews use local GLB (for solid CAD and 3MF), local binary STL (for OBJ), or local SVG (for DXF). A preview error never blocks the checked download.

Converting exact solids to meshes tessellates curved faces into triangles. Mesh export requires closed solids and does no Boolean union or hole filling. Nested groups flatten to placed parts, and shared 3MF meshes share one name across copies.

For GLB and 3MF, the 1 km coordinate limit applies to each placed copy. A distant local origin can move with the placement. GLB output can keep one mesh for copies with rounded 3D rotations. Separate placements preserve fine detail far from the origin. The writer applies explicit scales and shears beyond the rounding limit to the vertices. If correcting a rounded rotation would move the part too far, the writer applies the original matrix to a separate mesh. Readback checks the bounds of each copy against its original placement.

For STEP files with mixed length units, the report lists `mixed_source_units` and gives the scale for each body. The decoded geometry uses mm. The source field `millimeters_per_unit` is null when there is no common scale.

For SOLIDWORKS files, the report identifies the body that lost a face color when the file gives its owner. Other bodies can still retain all their colors.

## Privacy and browser limits

The page loads HTML, scripts, styles, fonts, and WebAssembly modules only from the same origin (`default-src 'self'; connect-src 'self'`). The core WebAssembly module loads first; the extended module loads on demand only when you open a Fusion or Inventor file or export to Inventor IPT. All conversion runs inside a local Web Worker. No file contents, filenames, previews, or analytics leave your browser, and the converter never fetches external references.

Browser limits: 25 MiB per file (128 MiB unpacked compound stream data for Inventor and SOLIDWORKS), 500,000 placed triangles, and 500,000 encoded output triangles (shared meshes count once for GLB/3MF and once per placed copy for STL/OBJ). Fusion limits archives to 4,096 entries and expanded structural data to 128 MiB by default (capped at 256 MiB, with a separate budget for embedded documents) in both browser and CLI. Direct WASM callers can pass `"preview": "none"` to skip building a preview mesh.

For STL or OBJ files between 25 MiB and 64 MiB, choose **Source unit** to generate the matching local CLI command. Click **Cancel** during a job to terminate the worker and clear state; if the worker runs out of memory, the copyable CLI command stays available. Files over 64 MiB must be split or reduced in the source CAD application first. There is no server fallback.

## Editable CAD export from `.fcad`

`feruscad convert` converts existing files into fixed solids. When you author a model in `.fcad`, use `feruscad export` (requires `feruscad --version` >= `0.3.0` for `--ipt`, `--sldprt`, `--f3d`, `--cad-part`, and `--cad-history`) to write **editable parametric CAD** alongside your slicer files:

```sh
# full editable history across all four CAD formats under strict mode
feruscad export examples/plate.fcad --fcstd plate.FCStd --ipt plate.ipt --sldprt plate.sldprt --f3d plate.f3d --cad-history strict --out out/plate --json

# models outside shared history (such as starter.fcad and bracket.fcad) export via checked allow-fixed fallback
feruscad export examples/bracket.fcad --step bracket.step --step-schema ap242 --fcstd bracket.FCStd
feruscad export examples/starter.fcad --cad-part base --ipt base.ipt --sldprt base.sldprt --f3d base.f3d
```

`examples/plate.fcad` preserves full `editable_history` in FreeCAD, Inventor, SOLIDWORKS, and Fusion 360 under `--cad-history strict`. Both parts of `examples/starter.fcad` keep it in FreeCAD and Fusion 360 with `--cad-part base` or `--cad-part lid`; Inventor keeps only the base, and SOLIDWORKS neither. Models that use steps outside shared history capture, such as `examples/bracket.fcad`, export via the default checked `--cad-history allow-fixed` fallback and report each loss in `transfers`.

| Format flag | Target app | Multi-part support | Default (`--cad-history allow-fixed`) | Strict (`--cad-history strict`) |
| --- | --- | --- | --- | --- |
| `--fcstd FILE.FCStd` | FreeCAD 1.0+ | Whole design by default, or one part with `--cad-part` | Keeps shared `Parameters`, constrained sketches, and features where supported; falls back to numeric features or fixed surfaces | Stops without replacing any file if any part loses editable history |
| `--ipt FILE.ipt` | Autodesk Inventor | Single part only (`--cad-part` required on multi-part designs) | Keeps editable sketches/features or checked intermediate base; falls back to checked fixed solid only when every curved face is supported (unsupported curved faces stop the export with exit code 2 and write no files) | Stops without replacing any file if full editable history cannot be kept |
| `--sldprt FILE.sldprt` | SOLIDWORKS | Single part only (`--cad-part` required on multi-part designs) | Keeps editable history where supported (requires rectangular first boss at origin); falls back to checked fixed solid only when every curved face is supported (unsupported curved faces stop the export with exit code 2 and write no files) | Stops without replacing any file if editable history cannot be kept |
| `--f3d FILE.f3d` | Autodesk Fusion 360 | Whole design by default, with a component for each part and joints for mates, or one part with `--cad-part` | Keeps editable sketches/features or checked intermediate base; falls back to checked fixed solid only when every curved face is supported (unsupported curved faces stop the export with exit code 2 and write no files) | Stops without replacing any file if editable history cannot be kept |

A `Bool` input that selects sizes keeps editable history for either value. If it selects different solids or part lists, editable history covers the value of the export, which is its default or what `--set` gives it. The export lists that input in `transfers` with the property `choices` and the outcome `fixed`.

Every editable export rebuilds the captured history with your active input values and verifies that the rebuilt solid matches the verified part in bounds, volume, center of mass, and symmetric difference. All checks run offline (`native_verified: false`). Inspect `export.fcstd_history.editability` or `export.cad[].editability` (`editable_history`, `editable_history_with_lost_sizes`, `checked_intermediate_solid`, `numeric_features`, `numeric_and_fixed`, `fixed_solid`) and `transfers` in `--json` output. See [freecad.md](freecad.md) and [command.md](command.md#editable-freecad-documents-and-cad-parts).

## Use the local CLI

CLI conversion (`formats`, `inspect`, `convert`) requires FerusCAD `0.3.0+`. Check `feruscad --version` first; if an older release is installed, [build from source](install.md#build-from-source). Run these commands from the folder containing your CAD files:

```sh
feruscad formats --json
feruscad inspect motor.step --json
feruscad convert motor.step --to glb -o motor.glb
feruscad convert motor.glb --to 3mf -o motor.3mf
feruscad convert motor.3mf --to obj -o motor.obj
feruscad convert motor.obj --unit mm --to stl -o motor.stl
feruscad convert motor.step --to stl -o plug.stl --select body-2 --report report.json
feruscad convert plate.dxf --to svg -o plate.svg --unit mm --svg-look cut
feruscad convert plate.svg --to dxf -o plate.dxf
```

Pass `--dry-run --json` to inspect the conversion plan and transfer log without writing geometry. For multi-file Inventor (`.iam`) and SOLIDWORKS (`.sldasm`) assemblies, put all referenced parts and subassemblies in the same folder as the top-level assembly.

```sh
feruscad inspect plate.f3d --json
feruscad inspect frame.f3z --json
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

See [command.md](command.md#inspect-and-convert-cad-files) for every CLI conversion flag.

## Common refusals and fixes

| Refusal or symptom | Why it happens | How to fix it |
| --- | --- | --- |
| `select one part with --cad-part` (`export`) | `--ipt` or `--sldprt` was requested on a multi-part `.fcad` design | Pass `--cad-part NAME` using one of the part names printed in the error |
| `strict CAD history refused` / `strict FreeCAD history refused` (`export --cad-history strict`) | A part uses features outside shared editable history (for example a sweep or `part_of_bodies` in any format, a thread or `common` outside Fusion, a loft in Inventor or SOLIDWORKS, a loft in FreeCAD that is joined to or cut from another solid, a loft in Fusion outside [these limits](command.md#lofts-in-fusion), or a SOLIDWORKS first boss not starting at the origin) | Check the listed `transfers` reasons; isolate an editable part with `--cad-part NAME`, use default `--cad-history allow-fixed` for a checked fallback, or export exact B-Rep with `--step part.step --step-schema ap242` |
| `Fusion export does not support this: missing exact face`, `IPT/SLDPRT encoding failed: missing exact face`, curved-face faceting refusal, or `needs one connected solid` (`export --ipt` / `--sldprt` / `--f3d`) | `--ipt`, `--sldprt`, and `--f3d` never substitute flat facets for unsupported curved faces (and `--ipt`/`--sldprt` require a single connected solid); when a part has unsupported curved faces, export stops with exit code 2 and writes no slicer or CAD files even under `--cad-history allow-fixed` | Omit `--ipt` / `--sldprt` / `--f3d` for that part and export `--step` or `--fcstd` instead |
| `Fusion cannot open the stored form of a free-form surface` (`export --f3d`) | A fixed-solid part has a spline surface, such as an elliptical wall or a thread without editable history. FerusCAD stops because Fusion calls a file with the form it would write corrupt. Spline edges are supported | Omit `--f3d` for that part and export `--step` instead |
| `one_solid_required` (`convert --to ipt`) | Inventor IPT output requires exactly one placement of one closed solid | Run `feruscad inspect FILE` and pass `--select body-1.1` (one occurrence ID) |
| Missing assembly members (`IAM` or `SLDASM`) | Referenced parts or subassemblies are missing from the folder, or the file was opened in the browser | Put all referenced files in the same folder as the top assembly and run `feruscad convert` locally |
| Incomplete assembly refusal (`convert`) | Some assembly members could not be resolved | Run `feruscad inspect FILE` and pass `--select` for available IDs (or click **Use all available items** in the browser) |
| File size or triangle limit exceeded | Exceeds browser 25 MiB / 500,000-triangle limit or CLI 64 MiB limit | Use the local CLI for 25–64 MiB files or large triangle counts, narrow with `--select`, or export a smaller selection from the source CAD app if over 64 MiB |
| Unspecified units on STL, OBJ, or DXF/SVG | Format does not store scale metadata | Pass `--unit mm` (or `um`, `cm`, `m`, `in`, `ft`) on the CLI, or set **Source unit** in the browser |
| STEP boundary or outline repair required | Source STEP has open edges or reversed outlines | Review with `--dry-run --json` and add `--allow-repairs` if the repair is acceptable |

## Fusion 360 F3D and F3Z notes

`feruscad inspect plate.f3d --json` and `feruscad inspect frame.f3z --json` expose saved design metadata under `fusion_history`: parameters, literal values, formulas, planar and 3D `spatial_sketches`, sketch entities, typed constraints (`entity`, `frame`, `model`), distance axes, centerline `linear_diameter` flags, angle sectors, sketch patterns, native relations, features, joints (`occurrence`, `in_context` with enclosing `assembly`, `definition`, `owner`, or `unresolved`, without motion limits or offsets), and articulation roots. Each product definition carries its own timeline with rollback flags and step-order notes.

In translated formulas, `$0` names the first entry in `references`. Cached lengths are in millimeters and angles in radians (the declared unit may differ). The reader keeps hidden parts at their saved placements, excludes suppressed, inactive, and rolled-back occurrences, and stops on missing linked files or placements. Conversion uses the saved solids and does not evaluate formulas, rebuild sketches, or solve joints.

History inspection allows up to 512 features and 2,048 parameters per scope, and up to 2,048 features, 8,192 parameters, 32,768 design records, and 32,768 direct dependencies across an archive or package. Exceeding only the dependency limit sets `dependencies: null` and logs `fusion_dependencies_unavailable`; exceeding another history limit omits `fusion_history` with `fusion_history_unavailable` while still importing saved solids. Exceeding the [assembly traversal limits](../DESIGN.md#fusion-parts-and-assemblies) logs `fusion_timeline_limit` and stops import because rollback can change which parts exist. Validation uses offline readers only without running native Fusion 360.

## Inventor parts and assemblies

The reader supports RSe metadata version 8 with zlib or Zstd compression (including Inventor 2026 Zstd streams) and part parameter headers for segment versions 15–30 (Inventor 2011–2026). IAM import supports link schema 12 (typical of Inventor 2021 and earlier) and refuses schema 15 assemblies (Inventor 2022+).

Put all referenced IPT and IAM files in the same folder as the top assembly. Filenames match ASCII case-insensitively; saved directory paths are ignored and symlinks are skipped. Missing or ambiguous files, cycles, missing placements, non-rigid transforms, and assembly-level solid edits (such as assembly cuts or weld beads) stop import. Construction, mould, surface, and source bodies are skipped and reported; suppressed occurrences in `AmDc` are omitted and logged. Use an occurrence ID from `inspect` with `--select` to export one placed body.

`inspect --json` exposes read-only part parameter values (in source units) and sketch/feature record inventories under `inventor_history`. Equations, constraints, mates, model states, colors, materials, and annotations do not transfer. Available outputs include STEP, IGES, Parasolid XT/XB, FCStd, GLB, 3MF, STL, OBJ, and single-solid fixed IPT. Offline checks used a NIST Inventor 2021 part and synthetic files without running native Inventor.

## SOLIDWORKS parts and assemblies

Use `feruscad inspect` or `feruscad convert` for `.sldprt` and `.sldasm` files. In Rust, enable the `solidworks` feature on `feruscad-exchange` and use `solidworks_format`, `solidworks_members`, or `solidworks_members_within` (passing a shared `remaining` budget initialized from `limits.expanded_bytes` across nested assemblies, stopping on `Refusal::LimitExceeded` or zero bytes remaining), then supply discovered files in `Inputs.dependencies` to `Exchange::open`. Matching uses only the final filename component, ignores ASCII case, and never reads saved paths directly. If two saved paths end in the same filename, the reader uses the same supplied file for both and reports the match—verify that both paths refer to the same component. Conflicting `swCreationTime` values or two supplied files with the same name stop import.

The reader imports saved solids in millimeters with supported analytic surfaces, names, and face colors, skipping non-solid bodies and suppressed occurrences (listed in the report). Hidden active components become visible and are flagged. Components must use the default configuration; missing or ambiguous files, cycles, mirrors, scale changes, virtual parts, flexible components, and unreadable Features indexes stop import.

The reader scans plain and compressed `__ZLB` streams (`Config-N`, feature indexes, `ResolvedFeatures`) and refuses assembly solids, non-empty `Config-N-FeatureBodies` streams, detected cuts or welds, and unknown feature classes. When neither the active `ResolvedFeatures` archive nor a populated `KeyWords` index can confirm the absence of assembly cuts, the report logs `solidworks_assembly_features_unchecked`.

`solidworks_history` lists feature names, displayed dimensions, and equation text (subject to the total byte limit). No feature replay, mates, materials, or annotations transfer. Supported saved partition schemas are `SCH_1300000_13006` and embedded `*_32001_13006`; newer schemas (such as 36001 and 37102) are refused. Offline checks used generated parts, a CC0 blind-cut part, and synthetic assemblies without running native SOLIDWORKS.

## Report a bug

If a conversion or native CAD open fails, file a public report with the [bug report form](https://github.com/praveenperera/feruscad/issues/new?template=bug_report.yml). Include steps to reproduce, the exact error, your OS and FerusCAD version (or browser), the CAD app and version, and the source and target formats.

Diagnostic logs are optional, but a short redacted excerpt around the failure time speeds up fixes:

- **Web converter:** click **Download report.json** in the Conversion plan panel and paste the relevant error or transfer entries.
- **CLI:** paste the command and its stderr/stdout output, or re-run with `--json`.
- **Autodesk Fusion:** open the latest `AppLogFile*.log` (macOS: `~/Library/Application Support/Autodesk/Autodesk Fusion 360/<account-id>/logs/`; Windows: `%LOCALAPPDATA%\Autodesk\Autodesk Fusion 360\<account-id>\logs\`; or **Help (?) → Support and Diagnostics → Diagnostic Log Files → Open File Location**) and paste only the lines around the failure time (such as `SMIRestore` or `ASM error` entries). Do not upload the full diagnostic ZIP bundle.

Issues are public: redact private paths, usernames, account IDs, secrets, and designs you do not want published.

## Run the converter locally

To serve a local copy of the web converter, install the WebAssembly target (`rustup target add wasm32-unknown-unknown`) and run `site/build-convert.sh` from the repository root, then serve `site/` over HTTP. Generated `.wasm` modules are excluded from Git. See [site/README.md](../site/README.md).
