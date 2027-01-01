# The project file

A `.ferus` file contains a whole design: the `.fcad` source, the parametric model with its sketches, mates and requirements, notes about the
printer and the material, finished files such as STEP, and the verdicts about the requirements. Anyone who opens it gets the same
design, can change it, and sees which verdicts are still valid.

The crate `feruscad-project` in this workspace reads and writes it. It is not on crates.io yet, and the `feruscad` command does not support it
yet.

```rust
use std::collections::{BTreeMap, BTreeSet};

use feruscad_project::{
    Project, ProjectParts, Sources, Verdict, VerdictDraft, open_project_bytes, save_project_bytes,
};

let source = std::fs::read("bracket.fcad")?;
let project = Project::new(ProjectParts {
    sources: Sources::new("bracket.fcad".parse()?, [("bracket.fcad".parse()?, source)])?,
    // a rebuilt model includes the answers that a rebuild can measure
    model: model.rebuild()?.model().clone(),
    imports: BTreeMap::new(),
    metadata: BTreeMap::new(),
})?;
let project = project.with_verdict(VerdictDraft {
    requirements: BTreeSet::from(["holds_the_load".parse()?]),
    by: "bench 2.1".into(),
    settings: "50 N for 60 s".into(),
    artifacts: BTreeSet::new(),
    verdict: Verdict::Holds,
})?;
let saved = save_project_bytes(&project)?;

let opened = open_project_bytes(&saved.bytes)?;
if !opened.report.is_clean() {
    for own in opened.report.invalidated() {
        println!("{:?} has to be checked again: {:?}", own.requirements, own.standing);
    }
}
```

`save_project` and `open_project` do the same with a file. They are not available on `wasm32`, where only the functions for bytes are.

## What is in the archive

The file is a zip archive.

| entry | contents |
|---|---|
| `manifest.json` | the format, its version, the source file that the design starts from, and every other entry with its role, length and SHA-256 |
| `source/…` | the `.fcad` files under the names by which they include each other |
| `model.json` | the parametric model |
| `ledger.json` | what could not be stored unchanged in the model or in a finished file |
| `verifications.json` | the verdicts, each with the digests of what was checked |
| `metadata/…` | notes: `printer`, `material` or `note` |
| `imports/…` | STEP files of parts that start from a finished solid |
| `solids/<sha256>.mesh` | the triangles of such a solid without a STEP file |
| `artifacts/…` | finished files, each with its format, its purpose (`exchange`, `production` or `preview`), and the source and model that it was made from |

The same project always produces the same bytes, on every system. The entries are sorted by name, have the time 1980-01-01, and are stored
uncompressed, because compressed bytes would depend on the version of the compressor. JSON has a fixed field order and stores numbers without loss of precision. A reader accepts
compressed entries as well, so an archive can be unpacked, changed and packed again with any zip program.

### The manifest

```json
{
  "format": "feruscad.project",
  "version": 1,
  "entry": "bracket.fcad",
  "model_made_from": "<sha256 over the source>",
  "members": [
    { "path": "model.json", "role": "model", "bytes": 21034, "sha256": "<sha256>" },
    { "path": "source/bracket.fcad", "role": "source", "bytes": 812, "sha256": "<sha256>" },
    {
      "path": "artifacts/bracket.step",
      "role": {
        "artifact": {
          "format": "step",
          "purpose": "exchange",
          "made_from": { "source": "<sha256>", "model": "<sha256>" }
        }
      },
      "bytes": 90211,
      "sha256": "<sha256>"
    }
  ]
}
```

A role has to match its folder. The other roles are `ledger`, `verifications`, `import`, `mesh` and `{"metadata": "printer"}`.

## The model

`model.json` has all of a `ParametricModel` except its verdicts: `parameters`, `parts` with their steps, `occurrences`, `mates`,
`requirements`, `outputs`, their `ids` and optional assembly fields. A formula is a list in postfix order, so `width / 2` is

```json
[{ "parameter": "width" }, { "value": { "amount": 2.0 } }, "over"]
```

