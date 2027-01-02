# Design

One geometry engine, one typed SDK on top of it, and two ways to write a part: a Rust program, or a model in the
FerusCAD language that runs without a compiler. Both call the same SDK. An
older engine is the reference that results are compared with, and its kept results are in `reference/`.

## Top architectural requirement — Complete Shared IR

The shared parametric intermediate representation (IR) in `feruscad_files::parametric` must represent
everything FerusCAD can make from a `.fcad` model or the Rust SDK. Keep each named body, its geometry
and construction, parameters and equations, sketch constraints, assembly relationships, requirements
and any manufacturing intent the author supplied. Genuine fixed imports must stay explicitly fixed.
Opaque records, replay that needs the original source, and fixed solids substituted for editable
features never count as complete.

Each body has one of two forms. A `PlannedBody` is a chain of sketch features, which format writers
can keep editable. Everything else is a `SolidRecipe`: a first `PlannedSolid` and named
`PlannedSolidEdit` steps. A `PlannedSolid` can hold other solids, and its `Stock` holds a chain of
sketch features. Text, drawing files and outlines are a `PlannedDrawing` in every operation and
check, so an edit of a text reaches letters on a curved face and the nozzle check of the same
letters. Each operation lists its fields once, and that list gives the check, the formulas, the
archive form and the values for a rebuild.

Check three questions separately.

1. **Shared IR fidelity.** Can we capture the authored dependencies, change a driver, invalidate old
   check results and rebuild from typed data alone? Compare the original and edited geometry with
   independent evaluations of the same design. Repeat the checks after the edit.
2. **Format adapter limits.** Which dependencies can each FCStd, IPT, SLDPRT, F3D or neutral format
   adapter write and recover? Report each loss at the boundary where it occurs.
3. **Native CAD validation.** Can the target application open, edit, rebuild, save and reopen the
   same design with the expected results? Offline readback cannot answer this question.

### Shared IR regression tests

Run `cargo test --locked -p feruscad-lang --test ir_completeness` and
`cargo test --locked -p feruscad --test ir_completeness`. Run the companion suite with
`cargo test --locked -p feruscad-lang --test parametric` for additional lowering and replay
cases. Classify each new language signature, including overloads and sketch operations.
Each captured signature must identify an edit and
replay fixture. Trace the returned design to the checked calls that built it. Keep a rank and a
reason for signatures without unique fixture evidence. Explain why each pure or metadata
entry cannot lose intent. Edit the dimensions independently and compare the planned sketch
rules, including their references and formulas, before and after each edit. Test every optional
`part` argument from the live registry. A working argument combination does not prove all
optional arguments survive. Open gaps include extra arguments to pad construction, assembly
names, file imports and print settings other than rigid print orientation.

The SDK gate matches all 102 solid `OperationKind` values. SDK replay alone does not establish
a shared IR path. It also matches mate geometry, pairs and rules, fit classes, gaps, sides,
part roles, supports, brims, relief, walls, infill and material families. It checks the fields of `Intent`,
`BodyIntent`, `RestOptions` and `Color`. For private and non-exhaustive types the test compares
declarations. These cover seats and mates, requirement kinds and part rules, check subjects and
questions, fit rules and sides, part construction and placement options, printing and reference
stock, filament fields and input kinds. The gate covers rigid group members, the recursive
assembly tree, seams, pin and dovetail options, split joints, joint pairs and travel, lean,
extra parts, holds, bends, hinge pins, nut shapes and insertion choices. It checks face and
triangle paint assignments, colors, tag notes and the main filament.

This inventory covers the named types and their immediate fields. It does not follow all
payloads recursively. Open areas include methods that reuse existing kinds, nested motion
and hardware parameters, joint swing and the dimensions and options of individual hinges,
slides, latches, pockets and snaps, printer calibration fields, slicer internals and the
internal geometry, solver and paint algorithms.

The [baseline](crates/lang/tests/ir_completeness/baseline.md) covers 94 paths under `examples/`,
`models/` and `site/demos/`. Evaluate each file with its own assets. Count all 191 selectable
parts, including references, separately from the 94 whole designs. Of 16 files under `examples/`,
14 are byte-identical to files under `models/`. This gives 80 distinct file contents and 169
distinct pairs of file contents and part name. The project fixture
`crates/project/tests/fixtures/plate.fcad` is an additional edit control. A partial result has
a plan and reported omissions. Partial captures verify default-size geometry equivalence of
every retained part (bounds, volume, centroid and symmetric difference) and check retained
placement unless a reported placement loss applies to that part or a reported mate loss applies
to the model; full parameter edit and replay checks run on complete captures and fixtures.
Complete plans must preserve placement through edits. The assembly fixture checks mate
references, distance and degrees of freedom before and after an edit. A failed capture has no
valid plan.

Set `FERUSCAD_IR_REPORT_OUT` to an absolute JSON file path for the language test. It also writes
a Markdown file with the same stem before comparing results. Review changes by path, part,
error, intent kind, outcome, line and source excerpt. JSON byte offsets are null when the same
excerpt occurs on one line more than once and the location is ambiguous. Replace the baseline
only after checking the difference. When a gap closes, replace its expected loss with a test
of an edit, replay, geometry and check invalidation.

## Crates

| Crate | Holds | May use |
| --- | --- | --- |
| `trig` | sines, roots and powers of plain numbers, with the same bits on every machine | nothing here |
| `units` | quantities, dimensions, the table of units | `trig` |
| `kernel` | solids, drawings, Booleans, rounds, text outlines, measuring. Plain `f64` in mm and degrees | `trig` |
| `files` | readers and writers for the files of other programs, and the history of parts that they share. Plain `f64` in mm, and quantities in equations | `kernel`, `units` |
| `exchange` | portable file inspection, selection, conversion and readback reports | `kernel`, `files` |
| `feruscad` (SDK) | typed geometry, sizes, printers and fits, designs, requirements, verification, files, pictures of a design | `units`, `kernel`, `files`, `check`, `view` |
| `check` | reads finished files and judges them against facts | nothing here, on purpose |
| `view` | pictures of parts as PNG files, the self-contained offline HTML 3D viewer, and the program that builds both | `kernel`, `files` |
| `compare` | compares the exports of two engines, and exports with frozen results of the reference | `check`, `trig` |
| `lang` | syntax, types, evaluator, diagnostics | `units`, `feruscad` |
| `cli` | the `feruscad` command, with the presets of printers and the demo | all |
| `models` | five of the models in `models/` as Rust programs, to compare both ways | `feruscad` |
| `stress` | random parts that are judged against exact surfaces, and digests to compare two engines | `kernel`, `files`, `check`, and `feruscad` in tests |
| `release` | the papers of a release: licences, notices, version | nothing here |

`check` shares no code with `kernel`, so a fault in one does not hide in the other. The SDK holds geometric
requirements and their verdicts so Rust models can use the same checks. The language checks expressions
and can bound scalar and geometric conditions over declared input ranges.

## Quantities

- Values are stored as `f64` in one consistent system: mm, tonne, second, newton, degree, kelvin. So force over
  area is MPa without a factor, and a right angle is exactly 90
- `Dimension` has whole exponents of length, mass, time, temperature and **angle**. Angle is a dimension of its own.
  It turns into a plain number only by name, as in `angle.radians()`
- Rust has a type for each dimension that the SDK takes: `Length`, `Area`, `Volume`, `Angle`, `Mass`, `Force`,
  `Pressure`, `Density`, `Time`, `Torque`. Operators exist only where the result has a type. `Quantity { value,
  dimension }` is the form for the language, with checked conversion to and from each type
- One table of units serves literals, parsing and printing in both
- `Positive<Q>` and `Clearance` can only be made from a finite value above zero. Contact, clearance and press fit are
  separate calls, so a gap of zero is an error and never a kind of clearance
- What two parts have in common is a type with a state for "could not be computed", which is `not_clear` in every check
  and never contact. Only shared material can be asked for its depth, and that is told together with a proof that no
  place is deeper than the limit. A search that ends early gives no depth

## Geometry

- `Path` (open) → `Loop` (closed, does not cross itself) → `Drawing` (outlines with holes) → `Solid` (closed, sound).
  Each step can fail, and a value of a later kind has passed it. There is no way to extrude an open path
- All operations take references and return `Result<_, Fault>`. No operation returns a damaged solid: refusing is
  right, guessing is not
- Measurements (`bounds`, `area`, `volume`, `gap`) return numbers at once, so that later sizes can depend on them.
  A measurement that cannot be decided is an error or an `Unclear`, and never a number
- Faces keep their identity and exact surface through operations. Names of faces survive changed sizes, or say why not
- `Solid::section` and `Solid::shadow` follow the facets. `exact_section` and `exact_shadow` give the circles, ellipses and straight
  lines of the surfaces behind those facets, and count what stays short lines. Only the edge between two flat faces keeps the corners
  of the facets without a count, as it goes through them. If the true curves of an outline do not close, or enclose another
  area than the facets, the facets stay
- `files::Blueprint` is what both the DXF and the SVG writer take. It decides once what is a circle, an ellipse, a closed outline or
  an open path, so the two files never disagree. The holes of a layer are on one whose name ends in `--holes`, and no other name may end like that
- Long work looks at a `Budget` (time, triangles, a flag to stop) and fails with `Fault` code `budget`. The caller sets it
  with `Budget::run(|| ..)`, and the language always does
- Long runs that need nothing from each other go on several threads: the checks of each part and each pair of parts, the pieces of
  a split part, the halves of a long join, packing files, and the bodies of a STEP file, four at a time. Only `in_parallel` of the kernel does that. It takes the budget along
  and keeps the order of the answers, so any number of threads gives the same bytes. A thread that waits for the others puts its
  own budget aside, since it can take on work of another caller meanwhile

On wasm32 the kernel runs these steps in order on one thread. Triangle and stop
limits still apply. The host enforces elapsed time. The exchange session takes
named byte slices, binds selections to one decoded input and checks the output
before returning it. The CLI owns paths and publication. A conversion report
never confers a design verification verdict.

The converter worker starts with open formats and SOLIDWORKS. The second
`feruscad-wasm` build enables `cadmpeg` for Inventor and Fusion. The worker
loads it once for those inputs, including unrecognized compound files and ZIP
archives, or when a user selects IPT output. For a change to IPT it reopens
the same bytes with the same units, maps the page handle to the new session
and submits the original selection and repair policy. The page and its reports
list the targets available across both modules. Each module's own `init` lists
only its compiled exchange adapters.

### Geometry during file conversion

`Solid::into_painted` takes ownership of the geometry and an optional base color,
so plain STEP solids move straight into their paint without copying triangles.
The GLB and 3MF scene readers share the local mesh and colors of repeated parts.
Each placement still counts against the placed triangle limit (`Limits.triangles`)
and has its own transform and reach check; `Limits.encoded_triangles` separately
caps the triangles written into the output (counting each shared shape once for
GLB, 3MF, STEP and IPT, and every placed copy for STL and OBJ).
The world-space readers return a separate mesh for each placement.

For bounded output and readback checks, `feruscad-exchange` uses the streaming
interfaces from `feruscad-files`: `StlWriter` encodes one checked `FileMesh` at a
time into binary STL, `read_stl_bounds` verifies the header and each facet run
against the expected placement bounds without assembling an indexed mesh, and
`read_glb_placements` checks each placed mesh's name, triangle count and bounds
without retaining triangle arrays. These checks do not establish that a mesh is
closed. WASM callers can also pass `"preview": "none"` on convert requests to skip
building a separate preview copy while keeping the checked output unchanged.

### What the SDK offers to a model

Rust models and the language call the same functions. The language takes its types from them.

- Every value is cheap to clone, and functions take references. Nothing is changed in place: `cut`, `line` or `moved` return a
  new value
