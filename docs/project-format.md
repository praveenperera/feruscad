# The project file

A `.ferus` file holds a whole design: the `.fcad` source, the parametric model with its sketches, mates and requirements, notes about the
printer and the material, finished files such as STEP, and the verdicts about the requirements. Whoever opens it gets the same design
again, can change it, and learns which verdicts still count.

The crate `feruscad-project` in this workspace reads and writes it. It is not on crates.io yet, and the command `feruscad` does not know it
yet.

```rust
use std::collections::{BTreeMap, BTreeSet};

use feruscad_project::{
    Project, ProjectParts, Sources, Verdict, VerdictDraft, open_project_bytes, save_project_bytes,
};

let source = std::fs::read("bracket.fcad")?;
let project = Project::new(ProjectParts {
    sources: Sources::new("bracket.fcad".parse()?, [("bracket.fcad".parse()?, source)])?,
    // a model after a rebuild brings the answers to what a rebuild can measure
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

`save_project` and `open_project` do the same with a file. They are not there on `wasm32`, where the functions for bytes are.

## What is in the archive

The file is a zip archive.

| entry | holds |
|---|---|
| `manifest.json` | the format, its version, the source file that the design starts from, and every other entry with its role, length and SHA-256 |
| `source/…` | the `.fcad` files under the names by which they include each other |
| `model.json` | the parametric model |
| `ledger.json` | what did not get into the model or into a finished file as it was |
| `verifications.json` | the verdicts, each with the digests of what was checked |
| `metadata/…` | notes: `printer`, `material` or `note` |
| `imports/…` | STEP files of parts that start from a finished solid |
| `solids/<sha256>.mesh` | the triangles of such a solid without a STEP file |
| `artifacts/…` | finished files, each with its format, its purpose (`exchange`, `production` or `preview`), and the source and model that it was made from |

The same project gives the same bytes on every system. The entries are sorted by name, have the time 1980-01-01, and are stored without
packing, as packed bytes would depend on the version of the packer. JSON has one order of fields and every bit of a number. A reader takes
packed entries as well, so an archive can be unpacked, changed and packed again with any zip program.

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

A role has to fit its folder. The other roles are `ledger`, `verifications`, `import`, `mesh` and `{"metadata": "printer"}`.

## The model

`model.json` has all of a `ParametricModel` but its verdicts: `parameters`, `parts` with their steps, `occurrences`, `mates`,
`requirements` and `outputs`. A formula is a list in postfix order, so `width / 2` is

```json
[{ "parameter": "width" }, { "value": { "amount": 2.0 } }, "over"]
```

A value has its amount in the stored unit, which is mm, degrees, tonnes, seconds and kelvin, with the exponents of its unit such as
`"length": 1`. The signs are `plus`, `minus`, `times`, `over`, `minimum`, `maximum`, `negative`, `absolute`, `squared`, `sin`, `cos`, `tan`, `sqrt` and `positive_length`.
The three trigonometric operations take an angle and return a number. A square root takes a
nonnegative value with even unit exponents and halves each exponent. For example, the
square root of an area is a length, and the square root of a squared angle is an angle.
Sketches keep their point definitions, constraints and loop orientation. Plane and face offsets are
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
The unary `positive_length` operation preserves a length and rejects zero or negative values.
Box and cylinder heights use it for both stock and Boolean tools.

A round pocket can store its depth as `{"drill": null}` for a hole through the entire
axis, or `{"drill": <formula>}` for a blind hole. The sketch must contain one circle.
The drill points against the support normal. The through drill can start anywhere on
the axis. A blind drill must enter the stock at the mouth, even after a change in pad direction.

A drill with a head is `{"headed_drill": {"depth": ..., "head": ...}}`. The depth is `null` or a
formula as above, and has to be there. The head is one of these:

- `{"counterbore": {"radius": <formula>, "depth": <formula>}}` for a flat step
- `{"countersink": {"radius": <formula>, "angle": <formula>}}` for a cone, with its radius at the
  surface and its full angle

The head is cut where the drill enters the stock. It must be wider than the hole, and in a blind
hole it cannot reach below the floor. An angle has to be from 10 to 170 degrees. A plain drill
keeps the short text without a head. The stock has to reach the edge of the head at the mouth, at
least on one side. A rebuild refuses a head that would be cut short or lost, such as after an edit
makes the plate thinner below a fixed sketch, or a boss narrower than the head.

A `rounded_rectangle` loop has a center point key and length formulas for width, height
and radius. The radius must be nonnegative and its diameter less than both side lengths.

A `move` step transforms the current solid. A part can also store an optional `print` transform
that changes only its orientation and position for printing. Both use `translate` with three
length formulas, `rotate_axis` with a signed cardinal axis and angle formula, or `compose`
with a list of transforms applied in order.

Three checks of a requirement compare whole parts at their final places, with all of their bodies:

```json
{ "clearance": { "between": ["base", "lid"], "gap": <formula>, "within": <formula>, "pulled": [<x>, <y>, <z>] } }
{ "rests_on": { "upper": "lid", "lower": "base", "down": { "cardinal": "neg_z" }, "within": <formula> } }
{ "assembly_order": { "base": ["base"], "steps": [{ "part": "lid", "approach": { "cardinal": "neg_z" }, "distance": <formula> }] } }
```

- `clearance` wants a gap that differs from `gap` by at most `within`, where `gap` is larger than
  `within`. The optional `pulled` shifts the second part before the gap is measured
- `rests_on` wants the upper part to meet the lower one after a way of at most `within` along
  `down`. Parts that overlap, or that touch on so many sides that an overlap
  cannot be ruled out, fail
- `assembly_order` starts with the parts in `base`. Each step moves its part in a straight line
  along `approach` over `distance` to its final place, past the parts that are there by then

The names are those of the occurrences. In a model without any, they are the names of the parts. A
name that is unknown or that a check has twice is refused, as is an order without a base or without
steps. A size that proves nothing, such as a negative `within`, fails the requirement when the
model is rebuilt.

A single-body part whose body has the same name as the part writes its `first` step and ordered
`then` list directly on the part. A multi-body part (or a single-body part whose body has a distinct
name) writes a `bodies` array instead, where each entry has its own `name`, `first` step and `then`
list in authored order. A free Boolean step stores its tool under `work.join`, `work.cut` or
`work.common` (intersection). A `prism` tool stores its plane, sketch and finite height. A
`construction` tool has a name, its own first pad and a list of later steps. These can include
further Boolean tools. The receiving step uses the result of the entire chain. Each nested
`construction` counts as one level. A `prism` and successive steps at the same level do not add
nesting.

A model is written, read back and compared with the first one before a project takes it. One that would come back in any other way is
refused with `NotPortable`, and never saved with something missing.

The number in an id such as `param-2` belongs to one model in memory. A model that is opened counts anew, so the archive names everything by
its name.

## Imported solids

A part or named body that starts from a finished solid needs something from which the very same solid comes back:

- the STEP file that it came from, with the number of the body and how closely the facets followed the round faces. This keeps exact round
  faces
- without a file, the triangles and the names of the faces. That is enough only for a solid that never had more, such as one from an STL file

Solids are matched per `(part, body)`, so both single-body parts with distinct body names and
multi-body parts can carry imported STEP or mesh solids. Use `Project::new_with_body_imports`,
`Project::with_model_body_imports`, and `Project::body_imports` when supplying or inspecting STEP
imports for a part with several imported bodies (`Project::new` and `Project::with_model` refuse
part-keyed imports on such parts with `NotPortable::MultipleImportedBodies`). Any other solid is
refused. `with_portable_solids` makes a model that keeps only triangles and names, and writes a note
about the loss into it. It is another model, so its requirements are unchecked.

A mesh starts with `FCMESH1` and a line feed. Then come the counts of points, triangles and names (at most 65,536 names), three 64-bit
floats for each point, three point numbers for each triangle, and for each name its text, its part tag (`0` whole feature, `1` start,
`2` end, or `3` side followed by `n` and `of`), and its triangles with their counts in front. Counts and numbers have 32 bits, and the
lowest byte comes first.

### The ledger

Each entry says which knowledge (`what`) about which thing (`of`) came from where (`origin`), what became of it (`outcome`) and `why`, in the
words of the [history](history.md) of a part. `model` has the entries about the model. That an imported solid has no steps or sketches is
left out, as the model itself says so. `artifacts` has the entries of each finished file.

For a single-body part whose body matches the part name, `of` uses `{"part": "<part>"}`,
`{"sketch": {"part": "<part>", "step": "<step>"}}` and
`{"feature": {"part": "<part>", "step": "<step>"}}`. For a multi-body part or a body whose name
differs from its part, `of` uses `{"body": {"part": "<part>", "body": "<body_name>"}}` and includes
`"body": "<body_name>"` on `sketch` and `feature` entries.

## When a verdict counts

A verdict has the digests of what was checked:

| field | digest over |
|---|---|
| `source_digest` | the names and the bytes of all source files, and which one is the first |
| `model_digest` | the bytes of `model.json`, which has the digests of the imported solids in it |
| `geometry` | the names, formats and bytes of the finished files that were checked. `null` if only the model was |
| `check_inputs_digest` | the settings of the check, the requirements that it is about, and the names, kinds and bytes of all notes |

It also has the names of the requirements, who checked them (`rebuild` or `{"outside": "<name>"}`), the settings, and the answer.

The archive never says that a verdict still counts. Each time somebody asks, that is worked out from the bytes that are there. If one digest
differs, the verdict is `Invalidated`, with every reason:

| what changed | what becomes of the verdicts |
|---|---|
| a byte or a name in the source | all are invalidated |
| a byte of `model.json`, also a blank | all are invalidated |
| a note, or one that is gone | all are invalidated |
| a finished file, or one that is gone | those about this file are invalidated |
| `verifications.json` | all are revoked, as nobody can tell which one was changed. They stay so after the project is saved again |
| the model, after the answer and before it got into a project | that answer is revoked, with the change that did it |

### After an edit

An invalidated verdict stays in the project, so a person sees what was known and has to be checked again. `Project::rechecked` looks anew at
all that a rebuild can measure. Changing source, model or check inputs invalidates the answers even if an undo restores the exact
bytes. After `with_model`, use `rechecked` for measurements and `with_verdict` for new outside answers.

A rebuild never changes a verdict from outside, neither an old one nor a newer one with its settings. A model can bring claims from outside
only into a new project, where they have to be about the source and the notes that it starts with. Removing or replacing a checked file
revokes the answers about it. Other answers keep their standing.

When the source changes, the model and the finished files are still those of the source before. The project says so, and takes no verdict and
no finished file until `with_model` brings the model of the new source.

A verdict is as good as the word of whoever gave it. Only `Design::verify` of the SDK makes a design `Verified`, and it takes no answer from
a project.

## What the report says

`open_project_bytes` gives the project and a `ReopenReport`:

- `altered`: entries with other bytes than the manifest says. The project has them as they are now
- `artifacts`: each finished file, and whether it is `Fresh`, `Stale` because it was made from another design, `Altered`, `Damaged` or
  `Missing`. The last three are not in the project
- `missing_metadata`: notes that are gone
- `unlisted`: files that the manifest does not name. They are not in the project
- `unplaced_notes`: entries of the ledger about things that the model does not have
- `is_model_behind_source`
- `verifications`: each verdict with whether it counts
- `archive`: the digest of the whole file

`is_clean` is true when nothing of that is wrong.

The digests show what changed by accident or by hand. They are no signature: somebody who wants to deceive can write a false verdict with
the right digests. Whoever has to exclude that keeps the digest of the archive somewhere else and compares it with `archive`.

Without its source, `model.json`, `ledger.json`, `verifications.json`, or an imported solid that is exactly the one that the model names, an
archive gives no project but an error.

## What is refused

Nobody has to trust an archive to open it. All sizes are checked before anything is unpacked, and again while it is. The standard limits
hold for saving too, so what was saved can be opened.

| limit | standard |
|---|---|
| the archive | 512 MiB |
| all entries unpacked | 1 GiB |
| one entry | 512 MiB |
| one entry with JSON | 32 MiB |
| entries | 4096 |
| growth of an entry of more than 1 MiB, or of all together | 200 times |
| steps of a formula inside of each other | 256 |
| parameters that need each other in a row | 256 |
| nested Boolean tool constructions | 8 |

These are refused as well:

- names with `..`, `\`, a drive, a root, an empty part, control characters, a device of Windows, or more than 200 bytes
- two entries with one name, also if only capital letters tell them apart
- entries that share their bytes, links, and entries behind a password
- an entry with another length or checksum than the archive says. Only a finished file may be damaged, and is then left out
- fields that the format does not have, and numbers that are not finite

Reading the STEP file of an imported solid builds the solid. A program that opens archives of strangers sets a time limit with the `Budget`
of the kernel.

## Versions

`version` changes whenever an older reader would misunderstand a file. A reader takes only the versions that it knows, and refuses others
with their number before it looks at anything else. A new field needs a new version too, as unknown fields are refused.