A value has its amount in the stored unit, which is mm, degrees, tonnes, seconds and kelvin, with the exponents of its unit such as
`"length": 1`. The operators are `plus`, `minus`, `times`, `over`, `minimum`, `maximum`, `negative`, `absolute`, `squared`, `sin`, `cos`, `tan`, `sqrt`, `floor` and `positive_length`.
The three trigonometric operations take an angle and return a number. A square root takes a
nonnegative value with even unit exponents and halves each exponent. For example, the
square root of an area is a length, and the square root of a squared angle is an angle.
Sketches keep their point definitions, constraints and loop orientation. Each rule is an object
with a single key, for example `{"midpoint":{"point":"m","a":"p","b":"q"}}`. Point references
are names. An `offset` is a signed length formula and a `radius` is a positive length formula.

| Rule | Fields | Meaning |
| --- | --- | --- |
| `distance_x` | `a`, `b`, `offset` | Horizontal coordinate of b minus that of a |
| `distance_y` | `a`, `b`, `offset` | Vertical coordinate of b minus that of a |
| `parallel` | `a`, `b`, `c`, `d` | Lines ab and cd are parallel in either direction |
| `perpendicular` | `a`, `b`, `c`, `d` | Lines ab and cd meet at a right angle |
| `midpoint` | `point`, `a`, `b` | Point halfway between a and b |
| `symmetric` | `a`, `b`, `axis_a`, `axis_b` | Reflection of a across the named axis gives b |
| `point_on_circle` | `point`, `center`, `radius` | Point on the circle |
| `tangent_line_circle` | `a`, `b`, `center`, `radius` | The infinite line ab touches the circle. The saved `near` positions of a, b and the center select the side across parameter edits. A center on the line selects the left of directed ab. |

Plane and face offsets are
stored on the support itself (legacy `sketch.offset` fields are still accepted on read and migrated
onto the plane or face support). A `pad` or `pocket` uses a sketch on a plane (`plane`), a flat face
(`face`), or an offset plane parallel to a flat face (`face_offset` with `face` and `offset`).
Datum planes (`on`) use either a short canonical plane name (`"xy"`, `"xz"`, `"yz"`, `"yx"`, `"zx"`,
`"zy"`), `{"canonical": {"plane": ..., "offset": ...}}` for an offset canonical plane, or
`{"facing": {"origin": [x, y, z], "normal": ..., "x": ...}}` for a general parametric frame whose
directions are `{"cardinal": "pos_x" | ...}` or `{"vector": [x, y, z]}`. Pockets keep the direction
of a finite cut or an explicit through cut. Requirements can also measure the final size or volume.

An `axial` plane stores the origin and a vector normal for a cylinder between two points.
Pad and prism heights are signed. The start cap stays on the sketch plane. A negative
height puts the end cap on the opposite side of the plane from its normal.
The unary `floor` operation takes a plain number and returns the next whole number at or below it.
The unary `positive_length` operation preserves a length and rejects zero or negative values.
Box and cylinder heights use it for both stock and Boolean tools.

A round pocket can store its depth as `{"drill": null}` for a hole through the entire
axis, or `{"drill": <formula>}` for a blind hole. The sketch must contain one circle.
The drill points against the support normal. The through drill can start anywhere on
the axis. A blind drill must enter the stock at the mouth, even after a change in pad direction.

A `threaded_rod` or `thread_cutter` with other flats, depth or ends than an ISO thread has a `profile`:
`{"crest": <formula>, "root": <formula>, "depth": <formula>, "lead_in": false}`. The flats are shares of
the pitch. Without a `depth` the flanks meet at 60 degrees. A thread without a `profile` has a
crest of 0.125, a root of 0.25 and a lead-in at both ends.

A drill with a head is `{"headed_drill": {"depth": ..., "head": ...}}`. The depth is `null` or a
formula as above, and has to be there. The head is one of these:

- `{"counterbore": {"radius": <formula>, "depth": <formula>}}` for a flat step
- `{"countersink": {"radius": <formula>, "angle": <formula>}}` for a cone, with its radius at the
  surface and its full angle

The head is cut where the drill enters the stock. It must be wider than the hole, and in a blind
hole it cannot extend below the floor. The angle must be from 10 to 170 degrees. A plain drill
keeps the short form without a head. The stock must reach the edge of the head at the mouth on at
least one side. A rebuild refuses a head that would be truncated or lost, for example after an edit
makes the plate thinner below a fixed sketch, or a boss narrower than the head.

