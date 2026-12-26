# Roadmap of the language

What the [language](language.md) may get after the first release. The order of future work can change.

## Available

- **[Motion certificates](motion-certificates.md).** Replay slide and turn clearance, including
  interleaved parts with convex prism covers. The SDK and JSON interface also support chained
  segments and contact at a fixed pose.
- **Bounded design optimization.** [`feruscad optimize`](command.md#optimize-a-design) searches explicit
  input ranges and print orientations with strict design verification, recorded uncertainty and
  explicit stopping reasons. The SDK accepts a slicer hook. CLI integration with user slicer
  profiles is part of headless slicer integration below.
- **[Tests inside a model](language.md#tests-inside-a-model).** Run named sizes and check volumes,
  places, gaps and refusals with `feruscad test`.
- **[Kinds of evidence](command.md#what-a-check-answers).** Reports name the kind of evidence for
  each answer, and the Rust SDK can require a proof or minimum evidence level.
- **Core print and CAD exchange (shipped today).**
  - **3MF** export and import: multi-plate layouts (`<design>.3mf`, `plate-N.3mf`, `assembly.3mf`,
    per-part files), assemblies, colors/materials, and preserved OrcaSlicer settings.
  - **STL** export and import: per-part print and assembled meshes.
  - **STEP AP214** (`AUTOMOTIVE_DESIGN`) export and import: closed `MANIFOLD_SOLID_BREP` solids
    with analytic and B-spline surfaces, assemblies, names, and colors.
  - **2D and mesh imports:** DXF (`read_dxf`), SVG (`read_svg`), GLB (`read_glb`), and OBJ
    (`read_obj` and library `write_obj`).

- **Size and volume limits.** [`check --all-sizes`](command.md#all-sizes-at-once) proves supported
  limits on modeled dimensions, facet volume, printer fit and box separation across continuous inputs.
  It lists unresolved conditions and the inputs of concrete failures.

## Next

- **Rigid assembly groups.** Subassemblies that bind attached pins, screws, brackets and moving components together so transforms, motion
  checks, insertion checks and tests move the whole group as one unit
- **Headless slicer integration.** Starting with OrcaSlicer and the user's printer, filament and process profiles, returning structured estimates
  of filament mass, cost, print time and support use, along with slicer warnings and the profile details used
- **Geometry certificates for stationary checks.** An opt-in mode that produces an independently checkable certificate for supported clearance
  and contact claims, returning an explicit unsupported result outside that set so standard checks stay fast
- **Frames.** A point belongs to the frame of its part or its assembly, and points of two frames do not mix without a move between them. That is
  the mistake that units cannot find

## CAD and exchange formats

Current coverage is listed under **Available** above (3MF plates/assemblies/materials, STL, STEP
AP214, and DXF/SVG/GLB/OBJ readers plus library OBJ writing). Planned export and interoperability
work is prioritized below:

### Essential

- **STEP AP242.** Emit `AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF` alongside existing AP214
  output, preserving valid closed solid B-Reps, smooth analytic and NURBS surfaces, assemblies,
  names, and colors, verified with independent CAD readers and direct-edit tests.

### Very high

- **Parasolid XT (`.x_t` text and `.x_b` binary).** Shared B-Rep geometry conversion targeting
  text `.x_t` first and binary `.x_b` second (subject to format, clean-room licensing, and real
  Parasolid kernel import/edit validation).
- **DXF export.** Accurate 2D profiles, sketches, sections, and projections for laser/CNC cutting
  with exact lines, arcs, circles, splines, explicit units, and layers (complementing existing
  `read_dxf`).

### High

- **SVG export.** True-scale millimeter 2D drawings, profiles, sections, and cutting paths
  (complementing existing `read_svg`).
- **GLB / glTF 2.0 export.** Standards-compliant web and AR previews preserving assembly hierarchy,
  part names, PBR colors/materials, and normals (complementing existing `read_glb`).
- **Native FreeCAD `.FCStd` export.** Editable parametric FreeCAD documents with `Sketcher`
  sketches, geometric/dimensional constraints, and `PartDesign` / `Part` features and assemblies
  where supported, with explicit B-Rep fallback where unsupported.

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
- **Geometry proofs over input ranges.** [`check --all-sizes`](command.md#all-sizes-at-once) checks finite products, bounds supported
  dimensions and samples continuous geometry. Bounds for fillets and sweeps remain open.
- **Names of faces where a wall vanishes.** When a wall thinner than 0.00002 mm goes away between two flush faces, a triangle can cover both
  and have the name of only one, up to some millimeters away from it. The shape is right. The old border would have to be drawn into
  the face when it is filled again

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
