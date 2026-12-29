# Roadmap

What FerusCAD can do now and what we plan to check next. The order can change.

## Top architectural requirement — Complete Shared IR

The shared parametric representation (`feruscad_files::parametric`) must keep everything a
`.fcad` model or the Rust SDK can produce. This includes multi-body geometry, construction
steps, parameters, equations, constraints, assemblies, requirements and manufacturing intent
where the author specified it. Keep genuine fixed imports fixed. Opaque records, source-only
replay and replacing editable features with fixed solids never count as complete.

Measure progress with three separate tests.

1. **Shared IR fidelity.** Capture the design, edit a parameter, invalidate old checks and replay
   the construction. Compare geometry before and after the edit with independent model runs.
2. **Format adapter limits.** Report what each FCStd, IPT, SLDPRT, F3D and neutral format
   reader and writer can keep.
3. **Native CAD validation.** Open, edit, rebuild, save and reopen the file in the target
   application. Record this result separately from offline checks.

## Current MVP focus

Complete Shared IR stays the long-term architectural goal, delivered incrementally without
blocking early user feedback on 100% operation coverage. Immediate priorities focus on:

1. **Core product polish and reliable common conversions** across STEP, STL, 3MF, GLB, FCStd,
   IPT, SLDPRT, F3D and the browser converter.
2. **Shared IR and editable paths with explicit checked fallback**, guided by the 94-model
   regression harness and operation exhaustiveness gates so new features cannot silently lose
   intent.
3. **Easy installation and agent onboarding** (`v0.3.0` prebuilt releases, `feruscad guide`,
   curated runnable examples and clear CLI error messages). Each functional example includes
   a short note naming a recommended filament and why, the print orientation per part,
   material constraints and physical testing status (for example, distinguishing seated
   clearance on the snap enclosure from flex during insertion, removal and repeated use,
   noting PETG as a candidate with neither PLA nor PETG physically verified yet).
4. **Real-world evidence**: printed designs and at least one verified native editable CAD
   round trip.