A `rounded_rectangle` loop has a center point key and length formulas for width, height
and radius. The radius must be nonnegative and its diameter less than both side lengths.

A `move` step transforms the current solid. A part can also store an optional `print` transform
that changes only its orientation and position for printing. Both use `translate` with three
length formulas, `rotate_axis` with a signed cardinal axis and angle formula, or `compose`
with a list of transforms applied in order.

### Nested assemblies

Empty `subassemblies`, `nested_occurrences` and `couplings` lists are omitted. Each definition in
`subassemblies` has a name, local occurrences and optional mates and couplings. A root instance in
`nested_occurrences` or a child in a definition targets a part or another definition. Its placement
is static or uses translation formulas and an optional cardinal-axis rotation. Only immediate part
children named by local mates may set `is_held` to false. Root instances and subassembly instances
always keep their authored pose.

A coupling names occurrences relative to its scope with slash-separated paths such as
`drive/stage/pinion`. Rules include gear ratios, rack and pinion, screws, rigid groups and
linear or angular motion limits. Cycles are refused. A path can enter at most 32 definitions.
Expansion permits 65,536 items in total, counting occurrences (including subassembly instances),
local mates and couplings. Every use of a definition counts its contents again.

### Requirements between parts

Three checks of a requirement compare whole parts at their final positions, with all of their bodies:

```json
{ "clearance": { "between": ["base", "lid"], "gap": <formula>, "within": <formula>, "pulled": [<x>, <y>, <z>] } }
{ "rests_on": { "upper": "lid", "lower": "base", "down": { "cardinal": "neg_z" }, "within": <formula> } }
{ "assembly_order": { "base": ["base"], "steps": [{ "part": "lid", "approach": { "cardinal": "neg_z" }, "distance": <formula> }] } }
```

- `clearance` requires a gap that differs from `gap` by at most `within`, where `gap` is larger than
  `within`. The optional `pulled` shifts the second part before the gap is measured
- `rests_on` requires the upper part to meet the lower one after a move of at most `within` along
  `down`. Parts that overlap, or that touch on so many sides that an overlap
  cannot be ruled out, fail
- `assembly_order` starts with the parts in `base`. Each step moves its part in a straight line
  along `approach` over `distance` to its final position, past the parts that are already there

Checks use flat occurrence names. With no occurrences they use part names. A rebuild refuses
placed checks when there are only nested occurrences. An
unknown name, or one that a check lists twice, is refused, as is an order without a base or without
steps. A meaningless value, such as a negative `within`, fails the requirement when the
model is rebuilt.

For parts that never go together, `model.json` can store one `independent_parts` declaration
with a nonempty reason in place of an assembly order. It stays declared across edits.
Rebuilding adds no entry for it to `verifications.json`, and an outside verdict cannot cover it.

### Bodies and construction steps

A single-body part whose body has the same name as the part writes its `first` step and ordered
`then` list directly on the part. A multi-body part (or a single-body part whose body has a distinct
name) writes a `bodies` array instead, where each entry has its own `name`, `first` step and `then`
list in authored order. A free Boolean step stores its tool under `work.join`, `work.cut` or
`work.common` (intersection). A `prism` tool stores its plane, sketch and finite height. A
`construction` tool has a name, its own first pad and a list of later steps. These can include
further Boolean tools. The receiving step uses the result of the entire chain. Each nested
`construction` counts as one level. A `prism` and successive steps at the same level do not add
nesting.

Before a project accepts a model, the model is written, read back and compared with the original. One that does not survive the round trip unchanged is
refused with `NotPortable`, and never saved with something missing.

### IDs

Every parameter, part, body, step (`features`), sketch, flat occurrence, flat mate, requirement and output has an ID such as `param-2`. It stays through every
change and every new name. Nested instances use `OccurrencePath` addresses. Definitions, nested
instances, local mates and couplings have no persistent IDs. `ids` has a table for each of the nine kinds:

```json
{
  "ids": {
    "parameters": { "next": 3, "entries": [["thick", 2], ["width", 1]] },
    "parts": { "next": 2, "entries": [["plate", 1]] },
    "bodies": { "next": 2, "entries": [[["plate", "plate"], 1]] },
    "features": { "next": 4, "entries": [[["plate", "plate", "base"], 1], [["plate", "plate", "hole"], 3]] },
    "sketches": { "next": 3, "entries": [[["plate", "plate", "base"], 1], [["plate", "plate", "hole"], 2]] },
    "occurrences": { "next": 1, "entries": [] },
    "mates": { "next": 1, "entries": [] },
    "requirements": { "next": 1, "entries": [] },
    "outputs": { "next": 1, "entries": [] }
  }
}
```

A part that a choice switches has IDs for the bodies and steps of all its definitions. A body or a step with the same name in several
definitions is one thing with one ID. So no ID changes when another label is selected and then the first one again.

A body is a pair of part and body, and a step or its sketch a triple of part, body and step. `next` is the ID of the next new thing of that
kind. It never goes back, so the ID of something that is gone never means something else. In the example, step 2 is gone.

An ID has to be at least 1 and below `next`, which is at most 2147483648. A project with another one, with one ID or one name twice in a table,
or with an ID for something that is not in the model is refused. Something without an ID gets the next new one.

An archive from before IDs were stored has no `ids`. It still opens, and its things are numbered in the order in which they are in the file.
Saving it as it is does not change `model.json`, because its verdicts and finished files are bound to the digest of that file. The first change to
the model stores the IDs. Everything else in an archive, such as the ledger, refers to things by name.

A reference to a face or an edge, `FaceRef` or `EdgeRef` of `feruscad_files::parametric`, holds IDs and not names, and can be stored as JSON, for
example in a note of the project. Grid copies store their zero-based row and column in
`source.grid`. Older references with only a copy number cannot identify a grid cell reliably and resolve as lost.

## Imported solids

A part or named body that starts from a finished solid needs a source that reproduces exactly the same solid:

- the STEP file that it came from, with the number of the body and the tolerance of the facets on round faces. This keeps exact round
  faces
- without a file, the triangles and the names of the faces. That is sufficient only for a solid that never had more, such as one from an STL file

Solids are matched per `(part, body)`, so both single-body parts with distinct body names and
multi-body parts can carry imported STEP or mesh solids. Use `Project::new_with_body_imports`,
`Project::with_model_body_imports`, and `Project::body_imports` when supplying or inspecting STEP
imports for a part with several imported bodies (`Project::new` and `Project::with_model` refuse
part-keyed imports on such parts with `NotPortable::MultipleImportedBodies`). Any other solid is
refused. `with_portable_solids` makes a model that keeps only triangles and names, and records the loss
in a note. It is a different model, so its requirements are unchecked.

A mesh starts with `FCMESH1` and a line feed. Then come the counts of points, triangles and names (at most 65,536 names), three 64-bit
floats for each point, three point indices for each triangle, and for each name its text, its part tag (`0` whole feature, `1` start,
`2` end, or `3` side followed by `n` and `of`), and its triangles, each list preceded by its count. Counts and indices have 32 bits, in
little-endian order.

### The ledger

Each entry records which information (`what`) about which item (`of`) came from which source (`origin`), what happened to it (`outcome`) and `why`, in the
terms of the [history](history.md) of a part. `model` has the entries about the model. An imported solid without steps or sketches gets
no entry for that, because the model itself shows it. `artifacts` has the entries of each finished file.

For a single-body part whose body matches the part name, `of` uses `{"part": "<part>"}`,
`{"sketch": {"part": "<part>", "step": "<step>"}}` and
`{"feature": {"part": "<part>", "step": "<step>"}}`. For a multi-body part or a body whose name
differs from its part, `of` uses `{"body": {"part": "<part>", "body": "<body_name>"}}` and includes
`"body": "<body_name>"` on `sketch` and `feature` entries. `{"component": "<part>"}` is the part itself, whatever bodies it has.

## When a verdict counts

A verdict has the digests of what was checked:

| field | digest over |
|---|---|
| `source_digest` | the names and the bytes of all source files, and which one is the entry point |
| `model_digest` | the bytes of `model.json`, which includes the digests of the imported solids |
| `geometry` | the names, formats and bytes of the finished files that were checked. `null` if only the model was |
| `check_inputs_digest` | the settings of the check, the requirements that it covers, and the names, kinds and bytes of all notes |

It also has the names of the requirements, who checked them (`rebuild` or `{"outside": "<name>"}`), the settings, and the answer.