- `Path` starts at a point and grows by `line`, `arc` and `close`. `close` is where a loop that crosses itself is refused, so
  a `Loop` becomes a `Drawing` without a failure
- `Part`, `Body`, `Seam`, a fit between two parts and a requirement are values. A `Design` is made from lists of them in one
  call, which checks that names are unique and that every fit and requirement names a part of this design
- A clearance of a number and one of a `Fit` class are both above zero, and the printer turns a class into a gap.
  `PartFit::of_class` takes any class, also a press fit, for a model whose fit is an input
- A gap is larger than what its measure may be off, so parts that touch never pass as a clearance. A length is refused
  where the fit is made, and a class by `Design::new`, which knows the printer
- The closest place cannot tell whether a lid sits in the middle, so `PartFit::on_sides` also asks for the way to each side.
  It is a proof like that of `play_along`, and a side that nothing is proven about does not pass
- A clearance with play is proven by one bound for all places: the gap as modeled, less the most that a `PlayEnvelope` moves any
  point. Extreme poses are only looked at where that is not enough. They can show that a gap does not hold, and `PlayEvidence`
  says `Sampled` where they do not, which never passes. A motion takes each pose as a `kernel::Motion` of its own
- `PartFit::press_by` takes an overlap that no printer changes. It is larger than what it may be off by, or parts that only
  touch would pass as pressed, and an overlap whose depth is not known does not pass
- `PartFit::rests_on_with` takes `RestOptions`: the way that the weight pulls, and how far the part may still go that way
- A fit is between two sides, each an object that prints or one body of a part that prints in place. `Part::body_at` finds the
  body by a point in it, and `Design::new` looks again in its own part of that name. Only whole objects press
- A `PartItem` is an object that prints: a whole part, or a piece or loose pin of a split one by its number. Only the cut tells
  how many there are, so a number that is too large fails when the design is judged, and never passes
- A volume or a mass is that of the facets that print. The answer says so, as a round shape has a little more or less
- Files such as fonts come in as bytes that the caller has read. Their content is part of the digest

## Faults

`Fault { code, subject, reason, place, measured, required, hints }`. `code` is an enum with a stable text form, `place` a
point in the part, `measured` and `required` are quantities. A limit that was computed goes through `AtMost` or `AtLeast`
(`Fault::at_most`, `at_least`), which round it to the side that works, so what a text names is not refused when somebody types
it. Every hint is something the reader can do. The language adds the span in the source and the chain of calls. JSON output has
the same fields.

A model can `match` on a fault by its code and go on. A fault of the budget is no such value: it ends the run, so no model can
hide that a limit was reached.

## From sizes to a file

```text
Inputs (declared sizes with ranges) + Printer
        │ build: no files, no clock, no network, no randomness
        ▼
      Design (named parts, fits, movements, requirements)
        │ prepare, consumes the design
        ▼
     Prepared (the design with its pieces cut and laid on plates, not checked yet)
        │ verify, consumes the prepared design
        ▼
   Verified (the design, its report, a digest of name + inputs + printer + geometry + requirements)
        │ export
        ▼
   3MF, STL, parts.json, report.json with the digest
```

- `Design::verify` takes both steps at once. `Design::prepare` stops between them, and `Prepared::viewer` shows the design before
  its checks. `Prepared::verify` then checks that same build, and `Prepared` itself has no export
- Only `Verified` can be exported, and it cannot be changed. Changing a part starts from a new `Design`. So a report about
  an older shape cannot travel with a newer one
- `Verified` also holds which piece lies on which plate. OrcaSlicer knows a part by its place in the list, so `part-order.json`
  remembers every part that a folder ever had, and a `LayoutPolicy` says how an export goes on from there. `Preserve` keeps the plates and
  refuses another order. `RepackKeepingIdentity` packs all parts again and keeps the place of each one in the list, also where that is no
  longer the order of the design, which `is_repacked` notes. `Regenerate` starts anew. In a folder without files all three write the same
- `Design::prepare_only` selects parts for the slicer. The checks of the design still see all parts, and `Selection` only limits the plates and
  the files. Such an export knows nothing about the order of the design, so it writes the `part-order.json` of the folder as it was, with the settings
  of every part, or one without parts into a new folder. A later export of the whole design goes on from there and never from `parts.json`, which has
  only the selection. `omitted_parts` in `report.json` marks the folder, so `Design::files_in` gives `FilesIn::SomeOfThis`
- A project that somebody saved over `<design>.3mf` is only replaced by a repack. It reads the settings of single parts and bodies, writes
  them into the new project and keeps them in `part-order.json` for later exports. The saved file stays as `<design>-tuned-<hash>.3mf`,
  which is there before the new one takes its place. Names, filaments and what the slicer notes for itself are no settings. Each setting that the
  design has itself, such as `walls`, replaces the saved one of the part and of all of its bodies, as OrcaSlicer lets a body override its part.
  The known parts are those of the order and the printed ones of the design now, since a partial export adds none to the order. An order without
  parts is still one. Only a folder without any list of parts cannot tell whose settings they are, so there even a repack is refused
- `CombinedPlate` holds parts of several files and models. `read_threemf_parts` looks up every file, element, attribute and setting of a
  3MF file in the table `fate`, and refuses what has no entry there, so a new name has to go into the table first. It watches the same
  pass as `read_threemf` through a `Witness`, which has no say in what that one accepts. A filament is its slot. Its name and color may
  be unknown, and nothing looks for a filament by these
- A `BedMargin` is never below zero and always leaves room on the bed, which `Printer` checks for every bed and margin. Packing and the
  check of the bed share one `PrintArea`. An edge without a margin has none that a part or its brim could reach into
- The clearance bias of a material goes on top of each class of fit, and every body between two sides has a say in it, also one without a
  known material, which counts as zero. `Design::new` refuses a gap of which the bias leaves nothing