5. **Measured performance**: finish in-flight baseline work, then run one lightweight profiling
   pass on representative workflows after core/exchange/IR MVP changes settle, taking only
   obvious low-effort wins with verified output equivalence. Deeper performance tuning and
   broader mechanism, optimization, native-slicer and strength work follow after MVP feedback.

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
  - **[CAD export from source](command.md#the-finished-object-for-other-programs).** The current
    source tree can export supported editable features to FreeCAD (FCStd), Inventor (IPT),
    SOLIDWORKS (SLDPRT) and Fusion (F3D). Select one part for the last three. Strict export
    stops if the writer cannot keep the shape editable. The default permits fixed geometry
    and reports the loss.
  - **[Command-line conversion](command.md#inspect-and-convert-cad-files)** in the source tree and
    the [local browser converter](https://feruscad.com/convert/) share format adapters. They
    read supported solids from Fusion, Inventor, SOLIDWORKS, FreeCAD, STEP, IGES and Parasolid
    text and binary files. Output options depend on the input. Conversion to FreeCAD or
    Inventor produces fixed solids. Browser conversion keeps files on your device.
  - **3MF** export and import: multi-plate layouts (`<design>.3mf`, `plate-N.3mf`, `assembly.3mf`,
    per-part files), assemblies, colors/materials, and preserved OrcaSlicer settings.
  - **STL** export and import: per-part print and assembled meshes.
  - **STEP AP214** (`AUTOMOTIVE_DESIGN`, the default) and **STEP AP242**
    (`AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF`, with
    [`--step-schema ap242`](command.md#the-finished-object-for-other-programs)) export and import: closed
    `MANIFOLD_SOLID_BREP` solids with analytic and B-spline surfaces, assemblies, names, and colors.
  - **[FreeCAD `.FCStd`](freecad.md)** export includes constrained sketches, `PartDesign` and
    `Part` features, assemblies, names and colors. The report identifies fixed surfaces.
  - **GLB / glTF 2.0** export and import: web and AR previews with assembly hierarchy, part names,
    PBR colors, exact normals on analytic surfaces, and shared meshes for copies
    (`feruscad export --glb`, `write_glb`, `read_glb`).
  - **2D DXF and SVG** [export](command.md#flat-drawings-for-a-laser-cutter): outlines, sections and
    sketches in millimeters with exact lines, arcs, circles, ellipses and splines, and layers for
    parts, holes, folds and marks.
  - **2D and mesh imports:** DXF (`read_dxf`), SVG (`read_svg`), and OBJ (`read_obj` and
    `write_obj`). The converter can also write OBJ meshes.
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

- **Material, orientation, flex and fit guidance.** Plan automatic guidance covering
  recommended filament and why, print orientation per part, material constraints, required
  deflection during insertion, removal and repeated use, and a small fit test before printing
  a full part. Keep seated clearance distinct from engagement flex (for example, on the snap
  enclosure PETG is a candidate for repeated flex while neither PLA nor PETG is physically
  verified yet). Motion and insertion/removal path checks stay with assembly and mechanism
  verification below; calibrated breakage and fatigue predictions stay under comprehensive
  mechanical strength analysis rather than expanding the MVP into a strength solver.
- **Print results and fit coupons.** Extend coupon calibration with full print-outcome logs
  (model revision, printer, filament, settings, measurements and failures) verified on real prints.
- **A full cycle.** Give mechanisms reusable checks for retention, timing, alignment, travel
  and loss of power. Test the checks by removing a retaining ring, mistiming a shutter,
  shortening a shaft flat or blocking travel.
- **Assembly steps and automatic assembly guides.** Keep track of what is in place and what is
  under compression after each step. Check insertion, tool access, fastening and removal, and
  play back the checked steps. Generate optional native assembly guides directly from shared
  design and assembly data—including illustrated step-by-step instructions, labeled exploded
  diagrams, sized hardware with quantities and a shopping list, required tools, print
  orientations and downloadable PDF output. Guides refresh automatically whenever dimensions
  change, clearly distinguish author-supplied facts from inferred details, and flag missing
  information instead of guessing. First acceptance example: the adjustable phone stand
  (width-dependent M6 bolt length, two outer flat washers, two 0.5 mm friction washers, M6
  locknut and exact stack order). Linked with hardware and finishing below.
- **Production toolpaths.** Read the G-code that will go to the printer. Identify the feature
  and layer where a bore closes, a tooth disappears, a gap fuses, a wall has too few lines
  or a support gets trapped.
- **Loads through the mechanism.** Trace forces through the parts, hardware and mounts at
  start, during travel, in reverse, at stall and while holding a load. Make strength checks
  available in `.fcad` and say which measurements are missing.
- **Hardware and finishing.** Link each purchased part to the source of its dimensions,
  allowed substitutes, required tools, the bill of materials (feeding the native automatic
  assembly guides above) and any drilling, tapping or other finishing steps.

Use four assemblies to measure progress. Check that a **screw-lid bin** closes, a **loaded motor
bracket** holds its load, a **filter wheel** aligns each filter and a **powered shade drive** travels
and holds position. For each assembly, record first-print success, assembly success and operation
separately. Count reprints, hardware changes, false passes and untested cases separately too.

## Next

- **Public custom drawer organizer (`feruscad.com/tools/organizer/`).** A focused public tool for
  attracting first-time users, built from the existing drawer organizer example. Users enter
  usable drawer dimensions, object dimensions, quantities and clearance; the tool generates
  unequal compartments sized for those objects, shows a live preview, explains fit failures
  clearly, checks print constraints and offers matching `.3mf` and editable `.fcad`
  downloads. Keep first use simple and copy practical. Defer Gridfinity compatibility claims
  until physical fit tests. Scheduled after active Shared IR work so Shared IR stays the
  primary engineering focus.
- **Frames.** A point belongs to the frame of its part or its assembly, and points of two frames cannot be mixed without a transform between them. Units
  cannot catch that mistake

## CAD and exchange formats

The first priority is to keep authored designs editable across both ways of making a part.
Next, recover editable construction where imported files contain enough evidence. Report
inferred constraints and unresolved references. Use the same adapters for the CLI and browser.

### Highest

- **Complete Shared IR.** Extend edit and replay coverage to more stock and Boolean tools,
  transformed sketches, patterns, checks and manufacturing settings. Capture now expands
  pure helper calls and fixed loops with up to 2,048 iterations in total. The values in a
  fixed list can still depend on inputs. An input that changes the number of steps or
  selects a branch needs a live pattern or condition in the IR. Rigid moves, signed
  extrusions, rounded rectangles and print orientation keep their parameter formulas.
  A through drill still cuts the whole stock if an edit reverses an extrusion. A blind
  drill checks that it enters the stock. Box and cylinder heights must stay positive.
  Track each format's losses separately.

### Very high

- **Native checks.** Test edits in FreeCAD, Inventor, SOLIDWORKS and Fusion. Check Parasolid
  text and binary output with a licensed reader.

### Medium

- **OBJ** material libraries (`.mtl`).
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
- **Names of faces where a wall vanishes.** When a wall thinner than 0.00002 mm disappears between two flush faces, a triangle can cover both
  and have the name of only one, up to a few millimeters away from it. The shape is correct. The fix is to draw the old border into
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

How a function should declare what it can access. Four kinds seem sufficient: pure functions that only compute, reads of files and of the printer
that are recorded with the design, checks, and the export. Models are pure apart from their named files and the printer today, so this
is only worth the cost if models are to call checks or tools themselves.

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
