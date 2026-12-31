# feruscad

The typed SDK of [FerusCAD](https://github.com/praveenperera/feruscad) for parts that a 3D printer makes. Every step that can go wrong returns
a fault, and none returns a damaged shape.

```rust
use feruscad::{Point3, Solid, mm};

fn main() -> feruscad::Result<()> {
    let post = Solid::cylinder(mm(4.0), mm(10.0), Point3::ORIGIN)?;
    let long = post.moved(Point3::new(mm(0.0), mm(0.0), mm(5.0)))?;
    assert_eq!(long.bounds().high().z, mm(15.0));
    Ok(())
}
```

`Design::document()` and `Verified::document()` show the inputs, requirements,
body construction and evaluated surfaces before print preparation.
Use `Solid::construction().parents()` to inspect every input of a step.
`Verified::identity()` identifies the definition, geometry and check assumptions.
`Verified::bind_artifact(bytes)` adds the exact file identity. Only a new
verification can approve an edited design.

Use `Solid::to_parametric(&name)` to capture an editable part. Call
`into_complete()` to require all authored steps and references. A partial
capture lists its omissions. If the shape cannot be represented, the error
reports the unsupported operation. Only `Solid::imported` starts with fixed
stock.

The model supports blocks, axis-aligned cylinders, positive extrusions on
principal planes, Boolean tools, axis-aligned drills and punches
without draft. For pockets and bosses, use a named face whose sketch origin
and axes match the model face frame. Select edges by name for fillets and
even chamfers. Use `SolvedSketch::polygon` or `SolvedSketch::with_holes` to
keep the pins and rules. The model replaces dashes in names with underscores
and assigns keys to unnamed features.

Joint halves, separate hinge pins, pocket cutters, snap tongues, windows and
latch arms keep their generator dimensions. Outputs of the same joint share
those dimensions. Joins and cuts on a half run in order before the model
selects its resting or bent shape. For a lap, select the wall by feature
name or with `faces().facing(direction)`.

Use `Part::placed_solid()` to work with the union of named bodies at the
part placement. `Part::loose_pins(&printer)` returns individual split pins
in part coordinates. Editing a pin changes its diameter or depth at the
original seam location. Run the split again to choose new pin locations or
change the holes in the pieces.

Plain through drills follow changes to the stock dimensions. A plain blind hole keeps
its depth from the outer surface of a block, cylinder, extrusion or imported
solid. Capture rejects a plain blind hole if it cannot trace the mouth to that
surface, including after a Boolean operation, another hole or a face edit.

Use `Drill::through_dim` or `Drill::blind_dim` with
`.counterbored(radius, depth)` or `.countersunk(radius, angle)` to drive
the head with formulas. Give the mouth the same height formula as the stock
if it should follow that surface. On literal stock a literal mouth at the
entry plane follows that plane when the stock thickness changes. A shortened
or missing head fails the cut.
`Loop::rounded_rectangle_dim(width, height, radius)` keeps all three formulas.
Capture requires positive sides and a nonnegative radius strictly below half
the shorter side. A capsule at exactly half remains available in the SDK.

A separate alias for selected faces, including a painted tag, produces a
partial capture. If a later feature needs the omitted alias, capture reports
an unsupported reference. Give each tool a unique name. When names repeat,
the partial capture lists each replacement key.

A `ParamScope` names the sizes that somebody may edit. `declare` gives each a
value and a range, `derive` adds an equation, and `guard` adds a condition.
A `Param<Length>` works with `+`, `-`, `*`, `/`, `abs`, `max` and `squared` and
gives a `Dim<Length>`, which keeps its value and its formula. Units are checked at
compile time. Builders that take a `Dim` end in `_dim`, such as
`Solid::block_dim`, `Drawing::extrude_dim` and `Solid::drill_dim`. A length read
with `value()`, or measured on a solid, is a literal that no edit changes.

```rust
let mut scope = ParamScope::new();
let width = scope.declare("width", mm(60.0), mm(20.0)..=mm(250.0))?;
let plate = Solid::block_dim(&width, &width / 2.0, mm(4.0), (mm(0.0), mm(0.0), mm(2.0)))?;
let design = Design::new(&printer, vec![Part::new("plate", &plate)?], vec![], vec![])?;
let capture = design.with_parameters(&scope)?.to_parametric()?;
```

`Design::to_parametric()` puts the parameters, the parts with each of their
bodies, their places, the mates between them, and the limits on size and volume
into one model. Ranges and guards become requirements. A rebuild checks whole
parts at their final places for closest clearance and contact. It also checks
standalone fastener installations, insertion orders, driver access and removal.
Use `PartFit::clearance_dim(&a, &b, gap)`, `.within_dim(error)` and
`.pulled_dim((x, y, z))` to drive the gap, tolerance and offset with formulas.
`PartFit::rests_on_dim(&upper, &lower, down, within)` accepts a travel formula.
Class gaps use the design's printer. An exact gap must clear the SDK's default
0.02 mm tolerance before a tighter one can apply. Capture reports an omission
if the declared ranges can make this matter. Press fits, seats, directional and round-hole
checks and filament-dependent gaps remain explicit omissions.

`into_complete()` refuses a design with omissions. Other losses include motions, weights,
filaments, split parts and options for printing except the turn from
`with_print()`. After `with_bed()` that turn follows from a face, so the model
names it as missing instead of keeping a number. A part is left out as a whole
when one of its bodies has a step that the model cannot hold. Limits on a part
with seams or a first-layer relief stay open, because it prints in another shape.
Limits on the volume of a reference part with several bodies stay open too, because
the model would count the room that they share more than once.
An edit invalidates earlier results, and `rebuild()` measures again. Parameters of
two scopes in one design are an error. `Solid::to_parametric_in(&name, &scope)`
captures a single part.

Mates place the parts again after an edit when their seats are faces with names
and the design has the mates:

```rust
let gap = scope.declare("gap", mm(1.0), mm(0.5)..=mm(5.0))?;
let top = Seat::named_face(&base, &FaceName::feature("base").end())?;
let under = Seat::named_face(&lid, &FaceName::feature("lid").start())?;
let mated = Assembly::group("box")?
    .with(Assembly::of(&base)?)?
    .with(Assembly::of(&lid)?)?
    .mated(&["base"], &[Mate::distance_dim(&top, &under, &gap)?])?;
let design = Design::new(&printer, mated.assembly().parts()?, vec![], vec![])?
    .with_assembly(&mated)?
    .with_parameters(&scope)?;
```

`Mate::distance_dim` and `Mate::angle_dim` take formulas. A literal gap or angle
becomes a parameter of the model too. The model gets all mates of an assembly or
none, since the others alone could put a part elsewhere. Without them every part
stays at its solved place as a number, and `omissions()` says why for each mate.
That happens with a seat from `Seat::face`, `edge`, `plane`, `axis` or `point`,
a seat on a part of several bodies, a `RigidGroup` in the assembly, a part that
goes along with a group or another part, and parts that earlier mates had placed.

Any solid can move, also an imported one or one with holes and joins:

```rust
let lift = scope.declare("lift", mm(2.0), mm(0.0)..=mm(10.0))?;
let lean = scope.declare("lean", degrees(15.0), degrees(0.0)..=degrees(45.0))?;
let raised = bracket.turned_dim(&lean, Direction::X)?.moved_dim((mm(0.0), mm(0.0), &lift))?;
```

`moved_dim` and `turned_dim` take formulas, and a literal length or angle in them
gets its own parameter. So does each length of a shift with `moved`. A `Move` with a
turn in it stays as fixed numbers. A solid that a `Move` mirrors or stretches has no
model, and neither has one that a single step moves by more than 1 km along x, y or
z, or turns around an axis that is that far away. A hole drilled after a move stays
where the program drills it, while the moved solid follows its parameters. An edit
that puts the start of a blind hole inside the solid fails, as the program does. A
sketch on a face of a moved solid needs moves that keep the middle of the face and
the way that it looks: a lift out of the face, a turn around its middle, or a `Move`
of fixed numbers. Others are refused.

`SolvedSketch::status()` reports whether the sketch is fully constrained, has
degrees of freedom, has redundant equations, or has both. The counts describe
the solved positions. A sketch with no local freedom can still have another
solution, such as a mirror image. Conflicting rules make `Sketch::solve()` fail.

On stock that did not move, a blind hole needs a mouth with the same formula as the
surface of the stock, and one at a plain number follows that surface.
Put a pocket or boss on a face before cuts, posts and holes beside its middle.
An edit could bring even one of fixed size to the face and move the origin of the
sketch. A formula can move a solved sketch that is extruded or punched from a
plane, but not one on a face. The steps under a sketch on a face have to lie
exactly around the origin, as an edit can turn any gap into a larger one. This goes
for plain numbers too, since their sizes get parameters: two equal holes on both
sides of the middle can become unequal, unless they are one `Loop` that moved.

With both sides below zero, the corners of a rectangle are those of a valid one
again. Where the ranges of the parameters in its sides don't rule that out, the
model limits one side with `max`, which only FreeCAD files can hold, and does not
rebuild below zero. A side from `derive()` has no range of its own, so write its
formula in place to export it elsewhere.

Use `parameters().formulas()` to find the dimensions, `affected_by()` to
inspect their dependencies and `with_parameter()` to change a formula.
Call `rebuild()` to make the edited geometry. Run `Design::verify` on the
new design before you use it for printing.

`slicer::OrcaSlicer` estimates print time and material for a verified design with
three flattened presets. The machine's rectangular `printable_area` must start at
(0, 0) and match the printer bed. Its four corners can be an array or a
comma-separated string. The filament needs a positive, finite
`filament_density`. Keep `gcode_label_objects` on in the process preset.
Each plate needs positive mass and G-code that shows
extrusion for every packed part. An enclosing `Budget::stop_with` can interrupt a slice.
The estimate records whether the slicer supplied structured warnings. Profile
substitutions show the original and replacement values, even on refusal.
Serialized profile paths use display text. The SHA-256 digest identifies the original file contents.
Both `slicer::Error::Refused` and `slicer::Error::Exit` include the end of each output stream.
On Unix the runner stops the slicer's process group before it reaps the child.
If the runner cannot remove the run directory after 1.5 seconds of retries,
`slicer::Error::Cleanup` gives its path and the operating system error.

The command `feruscad` is in the crate [feruscad-cli](https://crates.io/crates/feruscad-cli). It needs no compiler for its models. The
[pages about the SDK](https://github.com/praveenperera/feruscad/tree/master/docs) have more examples.

[Fit coupons and print records](https://github.com/praveenperera/feruscad/blob/master/docs/feedback.md) show how to check a fit and use caliper readings to estimate the next print.

It is early, and names still change.
