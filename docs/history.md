# Construction history of a part

A STEP file contains the faces of a finished part. The history of a design contains its construction: every step with its dimensions and sketches, its
dependencies on other steps, and which step created each face. Programs and agents can read it to continue working on a part, and the [FreeCAD
document](freecad.md) is made from the same steps.

```sh
feruscad export models/bracket.fcad --history bracket.json
```

```text
wrote bracket.json: 10 steps of 1 body
```

From Rust, `verified.history()?` returns all parts of a design, and `write_history` takes one solid:

```rust
use feruscad::{Point3, Solid, mm, write_history};

fn main() -> feruscad::Result<()> {
    let plate = Solid::block(mm(30.0), mm(20.0), mm(4.0), Point3::ORIGIN)?;
    let hole = Solid::cylinder(mm(3.0), mm(10.0), Point3::new(mm(0.0), mm(0.0), mm(-5.0)))?;
    let file = write_history("plate", &plate.cut(&hole)?)?;
    // a box, a cylinder and the cut
    assert_eq!((file.step_count(), file.nameless_face_count()), (3, 0));
    Ok(())
}
```

## What is in the file

| list | contents |
|---|---|
| `parts` | the parts, each with its `features` in order, and its `faces` and `edges` |
| `features` of a part | what the step does, its `sizes`, its `sketch`, the earlier steps that it `needs` and the faces that it is placed `on` |
| `faces` of a part | the surface, radius, area and center, and `names`: every step that created part of it, and which face of that step it is |
| `occurrences`, `mates` | the positions of the parts, and the constraints that hold them there |
| `parameters`, `requirements`, `outputs` | the equations, requirements and files of a parametric model. Empty for a design, whose equations stay in the model |
| `transfers` | what happened to everything that could not be stored unchanged, one entry for each item |

A face keeps its name when a size changes or a later step cuts into it. Its index in the list can change, so refer to the name. An edge
is identified by its two adjacent faces.

## Nested assemblies in history

A project stores reusable `subassemblies`, root `nested_occurrences` and mechanical `couplings`.
Each instance solves its local mates before composing its pose with its parent. Use
`Rebuilt::resolved_assembly` for world poses and evaluated rules. Flat occurrences and mates have
persistent IDs. A nested instance uses an `OccurrencePath` such as `drive/stage/pinion`, which
changes when a component is renamed. A path may enter 32 definitions. The combined budget is
65,536 expanded occurrences, local mates and couplings, counting repeated instances separately.

The history graph, STEP and FreeCAD use flat placements. Their transfer lists flag
`nested_assembly_omitted` and `couplings_omitted` as unsupported when applicable. Strict export
refuses these losses. A plan with nested instances must provide flat occurrences for
placed checks. The model rejects a plan without those targets before rebuilding.
Fusion refuses whole-model export of nested instances. In a flat assembly,
fixed export checks the placements and reports each unsupported coupling.

## Origins and outcomes

Every step and every sketch constraint has an `origin`:

- `authored`: the model specifies it
- `imported`: it comes from a file, such as STEP, STL, OBJ, 3MF or GLB. Only its faces are known, and no steps are invented for them
- `inferred`: it was derived from the shape, for example that two circles have the same radius, or that a pocket ends at the far side. The model does not state it
- `generated`: the program chose it, such as which of several equal sizes a sketch shows

An entry of `transfers` has an `origin` and an `outcome`: `preserved`, `translated`, `approximated`, `fixed` (the faces are present but
cannot be changed by dimensions), `unsupported` (the file format cannot store it), `missing` (it is unknown) or `invalidated`. There is no
percentage, since one lost requirement can matter more than a hundred preserved faces.

**The file is a report**, as its `purpose` states. It can omit data that a step needs, so do not rebuild the part from it: use the model, or the STEP or FreeCAD
file. It also proves nothing, because anyone can edit it. A verified design comes only from the FerusCAD checks on the design itself.

## Models whose sizes follow from each other