The archive never states that a verdict is still valid. This is computed from the current bytes on every query. If one digest
differs, the verdict is `Invalidated`, with every reason:

| what changed | effect on the verdicts |
|---|---|
| a byte or a name in the source | all are invalidated |
| a byte of `model.json`, including whitespace | all are invalidated |
| a note, or a missing one | all are invalidated |
| a finished file, or a missing one | those about this file are invalidated |
| `verifications.json` | all are revoked, because it cannot be determined which one was changed. They stay revoked after the project is saved again |
| the model, after the answer and before it was added to a project | that answer is revoked, with the change that caused it |

### After an edit

An invalidated verdict stays in the project, so the earlier result and the need to check it again remain visible. `Project::rechecked` re-measures
everything that a rebuild can measure. Changing source, model or check inputs invalidates the answers even if an undo restores the exact
bytes. After `with_model`, use `rechecked` for measurements and `with_verdict` for new outside answers.

A rebuild never changes an external verdict, neither an old one nor a newer one with its settings. A model can bring external claims
only into a new project, where they have to refer to the source and the notes that it starts with. Removing or replacing a checked file
revokes the answers about it. Other answers are unaffected.

When the source changes, the model and the finished files still belong to the previous source. The project reports this, and accepts no verdict and
no finished file until `with_model` provides the model of the new source.

A verdict is only as reliable as its source. Only `Design::verify` of the SDK makes a design `Verified`, and it accepts no answer from
a project.

## Fields of the reopen report

`open_project_bytes` returns the project and a `ReopenReport`:

- `altered`: entries whose bytes differ from the manifest. The project has them as they are now
- `artifacts`: each finished file, and whether it is `Fresh`, `Stale` because it was made from another design, `Altered`, `Damaged` or
  `Missing`. The last three are not in the project
- `missing_metadata`: notes that are missing
- `unlisted`: files that the manifest does not name. They are not in the project
- `unplaced_notes`: entries of the ledger about items that the model does not have
- `is_model_behind_source`
- `verifications`: each verdict and whether it is still valid
- `archive`: the digest of the whole file

`is_clean` is true when none of these problems exist.

The digests detect accidental and manual changes. They are not a signature: an attacker can write a false verdict with
the right digests. To rule that out, store the digest of the archive separately and compare it with `archive`.

If the source, `model.json`, `ledger.json`, `verifications.json`, or an imported solid that exactly matches the one named by the model is missing, opening the
archive returns an error instead of a project.

## What is refused

Archives from untrusted sources can be opened safely. All sizes are checked before anything is unpacked, and again during unpacking. The standard limits
apply to saving too, so every saved archive can be opened.

| limit | standard |
|---|---|
| the archive | 512 MiB |
| all entries unpacked | 1 GiB |
| one entry | 512 MiB |
| one entry with JSON | 32 MiB |
| entries | 4096 |
| expansion of an entry of more than 1 MiB, or of all together | 200 times |
| nesting depth of a formula | 256 |
| length of a chain of dependent parameters | 256 |
| nested Boolean tool constructions | 8 |

These are refused as well:

- names with `..`, `\`, a drive, a root, an empty part, control characters, a Windows device name, or more than 200 bytes
- two entries with the same name, including names that differ only in capitalization
- entries that share their bytes, links, and password-protected entries
- an entry whose length or checksum differs from the archive's record. Only a finished file may be damaged, and is then omitted
- unknown fields, and numbers that are not finite

Reading the STEP file of an imported solid builds the solid. A program that opens untrusted archives should set a time limit with the `Budget`
of the kernel.

## Versions

`version` changes whenever an older reader would misinterpret a file. A reader accepts only the versions that it knows, and refuses others
with their number before it reads anything else.

A new optional field or a new kind of step keeps the version. An older reader refuses a file that uses it, and never skips the field. A
missing field means what a file meant before the field existed.

`face_offset` is the exception. Versions 0.3.0 and 0.4.0 of `feruscad-project` ignore an unknown field inside it, so a new field there needs
a new version.

An older reader can also refuse a file without any new field, if it does not allow what a field holds. Version 0.4.0 allows `ids` only for
the selected definition of a part. It refuses a file with an ID for a body or a step that only another definition has, and names it.
