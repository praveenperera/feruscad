# Roadmap

What FerusCAD can do now and what we plan to check next. The order can change.

## Available

- **[Installation](install.md).** Version 0.2.0 is on [GitHub](https://github.com/praveenperera/feruscad/releases/tag/v0.2.0),
  [crates.io](https://crates.io/crates/feruscad-cli) and [npm](https://www.npmjs.com/package/feruscad).
  The one-line Bash installer and `cargo binstall feruscad-cli` install a prebuilt program.
- **[Rigid groups](assemblies.md).** A bracket, its screws and its pin can move as one through
  placement, mating and motion checks.
- **[Stationary certificates](certificates.md).** Request a separate proof of clearance,
  contact or absence of overlap. `feruscad-check` can replay it against the exported meshes.
  The report lists unsupported claims.
- **[Motion certificates](motion-certificates.md).** Replay slide and turn clearance, including
  interleaved parts with convex prism covers. The SDK and JSON interface also support chained
  segments and contact at a fixed pose.
- **Bounded design optimization.** [`feruscad optimize`](command.md#optimize-a-design) searches explicit
  input ranges and print orientations with strict design verification, recorded uncertainty and
  explicit stopping reasons. The SDK accepts a slicer hook. CLI integration with user slicer
  profiles is part of headless slicer integration below.
- **[Tests inside a model](language.md#tests-inside-a-model).** Run named sizes and check volumes,
  places, gaps and refusals with `feruscad test`. `feruscad ready` runs them before it writes files.
- **[Kinds of evidence](command.md#what-a-check-answers).** Reports name the kind of evidence for
  each answer, and the Rust SDK can require a proof or minimum evidence level.
- **Print and CAD exchange.**
  - **3MF** export and import: multi-plate layouts (`<design>.3mf`, `plate-N.3mf`, `assembly.3mf`,
    per-part files), assemblies, colors/materials, and preserved OrcaSlicer settings.
  - **STL** export and import: per-part print and assembled meshes.
  - **STEP AP214** (`AUTOMOTIVE_DESIGN`, the default) and **STEP AP242**
    (`AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF`, with
    [`--step-schema ap242`](command.md#the-finished-object-for-other-programs)) export and import: closed
    `MANIFOLD_SOLID_BREP` solids with analytic and B-spline surfaces, assemblies, names, and colors.
  - **[FreeCAD `.FCStd`](freecad.md)** export: `Sketcher` sketches with constraints, `PartDesign` and
    `Part` features, assemblies, names and colors. Steps without a feature in FreeCAD come as fixed
    surfaces, and the report names them.
  - **GLB / glTF 2.0** export and import: web and AR previews with assembly hierarchy, part names,
    PBR colors, exact normals on analytic surfaces, and shared meshes for copies
    (`feruscad export --glb`, `write_glb`, `read_glb`).
  - **2D DXF and SVG** [export](command.md#flat-drawings-for-a-laser-cutter): outlines, sections and
    sketches in millimeters with exact lines, arcs, circles, ellipses and splines, and layers for
    parts, holes, folds and marks.
  - **2D and mesh imports:** DXF (`read_dxf`), SVG (`read_svg`), and OBJ (`read_obj` and
    library `write_obj`).
- **Size and volume limits.** [`check --all-sizes`](command.md#all-sizes-at-once) proves supported
  limits on modeled dimensions, facet volume, printer fit and box separation across continuous inputs.
  It lists unresolved conditions and the inputs of concrete failures.
- **[Checks of sliced toolpaths](toolpath-check.md).** [`feruscad check-toolpath`](command.md#check-sliced-toolpaths)
  and `feruscad-files` read OrcaSlicer G-code and find closed bores, missing walls, fused objects and trapped support.

- **Headless slicer integration.** [`feruscad slice`](command.md#slice-a-verified-design) and
  `optimize` run local OrcaSlicer with user printer, filament and process profiles. Estimates
  include filament use, cost when known, print time, supports, warnings and profile digests.
- **Fit coupons and print calibration.** Generate hole, peg-and-hole, and slot test gauges, record
  measured print outcomes, and calibrate printer bias and variation with leave-one-out checks.

## From the first print to a working part

- **Print results and fit coupons.** Extend coupon calibration with full print-outcome logs
  (model revision, printer, filament, settings, measurements and failures) verified on real prints.
- **A full cycle.** Give mechanisms reusable checks for retention, timing, alignment, travel
  and loss of power. Test the checks by removing a retaining ring, mistiming a shutter,
  shortening a shaft flat or blocking travel.
- **Assembly steps.** Keep track of what is in place and what is under compression after each
  step. Check insertion, tool access, fastening and removal. Generate instructions and play
  back the checked steps.
- **Production toolpaths.** Read the G-code that will go to the printer. Identify the feature
  and layer where a bore closes, a tooth disappears, a gap fuses, a wall has too few lines
  or a support gets trapped.
- **Loads through the mechanism.** Trace forces through the parts, hardware and mounts at
  start, during travel, in reverse, at stall and while holding a load. Make strength checks
  available in `.fcad` and say which measurements are missing.
- **Hardware and finishing.** Link each purchased part to the source of its dimensions,
  allowed substitutes, the bill of materials and any drilling, tapping or other finishing steps.

Use four assemblies to measure progress. Check that a **screw-lid bin** closes, a **loaded motor
bracket** holds its load, a **filter wheel** aligns each filter and a **powered shade drive** travels
and holds position. For each assembly, record first-print success, assembly success and operation
separately. Count reprints, hardware changes, false passes and untested cases separately too.

## Next

- **Frames.** A point belongs to the frame of its part or its assembly, and points of two frames do not mix without a move between them. That is
  the mistake that units cannot find

## CAD and exchange formats

Judge each export by what a person can change after import. Record which dimensions, features
and assembly relations remain editable and which are lost. Defer more native writers for
commercial CAD systems until we can open, edit and rebuild the files in the vendor's application.

Current coverage is listed under **Available** above (3MF plates/assemblies/materials, STL, STEP
AP214 and AP242, FreeCAD, GLB, DXF/SVG export, and DXF/SVG/OBJ readers plus library OBJ writing).
Planned export and interoperability work is prioritized ahead of mechanical strength analysis:

### Highest

- **Shared CAD intermediate representation, CLI format conversion, and local browser converter
  (`feruscad.com/convert`).** One shared CAD IR backing both `feruscad` CLI conversion and a local
  WebAssembly converter at `feruscad.com/convert` (all files stay in the browser), preserving
  design intent and explicitly disclosing what is kept, inferred, approximated, or lost.

### Very high

- **Parasolid XT (`.x_t` text and `.x_b` binary).** Shared B-Rep geometry conversion targeting
  text `.x_t` first and binary `.x_b` second (subject to format, clean-room licensing, and real
  Parasolid kernel import/edit validation).

### Medium

- **IGES** surface/solid exchange.
- **OBJ** CLI and `.mtl` material export polish (building on existing `write_obj`).
- **USD / USDZ** scene and AR exchange.
- **OpenCASCADE BREP** (`.brep`) direct B-Rep exchange.
- **URDF** robotics assembly and joint export.

### Later

- **ACIS SAT / SAB** solid exchange.

## FerusCAD project bundle

- **Single self-contained project bundle.** Package parametric `.fcad` source, exported geometry,
  filament and material specs, strength calculations, dimensional requirements and verification
  results, assembly and motion constraints, and the interactive viewer into one archive that
  supports editing, regeneration, and rechecking end to end.

## Later

- **Broader motion proofs.** Extend the language to describe sequential tracks and investigate
  simultaneous compound drives, more general solid decompositions and sustained contact.
- **More geometry bounds.** Extend range proofs to fillets and sweeps. Keep sampled results
  separate from proofs.
- **Names of faces where a wall vanishes.** When a wall thinner than 0.00002 mm goes away between two flush faces, a triangle can cover both
  and have the name of only one, up to some millimeters away from it. The shape is right. The old border would have to be drawn into
  the face when it is filled again
- **Headless, embeddable native Rust slicer (tentatively just above comprehensive mechanical
  strength analysis).** Keep the existing OrcaSlicer integration as a reference while exploring
  a native Rust slicer for CLI and browser slicing, design-aware optimization, and toolpath
  checks. Produce editable `.3mf` alongside pre-sliced `.gcode.3mf` for validated printer,
  nozzle, and filament profiles with OrcaSlicer and Bambu Studio preview and handoff
  compatibility. Require physical print tests before ready-to-print claims, and invalidate
  toolpath-specific checks whenever a design is re-sliced.
- **Comprehensive mechanical strength analysis.** Deferred behind CAD interoperability and the
  native slicer above; keep uncalibrated strength claims out until validated against physical
  tests.

## To decide first

How to show in a function what it may touch. Four kinds seem enough: pure functions that only compute, reads of files and of the printer
that are recorded with the design, checks, and the export. Models are pure apart from their named files and the printer today, so this
is worth its price only if models are to call checks or tools by themselves.

## What we will not add

- **Hard caps on part count, mass or complexity scores.** Real assemblies vary widely; FerusCAD surfaces part counts, sizes, volumes and diffs
  since the last export so the designer can judge against the budget without forcing unrelated parts into unprintable blobs
- **Mandatory planning wizards or approval gates.** Simple parts stay one-shot; extra layout steps apply only to moving or open-ended
  mechanisms through guidance, never by blocking the CLI
- **Built-in AI reviewers or arbitrary JavaScript plugins in `viewer.html`.** The viewer stays declarative and driven by model data (axes,
  ghost/x-ray, sections and motion tracks), not embedded user scripts
- **Weaker overlap, clearance or export-order checks.** Real clash refusals catch real physical interference; false noise from non-printed
  hardware is solved by [reference parts](reference-parts.md), not by loosening geometric checks
- **Uncalibrated strength promises.** Strength checks stay honest about what the evidence covers and report `NotClear` rather than handing out
  synthetic passes
