# The steps behind a part

A STEP file has the faces of a finished part. The history of a design has what made them: every step with its sizes and sketches, which
steps it needs, and which step made each face. Programs and agents read it to go on with a part, and the [FreeCAD
document](freecad.md) is made from the same steps.

```sh
feruscad export models/bracket.fcad --history bracket.json
```

```text
wrote bracket.json: 10 steps of 1 body
```

From Rust, `verified.history()?` has all parts of a design, and `write_history` takes one solid:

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

| list | holds |
|---|---|
| `parts` | the parts, each with its `features` in order, and its `faces` and `edges` |
| `features` of a part | what the step does, its `sizes`, its `sketch`, the earlier steps that it `needs` and the faces that it lies `on` |
| `faces` of a part | the surface, radius, area and middle, and `names`: every step that made a part of it, and which face of that step it is |
| `occurrences`, `mates` | where the parts go, and what holds them there |
| `parameters`, `requirements`, `outputs` | the equations, requirements and files of a parametric model. Empty for a design, whose equations stay in the model |
| `transfers` | what became of all that is not simply there, one entry for each thing |

A face keeps its name when a size changes or a later step cuts into it. Its place in the list does not, so refer to the name. An edge
is told by the two faces beside it.

## Who says so

Every step and every rule of a sketch has an `origin`:

- `authored`: the model says it
- `imported`: it comes from a file, such as STEP, STL, OBJ, 3MF or GLB. Only its faces are known, and no steps are made up for them
- `inferred`: it was read out of the shape. Two circles have the same radius, or a pocket ends at the far side. Nobody said that it has to be so
- `generated`: the program chose it, such as which of several equal sizes a sketch shows

An entry of `transfers` has an `origin` and an `outcome`: `preserved`, `translated`, `approximated`, `fixed` (the faces are there and
cannot be changed by sizes), `unsupported` (the file has no place for it), `missing` (nobody knows it) or `invalidated`. There is no
percentage, since one lost requirement can matter more than a hundred kept faces.

**The file is a report.** Its `purpose` says so. It can lack what a step needs, so do not build the part from it: take the model, or the STEP or FreeCAD
file. It also proves nothing, as anybody can edit it. Only the checks of FerusCAD on the design itself make a verified design.

## Models whose sizes follow from each other

`feruscad_files::parametric` is the part of the library where equations, sketches with rules, steps, mates and requirements are one model.
It is for programs that read or write CAD files. For a part of your own, a [`.fcad` model](language.md) with inputs does the same in less text.

- A `ParametricModel` has named parameters with equations such as `width / 2`. Lengths, angles and plain numbers have units, and an equation that
  adds millimeters to degrees is refused. So is a circle of equations
- Each part (`PlannedPart`) owns one or more named bodies (`PlannedBody`) in preserved order, each with its own independent feature chain.
  Multi-body parts from `part_of_bodies` and `body` keep their separate bodies through edits, rebuilds, STEP groups and FreeCAD `App::Part`
  containers instead of merging them into one solid. Exporters that only support single-body history explicitly refuse multi-body parts
- Sketches and extrusions lie on a typed datum plane (`PlannedPlane`): either a canonical plane (`GROUND`/XY, `FRONT`/XZ, `SIDE`/YZ) with an
  optional normal offset, or a `Facing` plane with parametric origin, normal and optional sketch X axis. Exporters limited to XY datum
  sketches explicitly refuse non-XY planes in strict mode instead of placing the extrusion on XY
- Steps name the faces that they work on, never their numbers. With `with_parameter` and `rebuild`, a hole in the middle of a plate stays there,
  a fillet stays on its edge, and a pin that a mate holds in the hole goes along
- Each parameter, body, sketch, step, occurrence, mate, requirement and output has an id beside its name. It stays through edits and new names,
  and a new thing never gets an old id. STEP files get the ids of the parts and occurrences
- **Any edit takes back all answers.** A requirement that held is `invalidated` then, with the change that did it. `rebuild` measures again what it can
- **A claim is no check.** What somebody found out outside, such as in a load test, is `claimed` with their name. The requirement stays open, and nothing in
  such a model makes a design verified
- `Rebuilt::write` gives the bytes of a STEP or FreeCAD file and reports what each file keeps.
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