- `Verified` and `Refused` list every `PrintedPiece` with what its files ask of the slicer and its thinnest wall. That number comes
  from the exact search through all walls, measured on demand under an inner time limit so an early search yields `Walls::NotKnown`
  without refusing a verified design (while still honoring any outer budget's stop or shorter deadline without caching that stop)
- A part is printed or a reference, by `PartRole`. The setters refuse options about printing on a reference, so no check has to ask for
  them. The printed view of `PieceSet` supplies plates, print order, tips and print checks. The assembly view adds reference parts for
  overlaps, fits, certificates, `assembly.3mf`, STEP, FreeCAD and the viewer. Playback uses the scene indices of all pieces of each part.
  A design without a printed part is refused in `Design::new`
- Pressed and seated parts share material, which a checker of the files alone cannot tell from a mistake. The check of the fits hands on which
  pairs may overlap and how deep, and `parts.json` has them as `overlaps`. The checker measures the depth on its own and only takes the limit
- An `Input` keeps its kind and its unit (whole counts as exact JSON integers), and a file puts its path in `value` and its SHA-256
  and byte size under `file` in `report.json` (version 2). The digest still covers `"path sha256:..."` for files and ignores `is_default`
- `part-order.json` is new before any 3MF file is, and goes back after all of them, so it knows every part of a project of the whole design
  on disk also when the program is killed. It may then know a part that no project has. A fresh export that is cut off is followed
  only by another one
- All files are made before the first one is written. Files that somebody changed are never replaced without a copy, two exports never mix,
  and one that is stopped leaves each file whole, old or new. A loss of power is not covered. The same design gives the same bytes
- 3MF files, STL files and `parts.json` are those of the reference, entry by entry, with the same sine and cosine in both. The one
  difference in the list is what the reference does not know: `role` of each part, `part_counts`, and `overlaps` when parts press or sit in a seat.
  Only the compressed bytes of an archive differ, as another library packs them. With its own sine and cosine, the reference has
  points in turned parts that lie up to 0.00001 mm elsewhere
- `Design::look` draws a design that no check has judged, for `feruscad look`. It takes the finished places of the pieces, so a picture never
  waits for a verdict and never gives one
- How far parts move apart is computed in `view/src/explode.rs` alone. The viewer gets the ways as data, so a picture and `viewer.html` show the same
  parts in the same places. A cut takes away the half before the viewer in both, and names of views are the same in both
- `viewer.html` reads and updates the hash of its address. The parser and writer live in `view/src/viewer/state.js`, which Node tests.
  Unknown keys and values are left out so that an older viewer can open a newer link
- An export draws the design too and writes a self-contained offline `viewer.html`. Both come from the same solids as the files, and what pictures show as wrong is a note and
  no answer: the checks decide. Neither pictures nor `viewer.html` stand in the way of the other files: they are `File::spare`, so one that cannot be
  built, has no room on the disk or was changed by somebody stays out alone, and the report does not count them
- A printer setting carries its source through checks, digests and reports. A bare number is an estimate. v0.1.0 called it measured, so in the
  digest an estimate has the encoding of that version, and a value with `"source": "measured"` has another one.
  The presets of `feruscad init` use manufacturer specifications for bed and nozzle and a default for first-layer height.
  A design tolerance and an observed spread between prints have different origins
- `feruscad demo` is an export of `models/tube-clamp.fcad` like any other, with no way around a check. Only it starts another program, the
  browser, and only for somebody at a terminal
- `viewer.html` plays motions and assembly orders from data: axes, ways, places and steps, which `motion/playback.rs` reads from the requirements.
  No script of a design ever gets into the page, and `Viewer::render` refuses a track that would leave a part without a place. What the page
  computes without a screen is in `view/src/viewer/state.js`, which Node tests
- A preview has only `viewer.html` and a report with `is_preview`. That report replaces the one of an earlier export, so `Design::files_in` calls
  all older files stale rather than guess, but for those that somebody changed, which the hidden list tells apart. One that is gone does
  not count
- A folder of files holds the digest, and the hash of each file. `Design::files_in` compares them later. With
  the hidden list of the folder it tells files of another design or state, or that are gone, from files that somebody changed,
  and names them all. It refuses only a folder that nobody can judge
- The digest covers each field by its value and never by the text of the code, so new names in the code change none. A new field
  does not compile until it is part of the digest. An option that came later is written only when
  somebody sets it, so that older designs keep theirs. A digest that has to change gets another mark at its start
- An export compares its report with the one that it replaces, read under the lock of the folder, and `Export::delta` tells what grew. It
  is in no file, as the same design gives the same bytes whatever was there before. A report that cannot be read costs the comparison and
  nothing else. It shows growth and never limits it. What one of the two left out as a partial export is `not_compared`
- `SolidEstimate` is the mass of full parts and is always called rough. No verdict rests on it, so a density that is only read from the
  name of a filament is good enough there. `Requirement::mass_at_most` takes one from the model
- A verdict is `Holds(Basis)`, `Fails(Basis)`, `NotClear` (the check could not decide), `NotSupported` (outside the model),
  or `Skipped` (the design explicitly waived the check). The four bases are `Proof`, `Exhaustive`, `Bounded` and `Sampled`.
  `Evidence` exposes the same kinds and `None` for undecided or waived checks. There is no basis for constructing a hold without
  evidence. `is_proven()` requires `Holds(Proof)`. `holds_with(Evidence::Bounded)` accepts bounded, exhaustive and proven holds.
  The basis is for the statement the check makes under its assumptions. A proof for a beam model says nothing about the strength
  of a particular print. Export accepts holds at any evidence level and explicit waivers. Open answers require a named exception,
  which the report shows. An exception that is about nothing refuses the design, as it may be a slip of the pen. The builds
  at the edges of a size ask for the mild form, `Exceptions::IfThere`, as a part may be gone there
- What a tolerance stack knows has a type: `StackEvidence` is `Proven`, `Sampled` or `NotProven`, only the crate makes one, and
  `Holds` comes from a proven range alone. A distance between two solids changes by no more than their points move, so the
  proof takes the largest moves from the gap as modeled, with the error of the facets. Combinations that are tried can only
  break a limit, never keep one, and a fixed seed picks them. What a proof takes for granted, such as that a mesh is its
  triangles, is in the assumptions of its answer
- The error of a facet is a bound and no guess. A surface with a formula gives one for each facet, however little is left of the
  face. For a free wall the kernel records what the step promised that made it, as `Solid::chord_bound`. Moves and Booleans hand
  that on, a scale enlarges it, and another surface behind a face takes it away. A face without one proves nothing. Where two
  faces cross, the edge of the shape can be farther off than either of them, so its bound counts the angle between the two
- A tolerance of the first layer is about a solid of its own: a stack cuts the part at the top of that layer, and only what lies
  below moves. Each printer tolerance keeps the source of the setting behind it
- No two answers of a report have the same ID, so an exception is for one answer. The ID tells the whole question: the subject, the
  parts, and behind a `/` which named body, body point or way of pulling it is about, as in `closed:sign/letters`,
  `clearance:base+lid/0,0,2` or `clearance:hinge+hinge/-5,0,2+5,0,2`. It never depends on what else the design asks, and has no numbers from a list. What a check finds in
  several places without a name, such as loose bodies that are too close, is one answer: `Answers::gather`, the only way into a
  report, takes the worst verdict with its number and place. A combined hold carries the weakest basis among its holds, and the
  text tells every other open answer or warning.
  A requirement supplies its answer keys when it binds to a design. A motion uses the participating parts in design order.
  A rigid group must move as one, so an insertion cannot move a single member of a group with other members.
  A design that asks the same question twice is refused, as is a part with a name that a piece or a loose pin of a split part could
  have
- An answer can carry a warning from any of its findings, even when another finding remains open. Check a thin wall or
  a tall part on a small foot. The verdict determines whether the design needs an exception
- A relief narrows the first layer before anything is judged, so checks, pictures, print files and requirements are about the part that
  prints. Each piece keeps its nominal bodies for STEP after splitting and before the printer cut. Its step is no overhang,
  as the layer spreads over it again, and an explicit `least_width` checks the walls before the
  relief while the default slicer-line check warns on what actually prints. It takes the outline through the middle of the layer,
  as a slicer does, so a bevel or a round foot loses no more than an upright wall. The reference takes only what lies flat on the bed, and
  measures all thin walls before the relief
- `verify` looks at every part the way the files hold it, with points in single precision. Only thin walls and overhangs are
  looked for in the solid as it was made, since rounding tilts flat faces
- Two proofs that share no code tell whether the triangles of a part are closed and free of crossings, and whether bodies share
  material, in one file and between the files of the bodies of one part: that of the kernel and that of `check`. Both have to
  pass, and neither excuses the other. The report of `check` is taken apart field by field, so a new field does not compile until
  `verify` uses it or leaves it out by name. Gaps, fits, slides, sizes, volume and mass are the engine's own answers, and
  `check` stays a second opinion on them
- This has a cost. For closed triangles, crossings and bodies that overlap in one part, a later run of `feruscad-check` over the
  files repeats code that `verify` has run already. It finds faults of writing and of the files, but not a fault of `check`
  itself. The independent views there are the proof of the kernel and the comparison with the kept results of the reference
- `Verified::certificates` is asked for and never part of `verify`. Its search is free to take any shortcut, as `check` proves each
  witness again from the text of the certificate and the bytes of the files, and only what passes there is a `Certificate`. What has
  no witness is `Unsupported` with its reason and never a pass. [docs/certificates.md](docs/certificates.md) has the proof
- Bodies may share a film that rounding in the files makes. Whether what they share is thicker somewhere has three answers:
  a ball that fits, none that fits, or not known. What is not known is refused like an overlap
- The checks are those of the reference with the same limits, in `checks`. They judge the whole design in one go, so one
  run shows all faults. A plate layout that only an export makes is checked before the first file is written
- The sampled `body-width` check starts at the first layer, at cuts along broad sloping faces and at narrow places
  between those cuts. `Solid::thin_starts` finds candidate face pairs, inward corners and slim sections in a fixed order.
  A candidate can lie in air. The SDK checks the material and follows an inscribed disc up and down while contacts
  with the boundary hold it. The disc diameters and the way the track ends distinguish a wall on a thin foot from
  a tip in air. Seen from above, three questions stay apart. How far a place is from the end face, how far the two sides
  are apart at that depth, and what else takes room between them. Only the last two say how wide a tip is. Whether a
  foot stands on the bed is decided at the contact plane and not by the shape of the taper above it. A corner that opens
  into the body excuses a disc only at the heights where that is shown. A known thin wall gives a warning or fails an
  explicit limit. Without such a wall, an incomplete candidate search, omitted levels, a tracking limit, a start where
  no disc settles or an unresolved transition gives `NotClear`. All cuts and starts of one piece share the tracking
  limits, and cuts along the same direction share the tracks that were judged.
  [Width limits](docs/limits.md#wall-width) describe the exceptions
- Every answer gives its assumptions. No years of service from a static strength

## Steps, intent and files of others

- `files::history` holds one model of how parts were made, and every writer reads that. `History` is what a `Solid` of the SDK records. `ParametricModel`
  adds parameters with equations, sketches with rules, faces by name, mates, requirements and outputs. It can rebuild the full model
- `lang::parametric::lower_part` follows the checked declarations that the selected solid reads, including through aliases and shadowed names.
  It keeps those equations and input bounds. A missing step in another named part stays with that part. A loss with no known owner applies to all parts
- A captured requirement holds for every design that the model accepts, and writers use it as a proof. Each entry of the
  list of demands therefore needs a `Sure`, which only `answers.rs` can make: every accepted run reaches the step, and its failure ends
  the run. One match over all expressions says what always runs together. Every other part, such as a branch or a round, counts as
  skipped until the code that lowers it says that it runs. The table of core functions says which of their values always run
- A stock or tool can use the XY plane when its offset is a constant zero or identical terms cancel.
  Writers can follow a derived equation such as `half = width / 2` to prove the same for a sketch coordinate.
  A driver at zero or a difference that vanishes only at the current sizes keeps its formula
- A free Boolean tool has its own datum prism or construction chain. Replay builds that chain before the
  cut, join or intersection (`common`). Each chain has one stage for its stock and one for each later step.
  The project saves the operand and the graph lists its dependencies before the Boolean
- An extrusion writer can use a pad or finite pocket for a single prism. A tool that reaches the cap
  at one size could stop inside the stock after an edit. Conversion to a pocket from the cap requires
  bounds that prove the same cut over the declared range and a matching replay. Only an explicit
  through cut follows the material through any thickness. The Fusion writer keeps a separate
  operand as a body that a Combine uses up. Strict export to Inventor and SOLIDWORKS refuses it
- A drill keeps its counterbore or countersink in `PlannedDrillHead`. A rebuild cuts the whole tool with the drill of the kernel, and
  `History` has the shaft and the head as cuts of their own. Only a plain drill turns into a pocket for a writer. The Fusion writer
  keeps a head as a concentric cut. Strict export to Inventor and SOLIDWORKS refuses a drill with a head, as a plain pocket would lose
  it without a word
- The drill of the kernel lets a mouth lie in the open when any of the tool meets the solid further down. A rebuild is stricter with a
  head: the cut itself has to begin at the mouth outside the shaft, or `LostHead` refuses it. Only the facets of a round face may lie
  0.01 mm below the mouth
- `Check::Clearance`, `Check::RestsOn` and `Check::AssemblyOrder` name occurrences, or parts where a model has no occurrences. A rebuild
  answers them with the solids at their solved places. They follow the rules and the tolerances of the SDK, but `RestsOn` looks for an
  overlap itself, as a model has no check of all parts against each other. A mate that moves a part affects every such check about it
- `FeatureGraph` is a report about either, as JSON with `"purpose": "report"`. It has no reader and no way back to a model, because it can lack what a
  step needs. Whoever wants the part again takes the model or the CAD file
- `Key` is a name that a person reads and may change. `ParamId`, `FeatureId`, `BodyId` and the others are types of their own that stay through a new name
  and are never given twice, also after a project was saved and opened. A step has its name in the names of its faces, so `with_feature_renamed` changes both
  in one go, together with every support, edge, mate and check that names such a face
- `FaceRef` and `EdgeRef` hold on to a face or an edge by ids, with what it looked like. When a name leads to several pieces, shape and place have to tell
  them apart clearly. Otherwise the answer is `Ambiguous` with all candidates, or `Lost` with the reason, and never the nearest guess
- `Origin` says who knows something (authored, imported, inferred, generated), and `Outcome` what became of it (preserved, translated, approximated, fixed,
  unsupported, missing, invalidated). They are two questions with an answer for each thing, and there is no number for a whole file
- A rule that is read out of a drawing is `Origin::Inferred`. FreeCAD gets it, as a sketch without it falls apart, under a name that says so
- Only `Prepared::verify` of the SDK makes a `Verified`, also inside `Design::verify`, and it takes no answer from a `ParametricModel` or a file. There a requirement is `Measured` by a
  rebuild, or `Claimed` by somebody with their name, and a claim leaves it open. The model has no word for a verified whole
- Every way to change a `ParametricModel` goes through one place that turns each answer into `Status::Invalidated`, with the change that did it. No file
  carries an answer over
- `StepModel::whole` is the only way to a `WholeStep`, and that is what a file is written from again. So a body that could not be read stops a complete export by
  type. Points, curves and axes beside the bodies are `StepReference`, and surfaces that enclose nothing are a lost body, as they may be the rest of a solid
- A body of a STEP file has the id of its definition, and each copy its own. In a `WholeStepFile` the last call wins: a body for all places also replaces one
  that was put at a single place, and `with_other_copies` is the call that leaves such a place alone. A copy that differs is a definition of its own,
  `part@copy`, so two definitions never share an id

## Design documents and identity

`Design::document()` and `Verified::document()` give the same read-only SDK view of a design.
Part and body names link intent to occurrences. Each occurrence refers to a shared definition.

- Intent holds inputs and defaults, fits, requirements, printer calibration, resolved filaments and rigid groups.
- Construction stores each definition once. It contains no evaluated solid or file cache.
  Follow `ConstructionNode::parents()` to see all predecessors. Each instruction identifies its operation,
  origin, replay class and any change to a feature reference.
- Geometry gives nominal and assembly-placed surface identities, bounds, triangle counts and counts of faces
  that still have triangles. A split part appears whole. Print orientation, compensation, pieces, pins and
  packed plates belong to print preparation and `print::Project`.

The SDK lowers construction to file history in one direction. A replay uses the drill records, including the
mouth and authored depth. Cutter extensions into air cannot turn a blind instruction into a through cut.

Each SDK geometry result passes through a private `OperationResult`. The `OperationKind` registry separates
sources from transformations, which require at least one input. Blocks and drills have replayable instructions.
Imported stock has `Origin::Imported`. Source-required stock needs another evaluation of its parameters.
An opaque transformation retains its input constructions, exact mesh digests, operation and reason.
The digest in `OpaqueOperation::parameters()` includes selections and settings. For example, two
face moves can change every face by the same distance, yet select different faces. Frames keep the
bar list and joint settings even without a trim solid. Pieces of one split share a record. Clones share the cached
mesh digest, definition and nominal geometry. A change to the mesh or its face names starts a fresh cache.
Each input has its own depth limit. A checkpoint keeps the full definition identity beyond 200 opaque steps.
Only a live drill run needs its starting stock for replay. The dependency records contain no intermediate meshes.
CAD writers can still describe a step such as a Boolean even when the SDK cannot replay it.

The SDK has four separately versioned identities.

- `DefinitionId` covers the design, typed inputs, face names and the construction of every body.
  Face names include the start, end and numbered sides of a feature when present. Giving all faces
  the same label by hand does not create these parts. A change from through to blind can change this
  ID even when the two cuts remove the same material.
- `GeometryId` covers the evaluated faceted surface. It groups oriented outlines and holes by connected
  planar region, records its neighbors and groups regions by shell. A peg that touches a plate still
  has its own bottom face. A fused peg shares the edge of a hole on the plate. Tests for flat seams and
  straight edges allow for rotation roundoff at the scale of the coordinates. The retained vertices
  stay exact. When an outline visits a corner twice, the full sequence determines its starting point.
  The design ID for geometry includes both placements of each body in part and body order.
- `CheckInputsId` covers printer settings and their sources, filament assignments, part settings, fits,
  requirements, rigid groups and the set of requested exception IDs. Repeated IDs and their order have
  no effect. The policy for unknown IDs affects admission. Paint follows the outlines of connected
  flat regions of the same filament. Extra triangles inside such a region have no effect. A different
  tessellation of a curved surface can change the actual facets and therefore both the paint and
  geometry IDs.
- `ArtifactId` covers the exact bytes of one file. `Verified::bind_artifact` pairs it with the definition,
  geometry and check inputs in `Verified::identity()`. A binding can compare a file with a verification.
  It cannot grant permission to export.

Only `Prepared::verify` creates a `Verified`, also inside `Design::verify`. An edit leaves the original verification with its original design.
A document, report or artifact cannot restore it. Existing reports and export folders use the unchanged
legacy `digest()`.

## Drill construction and identity

- `Solid::construction()` exposes the SDK steps behind a drilled solid. A drill records its parent, local `FeatureId`,
  axis, radius, head and depth rule. A through drill follows the stock thickness. A blind drill keeps its requested depth.
  `with_plate_thickness` rebuilds a block about its center with its vertical drills. It refuses to discard face names
- The SDK shares `Origin` with the file model. An SDK drill ID belongs to its construction chain. The file model
  allocates its own `FeatureId` for a named step in a part
- A resize keeps the drill ID when the edited shaft has a unique source and its cut can be reproduced. An edit that
  cannot be reproduced keeps its parent and the reason in an opaque step. The edited surface is then fixed in FreeCAD.
  If optional replay exceeds the triangle limit, the SDK keeps the successful edit this way. A stop or timeout ends the run
- An opaque edit records the parent construction and digests of the input geometry and selection. After 200 opaque
  edits, the next one replaces the earlier chain with a checkpoint that retains its definition ID
- `DefinitionId` includes recorded construction intent. Two definitions can give the same mesh and legacy digest today
  and give different holes after a thickness change. Only the `Verified` value that owns the checked design can export
  that verification. A changed design needs a new check

## Fusion parts and assemblies

The optional `fusion` feature of `feruscad-exchange` reads F3D parts and F3Z
packages. `inspect --json` exposes `Inventory::fusion_history` as owned,
read-only records. The decoder types stay private. The reader takes the
history before it checks the solids. A refused import can therefore retain
history in its error inventory.

- Parameters keep their IDs, scopes, units and cached values. Definitions
  distinguish signed literals, translated formulas, source tokens, driven
  dimensions, program assignments and unset values. The reader does not
  evaluate them
- Planar sketches and 3D `spatial_sketches` group entities and constraints by
  sketch ID. Constraints keep typed operands (`entity`, `frame`, `model`),
  distance measurement axes (`along`), centerline diameter flags (`doubled`,
  reported as `linear_diameter`), angle sectors (`sector`), sketch pattern
  layouts and generated instances (`pattern`), and typed values on native
  relations (`values`). Timelines list features per product definition, with
  container IDs, ordered slots, rollback flags and traversal problems. Joint
  features record the feature ID, kind and connected targets (`members`:
  `occurrence`, `in_context` with its starting `assembly`, `definition`,
  `owner` when resolved to the owning definition, and `unresolved` with any
  stored native name), while motion limits and offsets stay on the native
  feature; articulation roots record stored physics roots. No constraints or
  joints are solved
- Direct dependencies name the reader, target and reference type. A stored
  reference is imported. Reads inferred from model state collapse to one
  `inferred` edge per referenced product definition scope (`state`) rather
  than expanding to every preceding feature. Design records without native
  record references are also marked `inferred`
- Component insert records can replace older placement records. Hidden
  occurrences remain in the product. Missing placements and external members
  still stop import. The transfer log reports omitted design history because
  conversion uses the active solids without replay

Timeline traversal permits 2,048 scopes, 4,096 containers, 2,048 roots per
scope, 8,192 members overall and 16,384 steps and problems combined, with no
separate identifier length cap beyond the archive byte budget. A timeline
limit records `fusion_timeline_limit` and stops import before assembly
traversal uses the same records to determine presence. History inspection
permits 512 features and 2,048 parameters per scope, and up to 2,048 features,
8,192 parameters, 32,768 design records including articulations and 32,768
direct edges across an archive or package. Parameter expressions allow 1,024
nodes or source tokens and unplaced references per parameter, 65,536 in total.
If only the dependency graph exceeds its limit or fails, `dependencies` is
`None` and the transfer log records `fusion_dependencies_unavailable` while
retaining the rest of `FusionHistory`. If another history limit prevents
extraction, the reader omits `fusion_history` and reports
`fusion_history_unavailable`. It can still import the saved solids.
Verification is offline only.

The same feature writes F3D parts.

- `write_fusion` takes one rebuilt definition in local coordinates. It keeps the
  driving equations, constrained polygons and circles, a pad, through and
  blind cuts from either cap, blind cuts along the XY plane normal, and
  vertical corner fillets and even chamfers.
- A sketch can also hold a rounded rectangle, a path of lines and arcs, a slot or a regular polygon with a fixed
  number of sides, and holes of these forms. The writer computes corners, centers and tangent points as formulas
  of the source sizes. Arcs that go on along one circle for all sizes become one arc, as the library needs one wall
  for each curve. A profile offset, an ellipse and a spline are refused
- Cones, spheres and `revolve` become a full Revolve of a sketch, as a first body or as the tool of a join, cut or
  intersection. The writer looks for a plane through the axis that is level in the file at a fixed height, and a
  fixed Move puts the body in its place. If parameters move every such plane, as with a driven construction plane,
  the sketch lies on an offset plane with an equation. The library cannot make a new body there, so the Revolve is
  intersected with a cylinder that is large enough at every value. A `revolve` by less than a full turn is the full
  one intersected with a prism that has the angle
- Balls and upright cylinders that a step cuts or joins on a ring become a circular pattern. Its count and angle are
  equations, and the copies have to stay within one turn. Other tools are refused, as the copies of the source do
  not turn and those of Fusion do. A radius below 0 puts the copies on the other side of the axis. Linear and grid patterns and copies of a whole body are refused too
- Straight external, internal and planetary gears are a round blank and one cut between two teeth that a circular
  pattern repeats. Equations give the places of the involute and of the foot, and arcs go through these places. The
  gear is within 0.03 mm of the source. The parts of the outline stay as they are now: whether the feet are undercut
  or have a flat. The writer refuses teeth that wind around the axis, and planets whose feet a search hollows. The
  teeth of a planetary ring end at `tip_cut` or where the flanks of the planets start, as in the source. How much of
  the feet the tips may pass has no formula, so the writer searches it for the sizes now, and the
  `tips_give_way_to_planets` transfer reports the number that the file keeps
- A threaded rod or a thread cutter is a sketch of the section that a Sweep turns along the edge of a small core.
  The number of turns is an equation, and cones cut the lead-ins. The rod is within 0.03 mm of the source. The
  file stores the flanks as spline faces (`exact_spl_sur`) with a curve over the face for each edge, in the form that
  the CC0 files have. No CC0 file has a sweep that turns. Autodesk Fusion 2707.1.38 rebuilt rods of both hands and a
  threaded hole after edits of diameter, pitch, length and clearance, which the `twist_direction` and `stored_flanks`
  transfers report
- No reference shows how Fusion names the walls of a Sweep of several arcs. Until a native run confirms that, a
  sketch or a finish that refers to any face of a thread other than its two ends is refused. Joins, cuts and
  intersections of a whole thread need no such name and are supported
- A `loft` with straight walls between parallel sections becomes one Loft for each two neighbors, as Fusion bends a
  single one through more sections and no reference file shows a flag against that. The first Loft is intersected with
  a block that is large enough at every value, and the others are joined. The planes and all corners have equations.
  A section is one loop of straight sides, with as many of them as the others have, or one of two circles on one axis.
  The limits are 64 sections, 512 edges in each and 2048 in all. Where parameters move corners they are 256 and 1536,
  so that FerusCAD can read the file. The file does not say which edges a wall joins. The `loft_edge_order` transfer
  reports that Fusion has to find the same ones. Fusion 2707.1.38 did so in five sample files with up to 6 sections and
  36 corners, after each edit and after save and reopen. No edit there changed how far a section turns
- The model of a part has no formula for `asin`, `acos`, `atan`, `atan2`, `angle_to`, `exp`, `ln`, `pow` and `round`, and
  the capture works them out with the present sizes. It does the same for `floor` and `ceil` of fixed sizes, for a
  comparison that no input can change, for a number of rounds that follows from measured sizes, and for a long formula
  without an input. The capture of a `loft` says which named sizes its sections lost that way, with a transfer for
  `equations` that is `fixed`. Strict refuses such a loft. A name keeps its value together with what the value lost
  (`expand::Named`), as each call of a helper binds its names again. What is tried and then dropped, such as a branch
  that is not selected, loses nothing
- Only lengths, angles and other measured values are lost this way. A whole number without an input, such as
  `let teeth = 8`, is never a parameter of a CAD model. It is a fixed number in every file, for a `loft` as for every
  other solid. No transfer names it, and strict accepts it
- A condition or a count without an input that picks between whole solids keeps the solid that the present sizes pick,
  for a `loft` as for every other solid, and this is no loss. The Inventor, SOLIDWORKS and Fusion writers list a size
  that only steers such a choice as not used by the part
- A round body is refused if parameters tilt every plane through its axis, as a sketch needs a plane that keeps its
  direction
- A vector whose components keep their ratio and whose leading component stays on one side of zero gives a
  fixed plane normal. For a centered circular pad spanning the vector, the endpoints can also trade places.
  The disc stays in the same plane and the signed projection onto its original normal drives the extrusion.
  On either cap of a signed extrusion, the sign of the height relative to its initial sign drives
  both the outward normal and the sketch Y axis. Circular and polygonal pockets can use coordinates
  on either cap. When the face axes align with the sketch axes in the file, distances along a
  horizontal or vertical constraint can also position the pocket. A diagonal rod can rotate the
  face axes in the sketch plane. On such a reversible cap the writer refuses distance dimensions
  but supports coordinate-positioned pockets, round drills, counterbores and countersinks.
  A one-sided through cut starts at the support
  and reaches far enough to clear the stock in either orientation. A countersink exchanges its
  starting radius and reverses its taper. A sketch on an authored plane keeps the plane's own axes.
  Pads and more complex sketches require a support with a fixed normal
- A `Recipe` holds what the file states. All sketches of the file lie on the ground, except for those of a Revolve or
  a Sweep on an offset plane, and an extrusion starts at a stated distance from it (`ProfileOffset`), so later pads,
  pockets and prisms can start on any level plane. A body on a tilted or upright plane is drawn lying down, and a
  fixed Move puts it up. A fixed motion of the source is a Move too. A translation or rotation that follows parameters
  goes into the positions of the sketches before it, as no reference shows a Move with a formula. A rotation around
  the normal of a sketch turns its points with `sin` and `cos`. One that tilts the sketch redraws the body on a plane
  that stays fixed: a round body as a Revolve, and a rectangle with sides along the axis of the rotation as an
  extrusion along that axis. All other outlines that tilt with a parameter are refused
- A position has a sign, and a dimension of a sketch does not. `range.rs` finds the bounds of a formula from those of
  its parameters. Only a literal is a point. A parameter has the bounds that its declared input range, a requirement
  or the source itself gives it (`model/contract.rs`), and its value now proves nothing. `Recipe::sided` gives a
  formula with its proven side. A coordinate needs a helping point if its sign is unknown or if its initial
  distance is too small for the solver to distinguish the endpoints. The point lies on the negative side by
  the size of the offset and 1 mm more, so its dimension stays above 0 and
  the place can go to both sides. Fusion has no such construction for an angle between lines, the bend of an arc or
  the direction of a slot, so these are refused without a proof. The `source_limits` transfer names each bound of the
  source that an equation relies on, and `integer_limits` those of whole numbers. Fusion enforces neither
- `grow.rs` knows each end of a step by the name of its face, also for tilted blocks, bodies of revolution and copies
  of a pattern. A later step on a face follows the step that made it. Two faces at one height are never mixed up, and
  a face without a known step is refused
- `named.rs` gives each parameter its name in the file. A source name that is a constant, function, operator or
  unit of Fusion, such as `floor` or `foot`, gets the ending `_value`, or `_value_2` if that is taken. The
  definition, all formulas and the readback use the same name, and the `renamed_reserved_parameter` transfer
  reports it. `words.rs` has the words, with the units and prefixes that Fusion 2707.1.38 refuses as names
- An amount with a unit has parentheses before a function, as in `(14 mm) * min(a; b)`. Fusion reads
  `14 mm * min(a; b)` as mm times minutes. It opens the file without a warning and never computes the size again.
  `words::check` reads the equations of the finished file and refuses a unit in the place of a function or a name
- A formula is refused if the range of a divisor reaches 0 or if that of a root goes below 0, and also if a test edits
  a size to such a value. Fusion gives no error there, and every size after it keeps its old value. `domain.rs` makes
  this check and says which requirement the source lacks. It also goes over all written equations, those of sizes, steps
  and joints, and reports each divisor and root that only a limit of the source keeps in order
- `meaning.rs` finds the bounds of a formula that the source states in other words. It puts the formula of each size
  in the place of the size, gives sums, products and squares one order, and compares the results as a whole. The
  distance between two moving points needs this: bounds of its two coordinates cannot show that both are never 0
  together, and the helping sizes of a long equation hide the distance that the source limits. A proof about the path
  itself would need a case for each `min`, `max` and `floor` in the formulas of each model, so the source states the
  least distance, and the rebuild checks it
- `sin`, `cos`, `tan`, `atan`, `sqrt`, `abs`, `min` and `max` are written as functions of Fusion. The argument of `sqrt`
  is divided by its unit first, as in `sqrt(a / (1 mm * 1 mm)) * 1 mm`
- A later pad, a datum prism, a pocket that enters at an angle or a construction chain becomes a body of its
  own, which a Combine then joins, cuts or intersects. A drill or a through cut that enters at an angle is
  refused. A counterbore is a second cut around the center of the drill, and a countersink is one with a taper.
  The writer builds the kernel solid after each step, checks it against the source, and stores each state in the
  history of the body
- A through pocket starts at its sketch plane and leaves the material behind it, while a plain drill without a
  depth cuts on both sides of its mouth. The shared plan for CAD writers turns such a drill into a pocket when the
  stock lies below the mouth now. The Fusion writer keeps the drill, as an edit can raise the stock past the mouth
- A native Hole goes up from the ground through everything. The writer uses it only for a round outline when
  the stock stays at or above ground for all sizes or within declared source limits. The `source_limits`
  transfer lists the declared ranges used in that check. A pocket also has to start on an end of
  a single extrusion. Every other through cut is an extrusion with a depth that passes the first extrusion and
  the heights of all that were joined with it, as an edit can change which one ends last
- The writer follows how far each extrusion goes along all three axes, so a fixed turn keeps the levels of a body
  known. A sketch states how far it goes when its outermost points have formulas, when lines along its axes with
  given lengths lead to them from such points, or when no size drives it. It uses `min` and `max` when an edit can
  change which point is outermost. A through
  cut in a turned body whose sketch does not is refused
- The readback of a Combine compares the target and the tool one by one, in the records and as the decoder of
  cadmpeg resolves them. For a Move the records must select one body and give a free motion with the
  expected transform owner and matrix. The independent decoder must resolve the same body by its maker,
  explicit Move mode and the same matrix. Each intermediate Move needs a stored state with the same body
  IDs as before the Move. For a final Move the archive inventory checks the body count.
  The readback of an extrusion also checks
  that it follows the normal of its sketch
- Rows keep separate features and their position formulas, including negative spacing.
  The writer checks cut outlines and crossing overlaps before writing the step
  records, while allowing strictly nested cuts such as counterbores and stepped
  pockets. It supports a drill at the sketch origin and angles between lines up
  to half a turn. As a precaution, it ignores case when comparing parameter
  names with each other and with reserved constants, functions, operators and
  units
- `HistoryMode::Strict` requires `EditableHistory`, also where no single loss is known. With `AllowFixed`, a checked
  intermediate block at the origin can become a constant pad with later steps
  on unique supports (`CheckedIntermediateSolid`). Otherwise the writer stores
  the exact final bodies (`CheckedFixedSolid`). Transfers record lost dependencies,
  inferred rules, sketch freedom, replay refusals and invalidated checks. Only what Fusion or the writer does not
  have (`Unsupported`) leads to fewer steps. A fault of the writer (`Internal`), such as another solid after a step or
  a failed readback, always ends the export
- `write_fusion_fixed` stores the exact bodies at the requested placement.
  Both writers check the saved geometry. History readback checks the timeline,
  equations, selected edges, driving dimensions (measured entities, direction
  and parameter), motions, combinations and geometric sketch constraints (type and members).
  Each edge of the solid and of its earlier states has to name a use of itself.
  Each body has a tag of its own in the history, and the head of the history gives the next free tag, which has to be
  above them (`NextFreeTag`). Fusion finds bodies by these tags. With a head that gave 1 whatever the tags were, some
  files with several bodies opened empty until Compute All
- `verify/shape.rs` compares faces and edges by their surfaces and ends. No place of a face may be farther from the
  other solid than the facets of that face, its neighbors and its partner explain. Where perpendicular cylinders
  intersect at a shallow angle, small radial errors can move their common edge much farther along the walls.
  When each axis lies outside the other cylinder, the reader can identify an open arc by its endpoints and
  angular traversal. It checks every segment against both cylinder surfaces. A displaced face sample also
  needs a path to the arc within both chord bounds and the difference between the solids must stay thin.
  Neighbors on one spline surface may be one face in the file (`Merge::SplineSeam`), and no other faces may
  merge. The readback of a Hole follows its point, plane, tip and body. The reader checks a cut against the
  curves of its region
- The record writer adapts the [cadmpeg contributors' format notes](https://github.com/cadmpeg/cadmpeg/tree/2b8884d9cf373f605963547cbb2cd374ba763e42/docs/formats)
  (CC BY 4.0) and measurements of their CC0 Fusion files. The audit in
  `fusion/writer/structure/held.tsv` and `plain.rs` retains 127 unexplained
  bytes across 20 layouts, counted once per layout. The writer generates the
  archive with neutral asset references and FerusCAD producer names

`write_fusion_assembly` writes a model with several parts as one F3D.

- Each part goes through `write_fusion` first. Its records then move into one design under other numbers
  (`structure/assembly/renumber.rs`), and `layouts.txt` says which fields each kind of record has and which kinds they refer to. A record
  that does not fit its layout is an error. The format library lists numbers of some sketches that have no record.
  They stay out, and Fusion drops them too when it saves. Identities of a part change with a number of its own. The
  sizes that a part has for itself get its name in front, such as `plate_bore_radius`, and names like `d12` count
  through the whole design
- The root component has the parameters of the model once, as user parameters. Sketches and features of all components
  and the joints use them. Each part is a component with its own sketches, features and bodies, and equal parts share
  one. Its further occurrences are pasted ones (`CopyPaste`), so an edit of the component changes them all
- The root also lists the sizes of all components, and all have the same family number. Files from Fusion with several
  components look like that: the lists of their components are empty. A parameter with a reserved name gets its other
  name once
- The timeline has the component of each part with its steps, then the pasted occurrences, then the joints with their
  frames. One list (`3A7E4411…`) has the sketches of all components
- A place without parameters is the place where the component was made or pasted. Any other place is a rigid joint
  between the occurrence and the root, whose angle and offsets along x, y and z are equations. A place can have one
  direction that it turns around and any translation. The writer refuses places that turn around two directions as
  parameters change, scales and mirrors
- Fusion computes the frame of each side of a joint again at every Compute All, from what the side names and never from
  a stored place. `writer/joint.rs` has only what a side can name: the origin of its component, or a step of its own
  (`JointOrigin`) right before the joint with the equations `OffsetX`, `OffsetY`, `OffsetZ` and `AngleZ`, the two axes
  of the component that its z and x lie on, and whether it is turned over. The offsets run along the axes of the frame
- `joint/fit.rs` needs a shared direction for z along a component axis on each side. The axes can have different
  names and opposite signs. A rigid joint with a fixed rotation can use any such pair. A driven turn must keep its
  axis through edits. For sliders the writer tries the axes of the supplied frames. If it finds no supported frame,
  `Strict` reports `joint_axis_not_recomputable` with the other refusals. `AllowFixed` keeps the current pose without
  the joint and reports the lost formulas or mates. Only the raw record reader accepts six joint sizes
- Motions at the end of a part (`Work::Move`) stay in its sketches, so most parts of a mechanism stand still as
  occurrences while their sketches move. If a part cannot be written like that, the longest run of these motions that
  one joint can follow becomes the start of its place (`assembly/lift.rs`), and the part is tried again without them.
  The retry keeps the model's formula requirements so its equations use the same bounds on shared sizes.
  A socket screw that turns around an axis by a named angle needs this, as no sketch of a hexagon can lean with an
  angle. The same goes for `SurfaceSolid::Moved` around a kernel recipe. The body has to be where the model has it
- `HistoryMode::Strict` refuses parts without editable history, parts without occurrences, and placement formulas
  or mates that the writer cannot keep. `AssemblyRefused` groups all reasons by part. `AllowFixed` reports each
  loss and can store a checked body or the current placement. It still fails if a body has no exact form
- Transfers name the items of a component after its part, such as `plate/bore`. Parameters, choices, the printer and
  requirements belong to the whole model and are there once
- The writer reads each file again. It checks the components, the order of the steps, the tables of steps, needs and
  places, the list of sketches, the tags of all bodies, the joints and the resulting places.
  When joining components the writer gives each solid history a distinct range of state numbers. Each
  feature and its component use the same numbers as the solid stream. This keeps Moves distinguishable
  even when several components have the same sequence of operations and a Move creates no new faces.
  After joining the components it checks the values and equations of shared and renamed sizes, including
  aliases and unnamed dimensions on sketches and features. It follows the ordered links from each step to
  its dimension owners and back to their parameters. For each Move it verifies that the transform, body
  group and selected body belong to that step and agree with its inputs. The browser entry and body
  recipe must identify the same maker. The decoded Move must name that input and reproduce the
  component's matrix. When a pick has only a native record number, the maker must introduce a single
  body in the decoded history. Any resolved selection must agree with that identity. Each intermediate
  Move preserves the full inventory of body IDs. This check does not compare
  extent flags or which sketch entities a dimension measures. It computes the frames from their equations
  and axes, and every place where the file repeats one has
  to agree. It also compares the places and bodies of all occurrences as the decoder resolves them.
  `FusionAssembly::check` does the same for other bytes
- `FusionAssembly::edited` changes a parameter in the equations of the archive, computes the joints from them and
  builds the components again from their recipes. The tests compare each occurrence with a rebuild of the source

### What Fusion requires

Each row comes from runs of Autodesk Fusion 2707.1.38 with files that differ in this one property. The writer matches the
whole form of each record (`structure/form.rs`) and refuses any other.

| Requirement | Without it |
| --- | --- |
| Entries for the folders of the ZIP archive | The file does not open |
| A normalized `asmheader`, and the flags at the end of planes, lines and ellipses | Fusion calls the file corrupt |
| The end of the history inside its last record | Fusion calls the file corrupt (one design) |
| `lump` where the library writes `region` | The volume is 0 until Compute All |
| Spline curves of edges inside `exact_int_cur` | Fusion calls the file corrupt (3 of 3 designs). The values inside were not tested one by one |
| A `NextFreeTag` above the tags of all bodies | Bodies are missing until Compute All |
| A whole sphere as a face without a loop in the `.smbh` | The volume is 4188.6264 mm³ and not 4188.7902 until Compute All |
| 15 bytes for a reference into another segment, with no byte after it in the way to an occurrence (`records::Way`) | "Occurrence Path to joint is corrupted", and Compute All crashed Fusion |
| Four sizes, and two axes if it stands otherwise, for a frame away from the origin of a component | Compute All puts the frame at the origin. The held part stood 5 to 47 mm off in 15 of 15 files, without an alert |
| One list of sketches (`3A7E4411…`) for the design and not one per component | `NEUTRON_BUG_ALERT(!_rootEntity(id))` for each extra one (3 designs) |
| A material name that Fusion knows, `PrismMaterial-018`, for a part without a material | Three alerts in the log at each save |

The state of the migrators at the end of a segment only keeps the log clean. `PrismMaterial-018` is an identifier that
Fusion gives such a part itself, and nothing of a vendor library is in the file. A material that the design states stays.

**Open item.** Fusion logs “Attempting to fetch an invalid Body entity...” at `MSketch.cpp:2109` twice with five
or more sketch-driven extrusions and once with four. Sketch-driven revolves also trigger it. The ball ring with
16 revolves logged two alerts and matched the analytic volume to within 6.74e-9 mm³.
Fusion keeps each sketch and its regions as bodies in the `.smb`, a table
of them (`E55D0457…`) and a pointer to them in each sketch (`44A64366…`), and our files have none of these. A file with
all three from a native save has no alert, but so has a native save without them, so another condition is still unknown.
The writer does not make these records until their forms are known from files of its own.

The records of joints are tested against ones that Fusion wrote (`structure/assembly/records/native.txt`, from two CC0
files), because a reader with the mistake of the writer finds nothing. No CC0 file has a frame that is a step of its own.
Its records follow the forms that native runs measured, and the tests only compare them with their own reader.

Autodesk Fusion 2707.1.38 verified driven axial rods. It rebuilt the round `Coil` wire section in an axial plane
instead of perpendicular to the helix, so `Strict` refuses springs and `AllowFixed` stores checked fixed solids.

A worm is a region with involute flanks that a sweep turns on its way along the axis (`model/worm.rs`). The sizes of
the drive say at which angle its thread meets the wheel. An earlier form turned the region in its sketch by that
angle. Changing `module` from 2 mm to 2.4 mm then moved the axis by 4 mm and the region by 143 degrees, and Fusion
left the sketch at its old size and position. The fitted residual was 0.0007 mm against the old section and 0.50 mm
against the expected one. The region now keeps its angle. A turn of a thread is the same as a shift along its axis, so
sizes move the level where the sweep starts instead, by 0.25 to 1.25 turns below the worm, and an intersection with a
cylinder cuts both ends flat. Autodesk Fusion 2707.1.38 rebuilt this form after edits of the module, the diameter, the
length, the thickness and the teeth of the wheel, the play, the pressure angle, the root clearance, the bore and a
driven turn, one by one and all at once, and again after save and reopen. Its faces were within 0.009 mm of a fresh
build of the source, and no parameter kept an old value.

Offline tests change parameters in the written recipe, evaluate its equations, build it again with the FerusCAD
kernel and compare it with a rebuild of the source. Repeat native open, edit, recompute, save and reopen checks
on the rebased commit on `master` before claiming coverage for it. Include finishes and cuts after a Combine,
bodies changed by several Combines and stored thread flanks.

For an assembly, run Compute All and check the poses against the expected rows before and after each edit.
Check that an offset and an angle move the intended occurrence, including one outside a rigid group that is free
to move. Verify the flipped frame (`isZFlip`) in `quarter_turn` and check that pasted occurrences follow their
component. The fixed samples must keep their original poses after every edit, including after save and reopen.

## SOLIDWORKS parts and assemblies

The optional `solidworks` reader accepts host-supplied bytes. It detects SLDPRT
configuration streams and the SLDASM component tree in compound documents and
indexed version 4 archives. It checks the directory against local archive entries
and checks sizes and CRCs on extraction. Logical stream reads and all decompression share `Limits.expanded_bytes`
(128 MiB by default, capped at 128 MiB) across the import. Aliases
of one sector chain consume the allowance on each read.
The directory maps plain and `__ZLB` names to one logical stream per name.
Duplicates stop import. Wrapped streams use checked zlib frames or one zlib
member. The allowance covers both stored and expanded bytes.

The reader uses the saved configuration ID, or the only configuration if the
index is unavailable. It reads raw or zlib-compressed transmissions and framed
partitions. It checks the section length and marker first because the length
can also be a zlib header. For supported `SCH_1300000_13006` and embedded
`*_32001_13006` partition worlds, it follows the body chain and supplies a root
list to `feruscad_files::read_parasolid`. Newer partition schemas (such as 36001
and 37102) and non-empty `Config-N-FeatureBodies` imported-body streams stop
import. The embedded adapter adds absent mesh links as null references. It
supports two-byte references and a subset of analytic and attribute records.
Unknown layouts and incomplete solid bodies stop import. Non-solid bodies are
reported and omitted. Rollback data never supplies the final shape.

`solidworks_members` returns direct active basenames. The caller supplies the
transitive set in `Inputs.dependencies`. The reader composes rigid placements,
shares definitions across copies and keeps each occurrence selectable in world
coordinates. It accepts external components in their default configuration.
When a component has a Features index, the reader requires a readable active
configuration named Default. Without this index, a part needs a single
configuration with ID 0. A subassembly supplies its active name in its tree.
It refuses missing or ambiguous members, cycles and virtual or flexible components.
When the parent includes nested records, the reader compares the local placements,
member names and suppression states with the supplied subassembly. Reference IDs
can differ between documents. Exact multisets pass in linear time; otherwise a
spatial grid and bounded bipartite search match each copy within 0.000001 mm in
position and 0.000000001 in each rotation component (stopping with
`LimitExceeded` if comparison work exceeds the cap). Only the fully resolved
assembly needs an active solid. Hidden occurrences become visible. The report
identifies them and warns when distinct paths resolve to one supplied file.
Conflicting `swCreationTime` values across references or with the supplied file
stop import.

Assembly partitions and non-empty `Config-N-FeatureBodies` streams stop import.
A ghost partition is safe to omit only when empty or when the shared reader
finds no solid or unresolved geometry. The reader requires the assembly header
in each `Config-N` document archive and scans it, `ResolvedFeatures`, `Features`
and `KeyWords` for embedded Parasolid data, known geometry operations, `swType`
or `swFeatureType` labels, and damaged or unreadable streams. In
`ResolvedFeatures`, unknown classes also stop import. Only the active
configuration's `ResolvedFeatures` archive or a populated `KeyWords` index marks
the assembly checked clear; otherwise the report includes
`solidworks_assembly_features_unchecked` (because `Config-N` and `Features` can
omit cuts in saved files). It does not evaluate assembly features or solve
mates. Assembly tests are synthetic.

The optional inventory contains read-only index entries and quoted assignments.
Local index limits can truncate the inventory. Shared stream limits stop import.
An unnamed feature does not affect the active configuration ID.
Names and face colors come from Parasolid where available. IPT export recovers
analytic trims on demand through the portable IGES writer and reader and checks
topology and volume. The SOLIDWORKS reader has no native or cadmpeg dependency.

The same feature of `feruscad-exchange` provides two SLDPRT writers.
`write_solidworks` takes one rebuilt part in local coordinates. It supports a rectangular XY pad at the
origin and up to 100 steps after the pad. Circular pockets can start on either cap. Rectangular
pockets can start on the top face or on the XY plane along its normal. A rectangular pocket on
the bottom face requires fallback. Pockets must be separate and can be blind or through.
Rows and grids of equal holes need positive symbolic spacing. One fillet or chamfer step can
finish several vertical corners. Separate finish steps require fallback. Only parameters that
drive retained dimensions become global equations. The writer puts each equation after its inputs.
The transfer report gives the exported feature names and lists lost dependencies.

- `EditableHistory` keeps all steps. `HistoryMode::Strict` refuses a part if any step would be lost
- `HistoryMode::AllowFixed` can store the first steps as a checked block and keep later features
  with unique supports (`CheckedIntermediateSolid`). If replay fails, it checks the final body
  alone (`CheckedFixedSolid`)
- `write_solidworks_fixed` writes one exact solid at the supplied placement. The report marks
  the solid as preserved and the feature history as unsupported

The writer reads back the document and its embedded Parasolid body offline. There have been
**0 native SOLIDWORKS runs**. Opening and rebuilding the files in SOLIDWORKS remain unverified.
Equations that drive sketch sizes omit the dimension handle because its layout is unknown.

## Inventor parts and assemblies

The optional `inventor` reader opens IPT and IAM byte slices. The CLI supplies regular
sibling files. The reader matches the last component of each saved path against
`Inputs.dependencies` without regard to ASCII case. It refuses missing or ambiguous
members, cycles and unsupported placements. It composes rigid transforms in mm and
shares each decoded body across its world placements. Occurrence IDs retain the path.

The reader matches RSe segment identifiers to registry types. It accepts assembly
bookkeeping records and empty carriers. It refuses a body named by an assembly
descriptor or present in the active assembly kernel. RSe version 8 metadata and bulk
streams use zlib or Zstd. Raw stream reads and expanded bytes share
`Limits.expanded_bytes` (128 MiB by default, capped at 128 MiB). The Zstd window is at
most 16 MiB. The SAB reader shares the writer's boundary decoder. It imports the
active solids, including analytic surfaces and supported cubic intersection trims.
The inventory records part parameter values, sketch IDs and feature IDs as read-only
evidence. Each framed record is independent. Transfers identify partial inventories,
unknown layouts and omitted assembly design records.
The fixed solids carry no feature replay, mates, appearance or design
verdicts. IAM placement tests use synthetic files. **0 native Inventor runs**.

The `inventor` feature of `feruscad-exchange` provides `export_inventor` alongside the fixed-solid
IPT path. `export_inventor` takes one rebuilt part in local coordinates and exports equations,
constrained XY sketches, pads, pockets, through holes, and named upright fillets and chamfers with
per-stage ShapeManager SAB readback.

- `EditableHistory` keeps all steps. `HistoryMode::Strict` refuses a part if any step would be lost
- A blind cut on the top of the first XY pad can start at a checked upper bound on stock height
  if no later pad adds material. The downward travel is `bound - stock height + depth`.
  The report records the bound. Edits in Inventor must stay within it
- `HistoryMode::AllowFixed` freezes the shortest checked prefix needed for top-face bosses, unbounded
  blind cuts, or through cuts over another editable pad or taller fixed base (`CheckedIntermediateSolid`),
  replaying later steps only with unique face or edge tags and recording the triggering cause on
  frozen steps. When replay is not possible, it writes and checks the exact final solid alone
  (`CheckedFixedSolid`)
- Document identity stays stable for a given model and part name across edits while revision
  identity changes with saved equations and geometry

The writer verifies the saved compound file and SAB states offline. There have been **0 native
Autodesk Inventor runs**. Opening and rebuilding the files in Inventor remain unverified.

## CADIR documents

With the `fusion` or `inventor` feature, the `cadir` module of `feruscad-exchange` translates a
`ParametricModel` and its rebuild to a validated CADIR document and back. Equations, primitive
profiles and the mates of flat assemblies stay editable. Each other step keeps its solid and is
reported as a loss of history. `CadirTranslationMode::Strict` refuses any such loss, and
`AllowLossy` returns the same list with the result.

Export imports its finished document and compares the two models by values, geometry, steps, places,
mates and order. What differs and is not yet a loss becomes one. A warning of the CADIR validator
about the document is a loss too.

The `primitive` module is the one definition of the boxes, cylinders, cones, spheres and tori that
both directions use. It reads a planned step by meaning: a plane by its origin and axes, and a size
as a sum of parameters. A dimension holds a number, a parameter or a negated parameter. A place holds
only numbers, so a box that is centred on a driven size keeps its solid. A dimension can use only the
parameters of its own scope, and parameters belong to the model, so they cannot drive a part of an
assembly. They are not copied into the scope of the part, because the copies could drift apart.

A CADIR size is above zero. An imported step checks that for a size from a parameter, where a pad
of its own would take a negative height.

A CADIR `Distance` has no sign, and the offset of a `Coincident` joint has one. The distance between
flat faces is such an offset, and the distance between axes is a `Distance`.

A CADIR design scope holds history, parameters or placed occurrences. A part with none of these
gets no scope of its own, and the scope that spans the part lists its body as one that no step
produces.

The stored solid and the stored placement decide about geometry. A primitive becomes editable only
when its rebuild has the same faces, edges and vertices as the stored solid. Facets do not count, as
they can lie elsewhere on the same surface. All mates are solved together, and they stay if every
occurrence keeps its stored place. If not, each mate is checked alone between its two occurrences.
The rest is split into groups that are connected through occurrences that can move, and each group is
solved on its own. A group that fails loses all its mates, also the valid ones, and the other groups
keep theirs. A group also fails if the solver, started from its own solution, ends at other places.
Otherwise the stored geometry stays and the step or mate is reported as a loss.

Literals come back as the numbers that were written. The `amount` module keeps formula constants in
FerusCAD units where CADIR can express them. It recovers a canonical value as the shortest decimal
that converts to it exactly. Two angles in degrees can share one value in radians, so such an angle
mate also carries its degrees in the native option `feruscad:degrees`.

A finished CADIR document sorts its records by identity as text. The identities hold zero-padded
numbers, so parts, occurrences, parameters and mates keep the order of the model. Import keeps
definitions without an occurrence when the document places at least one other part.

## FreeCAD documents

`export --fcstd` captures the whole model with `lower` or one definition with `lower_part` for
`--cad-part`. It applies the verified input values and compares each rebuilt solid with its nominal
body. The two FreeCAD writers share the verified assembly tree, labels, colors and body reports.
The editable writer checks the saved object types, variable values, expressions and sketch constraint
counts before the command stages any file. Editable solids need a recompute in FreeCAD.
With `--cad-history strict` a loss stops the export. With `allow-fixed` the SDK writes numeric
features and fixed surfaces for the same selection. The CLI keeps the body counts in `export.fcstd`
and reports editability, transfers and native verification separately in `export.fcstd_history`.

`Rebuilt::write` exports a named FreeCAD output with shared parameters in an App::VarSet. Expressions use the model's
storage units and supply millimetres at the consuming dimensions. Sketch constraints come from the model. Repeated
pockets retain their individual position formulas. A through pocket cuts on the specified side only. A blind pocket
keeps its length even if it reaches through the current stock.

`write_with_history(output, HistoryMode::Strict)` refuses a lost construction step, an unplaced definition, fixed
mates or a format without editable history. Requirements and their verdicts stay in FerusCAD. The default policy
checks a fixed prefix by reading its B-Rep and comparing body count, topology, bounds and volume. Later features
can use independent planes. A lost or ambiguous face or edge forces a new fixed prefix. If the intermediate check
fails, the writer checks the final body and refuses a failed check. The transfer report identifies each loss.
Occurrences share the same parameters, with separate FreeCAD bodies and static placements.

- Each `Solid` of the SDK carries a `History` beside its mesh: ready-made shapes, extruded and turned drawings, Booleans, moves, rounds and
  chamfers. The language calls the SDK, so it has the same. A step without a description is `Step::Fixed` with its surface and its name.
  Construction is authoritative. The SDK lowers each operation to export history when it records the result
- The history never decides about geometry. The mesh of the kernel is what gets checked, printed and measured.
  A drill translates to cylinder and cone cuts in the history that `write_fcstd` and `write_history` read. The tests compare what FreeCAD
  builds from it with that mesh and with exact volumes
- Moves go down to the sketches and ready-made shapes, because a feature of FreeCAD has no factor and no mirror. A part that starts from a
  drawing becomes a body of `PartDesign`, and any other one a tree of the `Part` workbench
- FreeCAD gives edges their numbers in the order in which Open CASCADE builds a solid. The numbers are known for a box and for a pad with
  one outline. Work on such edges goes ahead of cuts and joins that stay away from them, which gives the same solid. Any other
  round makes the surface fixed, because a guess could round another edge
- A Boolean with a fixed surface does not merge its seams (`Refine`). FreeCAD would also merge facets that lean a little against each other,
  and the solid breaks. An intersection of several is one of two after the other, as FreeCAD 1.0 joins all but the first
- Fixed FreeCAD shapes use the shared STEP recovery of closed shells. The B-Rep writer supplies parameter curves on curved faces,
  including both sides of a periodic seam. Bore rims meet at a single longitude. A trace must follow the space curve within the measured tolerance. If the remaining
  trims cannot close or a closed surface has only hole boundaries without a safe seam, the writer keeps that solid as flat faces.
  A fixed shape stays fixed in either form
- `feruscad_files::read_fcstd` reads a bounded snapshot. Each object owns its cache result. An absent shape, an absent entry and
  a non-solid object have separate states. A bad shape or a shape limit affects only its object. Archive and XML errors stop the read.
  When the conversion budget runs out, completed objects survive and remaining caches report a limit.
  Shared edges and corners use reduced location chains for identity. Only geometry uses the multiplied placement matrices.
  Only one enclosing frame can move an object. Membership in any number of organizational groups adds no transform. A saved root location replaces the local object placement before the enclosing part's placement
  applies. No feature runs and no verification survives

## Continuous motion certificates

The SDK asks the kernel for single-hull candidates. It can also search for planes between
full-depth convex prisms and chain slides and turns. `feruscad-check` replays all three
forms from the embedded geometry, with no dependency on the engine. It checks nonzero
facet area, balanced directed edges, triangle coverage and the entire product of sub-hulls.
Each plane must cover its span after accounting
for projected relative translation and the arc lengths of rotating vertices. The checker
carries the interval enclosure of each endpoint into the next segment in world coordinates.

Stationary contact has a separate witness. A supporting coordinate plane excludes penetration.
Two interval-enclosed barycentric points can bound a positive gap from above. For zero or
positive gaps, the checker can also use exact projections of two parallel facets or a vertex
and a level facet, then compare the axial distance exactly. None of these proofs establishes
mesh provenance or manufacturing tolerances. See [motion certificates](docs/motion-certificates.md).

## The language

Files end in `.fcad`. A model declares inputs with ranges and rules between them, builds with functions, and returns a `Design`.

- **Language design principle:** prefer syntax and behavior that agents already know from mainstream languages. Every
  departure from familiar syntax should eliminate a class of errors, improve verification, or make CAD operations
  substantially easier to express. Use this rule when reviewing new language features
- Unit literals (`2.5mm`, `30deg`, `2kg`), arithmetic with dimensions, named arguments, immutable bindings, local
  inference with types at function borders, records, closed variants with payloads, `match` that has to be complete,
  `Result` with `?`, bounded `for`, no recursion without a bound
- A type with a condition gives a scalar a nominal type. Checked code keeps the scalar in its existing kind. Construction and input
  conversion set the scalar as `value` in a frame of its own and evaluate the typed condition within the budget. Using it as a base
  value needs no conversion at runtime. Operations that compute a new scalar give a base type
- Solids, drawings and designs are opaque values. The states above are types of the language too
- Fonts and other files are declared inputs. Nothing else reaches outside
- Limits on steps, depth, memory, list lengths, triangles and time, each with a clear error
- An error has a code, a span, what was found, what was expected, and a hint. `--json` prints the same

The language classifies each build as a design, broken input rules, a definite refusal or an incomplete run.
The CLI and model tests use this result before verification. A model test that expects `holds` needs a holding
verdict for every answer. A check that the design waived still permits export.

### Checking input ranges

The language checker supplies evaluated input domains, guards and resolved SDK calls to the range search.
It records argument positions after overload selection and named argument binding. Model functions with the
same spelling have no SDK interval rule. A local `require` uses the built-in guard and failure propagation.
Top-level input rules still run before construction. It compiles the concrete
program once and runs it at each assignment. The SDK defines the range report and still verifies every geometry sample through
the same checks as a single build. The CLI owns budgets from the command line and presents the results.

Discrete products are visited one case at a time, with a compact remainder on each axis. Continuous boxes split at a representable
midpoint. Each shared boundary belongs to one box. The scalar pass bounds the closed hull of each box and rounds arithmetic outward,
so it also encloses the evaluator's rounded results. A denominator whose hull contains zero, an unbounded operation or an unsupported
expression gives no bound. A guard proven false describes the condition if reached, and a failed region needs a concrete witness.
For each axis the evaluator stores separate intervals for the attained minimum and maximum. Width is the
difference of those extrema. A translation shifts both. For a turn, the sine and cosine at the midpoint
are widened by the angular radius in radians and rounding error. This covers extrema inside the arc.
A projected box attains its corners. For a general solid only containment follows from that projection.

Round shapes use the kernel's chord limits of 0.01 mm per curved direction. The inner and outer radii bound
facet volumes by disks, frusta and balls. Polygon extrusion uses the absolute signed area. Volume bounds
include rounding of vertex positions and the sum of triangle determinants. A stretch scales the volume by
the absolute determinant. The box gap uses the greatest axis separation after assembly placement.

A union takes the hull and has volume between the larger volume and the sum. Intersection and difference
only give outer boxes. Their lower span can be zero. The intersection volume cannot exceed either operand.
The difference keeps at least the first volume less the second, clamped at zero. The kernel can merge
nearby vertices. Binary solid operations in the language check the same enclosure on their concrete
facets, with 0.0001 mm of position allowance and the corresponding box surface area times this distance
for volume, plus numerical error. A result outside this contract gives `unclear`.

A requirement in the returned design needs the original part binding. A new part with the same name cannot
inherit the bound. Modeled size and volume checks leave print layout and relief to the verifier.
The search probes the initial midpoint of a mixed condition before splitting and reuses a passing result
at a shared corner. The SDK separates interval conclusions, successful probes and isolated assignments.
Only exhaustive coverage of every region sets `all_proven`. A guard proof says what holds if reached.

### Model tests

A test is a checked declaration beside the inputs and functions, outside the evaluator's build steps. The checker validates
overrides with the same types and ranges as caller sizes. The test runner compiles the file once, then starts a new machine
and a fresh budget for every selected case. The budget wraps input reading, building, verification and measurement.

`feruscad ready` shares one set of case results across variants. A failed or unclear case blocks every export.
The verifier runs with all checks enabled and supplies stable answer IDs for expected refusals. An unknown verdict or
exhausted budget gives `NotClear`. An expected refusal requires a definite failure. Passing builds can also be checked
against volume and bounds intervals and the modeled relation between two assembled parts. These measurements use the
modeled bodies before plate layout, cuts into printable pieces and first-layer relief.

## Headless slicer integration

`slicer::OrcaSlicer::new` reads three named, flattened JSON profiles once. It requires
the matching preset type and a supported origin. The machine's `printable_area`
must describe a rectangular bed with its lower left corner at (0, 0). Both an
array and a comma-separated string give four corners in perimeter order. The filament
needs a positive finite `filament_density`. A process preset cannot disable
`gcode_label_objects`. The reader checks the
nozzle and filament dimensions, price, layer heights, wall count and infill
when present. OrcaSlicer interprets other settings. The measured printer stays part of the verified design.

`slicer::OrcaSlicer::open` also takes a 3MF project or sliced job of OrcaSlicer, and changes to single settings.
`slicer/orca-keys.txt` is the one table of what OrcaSlicer knows about its settings: the preset of each key, what the entries of its
list count, whether it may be empty, and whether it holds G-code or names a program. It comes from the source of one
version, which the file names. The split of a project into presets, `--set`, the report of scripts and
the hint for a mistyped key all read it. A key that it lacks goes to OrcaSlicer and into the report.
The table also has the names of earlier versions. Reading a preset or a change moves them to those of today, with the conversions of OrcaSlicer's
`handle_legacy` and in the same order, so no later code meets an older name. Only a value that OrcaSlicer leaves out keeps its
older name, until the job takes it out and reports it. A change with such a value is refused.

A project becomes one machine, one process and a list of filaments, each with the values of all its nozzle types
(`filament_self_index` says whose they are). Which of them a design gets depends on its slots, so every slice asks for a job with a
number of slots. A job picks the filaments first, then moves the process settings that count filaments to the slots, and applies the
changes of the caller last, so a change and its report mean the slots. Opening the settings applies the changes once without
slots, and refuses what no design could make right. When it is not clear which filament a slot gets, there is no job, and the error lists them.
Three profiles go the same way with one filament for all slots, and a file that no change touches stays as it is, byte by byte.
A search for the least cost scores each design with the price of its own job.

A project comes from elsewhere. `feruscad-files` reads two entries of it through the bounded archive reader that models use.
The split refuses more filaments than OrcaSlicer can have, and takes the copies of values for several filaments or slots from one bounded room.
Settings that start a program are refused unless the caller allows them or sets them. G-code goes only to
the printer, so it is reported and not refused. Three profiles are files that the caller chose one by one,
so their scripts run as before, without a report.

A text from a file or from the slicer is a `visible::ForeignText`. As a message it is one line with the code of each hidden character
and line break, and only serialization gives the text itself. Errors show paths and reasons the same way, and quote
each line that the slicer wrote behind a mark. The CLI escapes what JSON leaves raw.

A profile in the report has the SHA-256 of the file at its path. When OrcaSlicer gets other bytes than that file, a second digest identifies
them. The bytes of every run are those that were checked.

`OrcaSlicer::slice` takes a `Verified` and a duration. It compares the width and depth
of the profile bed with the verified printer bed before packing. OrcaSlicer can
silently omit parts outside its bed. The runner packs the same all-plate 3MF
as a first export, with no reference parts, pictures or writes to the export folder.
A temporary directory holds the project, profiles, process streams, outputs and
the slicer's own temporary folder.
Arrangement is off. Each plate needs G-code, loose or embedded in a sliced 3MF.
The reader matches each object number and name to the packed plate and requires
an extrusion move for every part. `gcode::Nozzle` of `feruscad-files`, which the
toolpath check uses too, decides what extrudes. OrcaSlicer writes `gcode_flavor`
behind the last move, so the reader goes through each file twice. Without a known
flavor, a move counts only when every firmware rule makes it extrude. Each plate
must have positive mass.
The CLI gives slicing and optimization a shared stop flag for interrupts, including
terminal hangups on Unix. Signals that the parent ignored stay ignored on Unix.
The Unix runner observes exit without reaping the
leader, so the process group ID stays reserved until the runner stops the whole
group. It reaps the child on every exit path. After reading any results it retries
directory removal for up to 1.5 seconds to allow AppImage mounts to detach.
If removal fails, the error names the directory. If an enclosing budget discards
the result, the runner also writes that error to standard error.
`slice_archive` gives the exported 3MF along with the estimate, read before the directory goes. The CLI replaces
the file of `--out` only then, and never one that it read.
The export and the child wait distinguish timeout from cancellation.
The runner keeps OrcaSlicer's refusal code, reason and the end of each output
stream even after a failed process exit.
The statistics reader shared with the Docker check supplies precise mass, duration
and support volume. G-code can supply missing measurements. An optional total
requires evidence for every plate. Unknown support use and unknown cost stay absent.
The reader takes the result code and reason before it interprets warnings.
Warnings retain their source and include the fields of profile substitutions.
A missing structured warning list is distinct from an
empty list. The reader skips copied settings in G-code. A profile price must be
positive to supply a cost. Slicing is opt-in and leaves `SolidEstimate` unchanged.

The same runner implements `SlicerCheck`. Its verdict covers completion of slicing
on all plates. It makes no strength or print-quality claim. An incomplete run gives
`NotClear`. Each successful evaluation keeps the structured estimate alongside the
hook verdict, so the report needs no second invocation.

## Automated design optimization

The language checks the model once and maps its declared inputs to the SDK's typed domains. The
SDK searches the default candidate, single-axis samples and a structured product grid. A bounded
pattern search reduces the step size around up to three scored feasible seeds. Candidate order and
tie resolution are deterministic. The evaluation and time limits apply across builds and checks.

Each candidate is built from its exact inputs. Print orientation is applied before making the
pieces and laying out the plates, with assembly transforms and explicit requirements retained.
`Design::verify` runs without exceptions before a candidate can become a finalist. A build or
check that ends before reaching a verdict stays unverified. Results keep the complete report and
any additional verdicts. A named strength requirement cannot hold without validated strength
evidence, regardless of the geometry or slicer result.

The built-in objectives use printed facet volume or height. The `Estimator` hook can supply a
print-time estimate, and the `SlicerCheck` hook can add a verdict and supply sliced mass and time
for the exact `Verified` build. Hook implementations receive the time remaining and must honor
it. The ranking uses a consistent measurement basis for each search. A timeout or a missing
sliced metric does not substitute a proxy when using the slicer for that objective. The result
keeps the metric basis and ends with a typed reason instead of certifying a global minimum.

## Comparing with the reference

A ported operation is done when its cases agree with the reference, its negative cases are refused for the same reason,
and an independent judge accepts the results. The same triangles are the aim where the method is the same. Where the method
is better on purpose, the volume, the bounds, the faces and the judge decide, and the difference is written down.

## Release

FerusCAD releases start at `0.1.0` and continue in the `0.x` series (`0.2.0`, `0.3.0`, and so on).

A tag such as `v0.1.0` makes a draft of a release on GitHub, and a person publishes it. Only then do crates.io and npm get it. `.github/workflows/release.yml` does the work with the
scripts in `release/`, which also run by hand from the root of the repository:

| Step | Does |
| --- | --- |
| `release/pack.sh TARGET SYSTEM` | builds the programs, and packs them with their papers into `target/pack` |
| `release/try.sh ARCHIVE FOLDER` | installs the archive as a user does, runs each program on the models, and leaves their files in a folder |
| `release/same.sh FOLDER` | compares these files with those of Linux x64, byte by byte, and names each one that differs |
| `release/sums.sh FOLDER` | writes `SHA256SUMS`, if there is one archive for each system |
| `release/draft.sh TAG FOLDER` | makes the draft, with the two installers in it. Only the workflow calls it, and only for a tag |
| `release/crates.sh [TAG]` | publishes the crates that crates.io does not have yet, each after those that it needs. With `DRY_RUN=1` it builds each one from its package and publishes none |

[npm/README.md](npm/README.md) says the same about the packages for npm.

To make one:

1. Run `node npm/scripts/npm.mjs version 0.2.0` at the root of the repository, which changes the version of all crates and packages, and write `release/notes.md` anew. Its first line is `# ` and that version, and a test refuses the text of
   another one
2. Get that commit onto master, and wait until its checks have passed. The workflow of the release does not repeat them
3. Start the workflow Release by hand on master. It publishes nothing, and keeps the archives with the run as `release` for 30 days. Try one
4. Tag the commit with `v` and the version, and push the tag. Another version in the tag stops the run before it builds
5. Look at the draft with its eight files, and publish it. The installers find it from then on. A version such as `0.2.0-rc.1` becomes a
   pre-release, which they only take by its name
6. Look at the jobs `publish-npm` and `publish-crates`, which begin then. If one stops halfway, run it again, or start the workflow by hand with the
   tag. What is out already stays as it is
7. Update the program on your own computer with the public installer. Check that a new terminal finds only this one and that `feruscad --version`
   shows the new version, then run `feruscad check` and `feruscad export` on a model

Both registries only trust a workflow for a name that they know, so the first version of each crate and package goes there by hand, and the two jobs
fail until it is there:

1. Check out the tag of the release that is out. `cargo login`, and `release/crates.sh v0.1.0`. crates.io takes five new names at once and then one in
   ten minutes, so it stops in between. Run it again until nothing is left
2. Tell crates.io about the workflow for each crate: the repository, `release.yml` and the environment `crates-io`
3. Do the same for npm, as [npm/README.md](npm/README.md#the-first-version) says
4. Make the environments `npm` and `crates-io` on GitHub, only for tags `v*`, and for master if somebody is to publish again by hand. A person who has
   to agree there is one more look before something goes out that nobody can take back

What a release promises, and what sees to it:

- **It runs on older systems.** The programs for Linux have the C library inside, those for Windows the library of the compiler, and those for macOS are
  built for version 11. `try.sh` looks into each program for that
- **The same bytes everywhere.** `try.sh` exports four models on each system. No archive is kept before all systems have made the same files
- **One export at a time.** Two into one folder must not mix. Windows locks no folders, so there an empty file in the temporary folder stands for each,
  and the run tests that on Windows itself
- **Packages that build by themselves.** A crate only has files of its own folder. What `cli` takes from `docs` and `models` is there through links,
  which `cargo package` turns into files. Each published crate keeps a copy of the repository `LICENSE`. The checks of every push verify that copy
  is packaged and build each crate from its package
- **One version.** `npm.mjs check-versions` looks at all crates, what they ask of each other, the lock files and the packages for npm
- **Licences.** The crate `release` reads what Cargo knows about each dependency, also those that only build or test. A licence that is not in its list,
  or that it cannot read, fails its test, and so the checks of every push. The list is in `crates/release/src/licence.rs`
- **Papers.** Each archive has `LICENSE`, `NOTICES.md`, `LICENSES.txt` with the text for each package that goes into a program, and
  `RUST-LIBRARY.html`, which the Rust project makes for its standard library. A package without the text of its licence stops the release until somebody
  puts it into `release/texts`, where that of the C library for Linux is
- **Data of others.** `NOTICES.md` beside this file is for what is no package. If a package that goes into a program has a licence for work of others in
  its folder, `NOTICES.md` has to have the whole licence text. Keep the same file in `crates/cli/NOTICES.md` for the published CLI crate. When there is
  no such work and `NOTICES.md` is absent, the run and the archive say so

No job has a right that it does not need: all read the repository, only the one that makes the draft may write, and only the two that publish can say to
npm and crates.io who they are. There are no secrets, no cache that another run could fill, and no actions but those of GitHub, each by its full hash. Nothing is signed, since that needs keys.

The names of the product and its programs are in `release/names.sh` for all scripts but `release/install.sh` and `release/install.ps1`, which people run
without the rest and which have their own at the top, and those of `npm/`.