`feruscad_files::parametric` is the part of the library that combines equations, constrained sketches, steps, mates and requirements in one model.
It is meant for programs that read or write CAD files. For your own parts, a [`.fcad` model](language.md) with inputs does the same with less code.

- A `ParametricModel` has named parameters with equations such as `width / 2`. Lengths, angles and plain numbers have units, and an equation that
  adds millimeters to degrees is refused. Circular equations are refused too
- Each part (`PlannedPart`) owns one or more named bodies (`PlannedBody`) in preserved order, each with its own independent feature chain.
  Multi-body parts from `part_of_bodies` and `body` keep their separate bodies through edits, rebuilds, STEP groups and FreeCAD `App::Part`
  containers instead of merging them into one solid. Exporters that only support single-body history explicitly refuse multi-body parts
- Sketches and extrusions lie on a typed datum plane (`PlannedPlane`): either a canonical plane (`GROUND`/XY, `FRONT`/XZ, `SIDE`/YZ) with an
  optional normal offset, or a `Facing` plane with parametric origin, normal and optional sketch X axis. Exporters limited to XY datum
  sketches explicitly refuse non-XY planes in strict mode instead of placing the extrusion on XY
- Steps refer to the faces they work on by name, never by index. With `with_parameter` and `rebuild`, a hole in the middle of a plate stays there,
  a fillet stays on its edge, and a pin that is mated to the hole moves with it
- `with_edits` changes several parameters and choices at once and solves the equations only for the final values
- Each parameter, part, body, sketch, step, flat occurrence, flat mate, requirement and output has an ID in addition to its name. The ID survives edits, renames
  and [projects](project-format.md#ids), and is never reused. STEP files include the IDs of the parts and flat occurrences
- `with_part_renamed`, `with_body_renamed`, `with_feature_renamed` and `with_occurrence_renamed` give a new name to one thing and to everything
  that refers to it. A taken name is refused. In a part that a choice switches, the new name applies to every definition that has the
  thing, and is refused if it is taken in any of them. The steps of such a part cannot be renamed if one of its definitions has an
  imported solid
- `capture_face_ref` and `capture_edge_ref` make a reference to a face or an edge that survives renames, edits and storage as JSON.
  `resolve_face_ref` and `resolve_edge_ref` find it on the rebuilt solid. If an edit split the face and nothing clearly tells the pieces
  apart, the result is `Ambiguous` with all candidates, never a guess.
  In a part that a choice switches, a reference to a step that only another definition has is `Lost` until that one is selected again.
  If a matching sibling piece disappears, a surviving piece also resolves as `Lost` rather than guessing which piece survived.
- **Any edit invalidates all answers.** A requirement that held becomes `invalidated`, with the change that caused it. `rebuild` re-measures what it can
- **A claim does not count as a check.** A result obtained elsewhere, such as in a load test, is recorded as `claimed` with the name of its source. The requirement stays open, and nothing in
  such a model makes a design verified
- `Rebuilt::write` gives the bytes of a STEP or FreeCAD file and reports what each file keeps.
  Both formats store the whole part and report any omitted print split seams as unsupported requirements,
  even when FreeCAD preserves all construction steps in strict mode.
  A [project](project-format.md) saves the editable model for another session.

In a parametric JSON report, `pad` and `pocket` use a sketch on a plane or a face. A drill from
a specified height keeps that height even if an earlier cut removes or splits the top face.
A free tool uses `join` to add material, `cut` to remove it, or `common` to keep the intersection.
A single prism keeps its sketch and finite height on that step. For a compound tool, the report
lists its own steps first. The Boolean's `needs` lists the previous stock step and the last tool step.
Fillets and chamfers keep their named edge references.

Capture checks at most 1,024 visits per expanded part and 32 nested tool levels. Repeated uses
of a solid count separately because each needs its own feature IDs. If expansion exceeds either
limit, capture reports the part as omitted. Other parts can still have editable history.
