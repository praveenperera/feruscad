# Motion and assembly

Can this part be put in place, and do the parts move without a collision? This page covers assembly sequences, turning parts and sliding parts, with
proofs in the model and playback in `viewer.html`. The same checks are available in Rust, see [mechanisms.md](mechanisms.md).

## How parts go together

Every fit can hold in the finished object although nobody can assemble it: a wall blocks the way in, or a screw sits where no screwdriver reaches.
`check` looks at the parts in their final places, so ask for the way there separately. It prints a note when a design has several parts and no
`assembly_order`. If the parts never go together, say why with `independent_parts("spares on one plate")?` in `requirements`, and the report gives this reason instead.
The project keeps this reason as a declaration through edits and rebuilds. It has no pass or fail verdict.

| Question | What answers it |
|---|---|
| Can this part be put in place, past the parts that are there already? | `assembly_order` with one `insert_step` per part, see [the order of assembly](#the-order-of-assembly) |
| Can I drive a screw and later take it out? | Check seating and engagement with [`check_fastener`](hardware.md#tool-access-and-room-for-a-screwdriver), then check [driver swing](#driven-screws-and-driver-swing) and [service order](#service-order-and-how-to-remove-a-screw) |
| Can a part come out again, or is it held? | `part.slides_free(Z)?` and `part.stops_at(1mm, along: X)?`, see [whether one part is free](#whether-one-part-is-free) |
| Does a bead, hook or latch still hold when its arms bend? | Ask for the play [with the arms at their stop too](#a-part-held-by-something-that-bends) |
| Does a snap have room to flex? | A `.fcad` assembly order treats parts as rigid. In Rust, check [supported snap joints](joints.md#what-the-check-proves) or use [`FlexInstall`](#cantilever-clips-in-rust) for cantilever arms you pinch before sliding the rigid core straight in. Test a print |
| Can a part tilt on its way into place? | Use a Rust `PathChain` for [tilt and multi-move paths](#tilt-and-multi-move-paths) |
| Is there room for a hand, and can anyone see the screw? | Inspect [hand clearance](#hand-clearance-and-stepped-tools) and sight lines with `feruscad look --cut` and in the viewer |

## Parts that one drive moves

A motion moves parts with a single drive over a range that you give. The proof covers the entire range instead of a few sampled positions, so it also catches
a collision with a thin wall between two samples.

```fcad
//! A crank that turns next to a post, and a carriage that it pushes

/// Length of the crank
input reach: Length = 20mm in 10mm..=30mm

fn build() -> Result<Design> {
    let base = part("base", box(width: 120mm, depth: 80mm, height: 4mm, center: (20mm, 0mm, -3mm))?)?
    let crank = part("crank", box(width: reach, depth: 4mm, height: 4mm, center: (reach / 2, 0mm, 2mm))?)?
    let post = part("post", box(width: 4mm, depth: 4mm, height: 8mm, center: (0mm, 35mm, 3mm))?)?
    let carriage = part("carriage", box(width: 16mm, depth: 10mm, height: 6mm, center: (0mm, -20mm, 3mm))?)?
    let turns = motion(0deg, 60deg)?
        .with_part(crank, [turn_around(Z)])?
        .with_part(carriage, [slide_along(X, per_turn: 120mm)])?
        .with_part(post)?
        .with_part(base)?
    design(
        parts: [base, crank, post, carriage],
        requirements: [turns.keeps_clear(0.5mm)?, turns.skips_rest("both hang on a shaft that nobody prints")?],
    )
}
```

- `motion(from, to)?` takes two angles for a rotary drive, such as a crank, or two lengths for a linear one. Add all parts in the
  positions they have when the drive is at 0. The range does not have to include 0
- `with_part(part, moves)?` adds a part of the design and defines how it follows the drive. Without moves it stays fixed. `with_moving(part, moves)?` and
  `with_fixed(part)?` state this explicitly
- `not_in_design("screw", solid)` represents a purchased part. It can be used wherever a part can, and the report names it
- Several moves are applied in sequence. They must match the drive: an angle takes the first two in the table, and a length the last two

| Move | Drive | What the part does |
|---|---|---|
| `turn_around(axis, ratio: 1)` | angle | It turns around a fixed `Axis`, or around `X`, `Y` or `Z` through the origin. A negative `ratio` reverses the direction |
| `slide_along(direction, per_turn)` | angle | It slides by that length per full turn, as on a screw |
| `pushed_slide(direction, ratio: 1)` | length | It slides along the direction |
| `pushed_turn(axis, per_turn)` | length | It makes one full turn per that length |

`per_turn` has no default, since no pitch is more common than another.

## What a motion has to hold

Each of these three calls returns one requirement, which goes into the `requirements` of the design. Dropping one is an error:

- `keeps_clear(gap)?` requires all parts that move relative to each other to keep this gap over the whole range. The answer gives the smallest gap, or
  the parts that collide and the drive position: `crank and post meet when the drive is at 25.718deg`
- `stays_down(held: [base], ways: [way_up("standing", up: Z)], climb: 0.1mm)?` requires every loose part to rest on another one over the whole range, and
  to climb by no more than that amount. `ways` lists each orientation in which the object is used, and `held` the parts that are held in place
- `skips_rest("a reason")?` skips the rest check, and records the reason in the report as a warning. A motion with only `keeps_clear` reports nothing
  about how parts rest

Each clearance requirement needs its own answer ID. Two motions with the same design parts would share an ID such as
`motion:arm+guide`. The design refuses them with `asked_twice`, even if their axes or limits differ. A rest check on the same motion
has a separate ID for each named way up.

Two more calls modify the motion itself. Call them before you create any of these requirements:

- `with_touching(first, second, deep: 0.02mm)?` allows contact between two parts that slide on each other
- `with_joined(first, second)?` marks two parts as fixed to each other

`first` and `second` are parts or names.

## Whether one part is free

These calls move one part, or a few, while all others stay fixed:

- `part.slides_free(Z)?` requires the part to slide all the way out. `without: [screw]` excludes parts that were removed first, and
  `together_with: [knob]` moves other parts along with it
- `part.stops_at(1mm, along: X)?` requires a stop within 1 mm, and `part.stops_at(5deg, around: Z)?` within a turn of 5 degrees
- `part_play(part, along: Z, at_least: 5mm)?` requires at least that much play. The alternatives are `at_most`, `locked` for both directions of a line or a turn,
  and no limit argument for a part that must be free. It takes `along` or `around`, `together_with` and `without`
- `deeper_than: 0.3mm` in `stops_at`, or in `part_play` with `at_most` or `locked`, also requires a stop that is
  [deeper than the parts can give](#a-stop-that-is-deeper-than-the-parts-can-give)

When something stops the part, the answer also says how deep that contact is: `until it meets base, which reaches at least 0.45mm into its way`.
As long as no place of the two moves aside by that much, across the way, the part cannot get past.

- All parts count as rigid. Compare the depth with how far an arm, a hook or a rim [can bend out of the way](#a-part-held-by-something-that-bends)
- If several contacts stop the part, the deepest one counts. Two arms with a bead behind each give the depth of one side, as each arm moves by itself
- On a slanted or round contact and in a thread, the depth is how far the two overlap as seen along the way. For a turn, it is measured from the axis and
  along it. Anything deeper than 10 mm is given as 10 mm
- The depth is never more than there is, but it can be less, above all where round faces have very fine facets. So moving aside by that much need not free the part
- It says nothing about force or strength, so it gives no warning, and no limit holds for it unless `deeper_than` states one. In an M3 thread with 0.1 mm of clearance it is 0.167 mm
- A press fit has no depth, since the fit holds the part and not a stop. The answer also leaves it out if the time of the checks is nearly over, and often
  where two faces wedge on a taper of only a few degrees. An answer without a depth does not mean that the contact is shallow

## A part held by something that bends

**FerusCAD treats every part of a `.fcad` model as rigid.** Where a bead, hook or latch holds a part by something that bends, such as a long thin arm, a `part_play` that
holds tells only that the part stays in while nothing bends. Add a scene with the arms moved to their stop, and ask for the play there too:

```fcad held.fcad
//! A plug between two arms that can bend, held by a bead on each side

enum Arms { Rest, Spread }
/// Arms at rest, or bent outward until the housing stops them
input arms: Arms = .Rest
/// How far each bead reaches into its arm at rest
input bead: Length = 0.4mm in 0.3mm..=0.8mm

/// Room between an arm and the housing, beside the bead
let room = 0.5mm

fn build() -> Result<Design> {
    // 0.02 mm before the housing, as parts that touch on several sides give no answer
    let out = match arms {
        .Rest => 0mm,
        .Spread => room - 0.02mm,
    }
    let arm = box(width: 2mm, depth: 10mm, height: 30mm, center: (11.2mm + out, 0mm, 15mm))?
    let groove = box(width: 2.4mm, depth: 12mm, height: 1.4mm, center: (10mm + out, 0mm, 25mm))?
    let arm = arm.cut(groove)?
    let foot = box(width: 34mm, depth: 20mm, height: 3mm, center: (0mm, 0mm, -1mm))?
    let holder = part("holder", foot.join_all([arm, arm.moved(turn(180deg, around: Z))?])?)?

    let ring = box(width: 20.4mm + 2 * bead, depth: 10mm, height: 1mm, center: (0mm, 0mm, 25mm))?
    let plug = part("plug", box(width: 20mm, depth: 10mm, height: 8mm, center: (0mm, 0mm, 24mm))?.join(ring)?)?

    let hole = box(width: 24.4mm + 2 * room, depth: 11mm, height: 8mm, center: (0mm, 0mm, 25mm))?
    let housing = reference("housing", box(width: 34mm, depth: 20mm, height: 6mm, center: (0mm, 0mm, 25mm))?.cut(hole)?)?
    design(parts: [holder, plug, housing], requirements: [part_play(plug, along: Z, at_most: 0.5mm)?])
}
```

`feruscad check held.fcad` holds, and `feruscad check held.fcad arms=Spread` refuses the model: the beads reach 0.4 mm into arms that can move 0.5 mm, so the
plug comes out. The answer of the first scene states that depth of 0.4 mm. With `bead=0.8mm` both scenes hold. `--ends` checks every scene.

- Move the arms as far as something lets them go, and not as far as you expect them to bend. If nothing stops them, add a stop or tell the user
- What counts is how far an arm moves beside the bead. One that is stopped lower down moves farther at its tip
- No check tells how much force this takes or whether an arm breaks. Print [a small test piece](recipes.md#a-small-test-piece-of-a-joint) first

## A stop that is deeper than the parts can give

If you know how far the arms can move, `deeper_than` replaces the second scene. The length is that way **plus the play to the side** of the part that is held. In
`held.fcad` above, each arm can move by `room`, and the plug has a gap of 0.2 mm to each arm. So
`part_play(plug, along: Z, at_most: 0.5mm, deeper_than: room + 0.2mm)?` already refuses the plug with the arms at rest: the stop must reach more than 0.7 mm into the
way of the plug, but the bead reaches 0.4 mm. With `bead=0.8mm` it holds.

- **You state the length, and no check measures it.** It is how far the parts can move aside from each other at the place where they meet.
  Without the play to the side, the check can hold for a part that comes out, above all where an arm holds it on one side only
- One length covers all arms, so give that of the arm that moves the farthest
- The part cannot get past as long as they give no more than that. A depth of exactly this length fails. `locked` needs the depth both ways
- On a slanted contact the part goes farther than `at_most` while the arms give, and then it is still held. Use a second scene to check how far
- The length is more than 0 mm and less than 10 mm
- Without a proven depth, the check never holds. It fails for a press fit, and if the search finds no faces that meet at the stop, as often
  on a taper of only a few degrees. It also fails if the search for the depth ended early, and then the answer says that the depth may be larger. With too little time left for the search, the answer is not clear

### The length for a latch

Drawn edges are sharper than printed ones, and use wears them down. So add wear and the rounding of the print to the play to the side. Whether the way of the arm counts too depends on the latch:

| The latch | `deeper_than` |
| --- | --- |
| Must never open by bending, as something blocks its arms after assembly | The full way of an arm to its stop, plus play, wear and rounding |
| Opens by hand | Only play, wear and rounding: `play + wear + printer.nozzle()`. It holds while nobody moves the arm. With the full way, each latch that opens would fail, and rightly so |

[The cover with two clips](recipes.md#a-lid-that-snaps-on-with-clips) is a complete program for the second case.

- **Rounding** is one line width, `printer.nozzle()`. A round line cannot fill an outer corner, so the corner loses up to half a line as seen from above, and two edges meet in a latch: the hook and its catch.
  The length follows the nozzle in the [printer profile](printers.md#the-bed-margin-and-what-the-printer-can-do). It comes from geometry and not from measured prints. Add some if your slicer draws lines wider than the nozzle.
  An edge that lies along the layers comes out stepped instead of round
- **Wear** is the sum for the hook and its catch. No check knows it, so measure a used test print, or state what you assume
- Never count on the nozzle to round the root of an arm. An inner corner stays sharp, so give it a fillet
- **No check in a `.fcad` model says anything about force or strength.** A latch that opens by hand can also open under load. A square or undercut face holds better than a slanted one. Pull on a test print

## The order of assembly

A part can fit in its final position and still be impossible to insert. For an assembly check, use `assembly_order` to start from a base and put one part in place per step.

```fcad
//! A box with a block that is retained by the lid

/// Inner width
input room: Length = 36mm in 20mm..=80mm

fn build() -> Result<Design> {
    let outer = room + 4mm
    let hollow = box(width: room, depth: room, height: 19mm, center: (0mm, 0mm, 11.5mm))?
    let base = part("base", box(width: outer, depth: outer, height: 20mm, center: (0mm, 0mm, 10mm))?.cut(hollow)?)?
    let inner = part("inner", box(width: room - 1mm, depth: room - 1mm, height: 10mm, center: (0mm, 0mm, 7.2mm))?)?
    let lid = part("lid", box(width: outer, depth: outer, height: 3mm, center: (0mm, 0mm, 21.7mm))?)?
    let order = assembly_order(base: [base], steps: [insert_step(inner, -Z, 40mm)?, insert_step(lid, -Z, 40mm)?])?
    design(parts: [base, inner, lid], requirements: [order, inner.stops_at(10mm, along: Z)?])
}
```

- `insert_step(part, approach_direction, distance)?` slides a part in a straight line from `distance` away to its final position. The direction is the
  direction of travel, so a lid inserted from above has `-Z`
- Each step is proven against all parts that are already in place, along the whole path. The answer names the first step that fails, the blocking
  part and the position: `step 2 does not work: inner goes toward -z and meets lid`
- Parts that touch or press against each other in their final positions may also do so on the way, by the same amount
- If the start position is blocked by something farther out, the step still holds, with a warning. Use a longer `distance` in that case
- Parts that no step names are listed in the answer as `Not in the order`, and their insertion is not checked. A step is a single straight move, so
  a part that must tilt or turn on its way cannot be expressed as a step. A straight way at [an angle](#insert-a-part-from-above-or-at-an-angle) can
- Parts are rigid, so a snap that has to flex on its way in is refused as a collision
- A plain step moves the part alone. For a modeled screw use [a driven step](hardware.md#tool-access-and-room-for-a-screwdriver) so the same order also checks the driver.
  Use `check_fastener` separately to check seating and engagement

### Insertion from outside

Use `insert_step(lid, -Z, 40mm)?` in an [assembly order](#the-order-of-assembly) to slide a lid down 40 mm.
Start far enough away to clear the obstacles. A plain order can pass over a short stroke even if a lip blocks the rest of the way.
Check [procedure coverage](#procedure-coverage) and increase the distance until the start is outside.
For a mount, include the [existing surroundings](#install-or-assemble-a-part-among-existing-ones) in the base.

### Driven screws and driver swing

Use `insert_step_driven` for a modeled screw with a clearance bore. Match its solid and placement to the fastener.
Give the seat point (`at`), direction (`into`), part under the head (`under`), last part and medium.
Use `through` for intermediate parts, `tool` for the driver and `access` for the tool envelope length.
The tool always approaches from outside.
If the last part is tapped for a standard thread, use `insert_step_threaded` with the same arguments and put `drive.thread_fit()?` in
`fits` to allow thread crest overlap with the last part. Keep [`check_fastener`](hardware.md#tool-access-and-room-for-a-screwdriver)
for the seat, material and engagement.

The standalone `check_fastener` counts every part as a tool obstacle, including the modeled screw itself.
Use `without: [bolt]` on that check and add any parts installed later to the list.
For example, if the cover goes on after the bolt, use `without: [bolt, cover]`.
Never exclude an obstacle already in place.

In `assembly_order`, `insert_step_driven` and `insert_step_threaded` reject `without`. The order supplies the obstacles
automatically. On the way in these are the base and earlier steps. On the way out they are the parts still installed.

For example, seat an M3 socket head at the origin on a tapped plate, pointing into `-Z`. A cover above the head
starts 4 mm from the axis. The screw clears it but a 12 mm diameter driver needs 6 mm on each side.
Finish `build` with this passing sequence.

```text
let drive = insert_step_threaded(bolt, screw_type, 30mm, at: (0mm, 0mm, 0mm),
    into: -Z, under: plate, last: plate, medium: .Plastic, tool: .Round(12mm))?
let close = insert_step(cover, -Z, 30mm)?
let order = assembly_order(base: [plate], steps: [drive, close])?
    .with_removal(order: [cover, bolt])?
design(parts: [plate, bolt, cover], fits: [drive.thread_fit()?], requirements: [order])
```

Change only the removal list to `[bolt, cover]`. The cover now blocks the tool approach at removal step 1.
See the [installation and service recipe](recipes.md#install-a-driven-screw).

To check a handle, replace `drive` in `steps` with `drive.with_handle(bar, turn: -90deg)?`.
Model `bar` in screw coordinates with +Z out of the head. The check covers approach, the signed swing
(positive counterclockwise viewed from above the head) and withdrawal. Removal reverses that path.

### Service order and how to remove a screw

To remove a screw after taking off a cover, use
`assembly_order(base: [plate], steps: [drive, close])?.with_removal(order: [cover, bolt])?`.
Name each inserted part exactly once. The base stays in place. At each removal the driver
must reach the screw past everything still installed. The part then slides back along
its insertion line. A driven step or a removal order requires all parts in the design,
including fixed references, and extends each stroke to start or end outside their span.

When you save a plain insertion order with a press fit involving an inserted part,
the parametric model records the order as an outside check. Recheck it from the
original design after an edit. Orders with driven steps or a removal sequence
retain the press fits for replay.

### Hand clearance and stepped tools

A clear driver can still leave no room for fingers. Inspect a section through the grip and try the actual tool.
A tool envelope alone cannot establish torque, visibility or a comfortable grip.

| Task | `.fcad` | Rust |
|---|---|---|
| Tool access | A driven step checks the axial tool approach and optional handle swing | Use a stepped `ToolEnvelope` solid for a separate path check |
| Change direction during insertion | One rigid translation per ordered part | Chain slides and turns with [`PathChain`](#tilt-and-multi-move-paths) |
| Flex a snap | Report the untested deflection | Check [cantilever clips](#cantilever-clips-in-rust) or supported [snap joints](joints.md#what-the-check-proves) and test a print |

### Check a tool path in Rust

Use `ToolEnvelope` to reserve space for a driver, L-key or socket. For an M3
socket-head cap screw, `ToolEnvelope::hex_l_key(screw, EngagedArm::Short)` reserves
20.5 mm from the tip to the outside of the bend and a 58.5 mm sweep radius.
Choosing `EngagedArm::Long` swaps those dimensions. The envelope leaves room for
the full turn. Check hand clearance separately.

The L-key dimensions use the ISO 2936 outside-of-bend convention. For a hex bit or a socket use
`ToolEnvelope::precision_hex_driver` or `ToolEnvelope::socket_with_extension`. Presets include synthetic
dimensions. Compare the steps with your tool and allow separately for a ratchet lever.

### Tilt and multi-move paths

An [angled approach](#insert-a-part-from-above-or-at-an-angle) keeps the part at one orientation.
If it must slide under a lip, tilt and then slide home, use a Rust `PathChain` or disclose the unchecked moves.
Place the solid at its starting pose and pass it to `PathChain::verify` with the
named obstacles and required gap. Each `PathLeg` slides or turns from the preceding
endpoint using a direction or axis fixed in world coordinates. A failed check
identifies the first affected leg, counting from zero.

`PathChain::certify_clearance` runs a separate proof search and returns a `PathOutcome`. Even if `verify` passes,
the search can return `NotClear` if it cannot prove clearance, or `Unsupported` for invalid input or an unsupported claim.
When the proof succeeds, `Holds` contains a `PathCertificate`.
[Replay the proof](motion-certificates.md#paths-in-rust) with `path.replay`, the same geometry, obstacle order and gap.

### Cantilever clips in Rust

Use `FlexInstall` for a clip whose arms you pinch before sliding it straight into place.
Keep every peg, boss and rib in the rigid core. The check moves that core unchanged through
the full stroke. Only the arms generated by `CantileverBeam` flex. Their clearance checks
allow for hook rotation and tip shortening as the arms bend and spring back.

For a uniform arm of free length `L`, thickness `t` and tip travel `y`, the strain model
requires `L >= 3t` and `y/L <= 0.20`. Choose the basis for the strain check with `FlexEvidence`.

- `AnalyticScreening` uses the strain that the material takes again and again, not the elongation at
  break from a data sheet. Even a successful screen leaves installation unconfirmed. It does not cover
  sharp arm roots, bending farther than the pinch, or [worn and rounded hooks](limits.md). Fillet a
  root only on the side away from the pinch, as material on the other side blocks the arm.
- `CouponCalibrated` can establish a pass using a test piece printed in the same material and
  orientation. Its tested strain, travel and cycle count must cover the arm's requirements,
  and the arm must stay within the safe strain limit.

For removal, specify `with_release_access` on each arm and call `with_removal` on the installation
to check pusher access and withdrawal with the arms pinched.

### Procedure coverage

Read the `procedure coverage:` line near the end of `feruscad check model.fcad` even on exit 0.
For the screw example it reports `base [plate], ordered [bolt, cover], unlisted [none], short strokes [none], removal order true`.
The failing variant has the same scope. Check the `assembly-order` verdict and the steps themselves to see
which screws had a driver check. For this example look for `Tool approach clear for bolt`
and `Removal clear in order cover, bolt`. The summary has no per-part tool or removal verdict. An early failure can
leave later steps unchecked. Report skipped and unsupported work separately.

`feruscad check model.fcad --json` records scope in `report.procedure_coverage`.
`has_assembly_order` and `has_removal_order` say which procedures the author requested.
`base_parts` are already installed and `ordered_parts` lists the insertions in sequence.
`unlisted_parts` names omissions, including every part when there is no order.
`short_stroke_steps` lists insertions that start inside the projected span of the
obstacles, even when the specified stroke is clear. If placement fails during this
check, the field is `null` and the text report says `unknown`. An empty list means
no short strokes were found. A passing answer applies only
to the path checked. For multiple orders the lists follow requirement order and a
part omitted from any order appears in the omissions.

`--certify-motion` counts separate motion claims in `motion_certificates_requested`
and verified proofs in `motion_certificates_verified`. Zero requested means no
proofs were sought. An empty `motion_certificates` list never certifies assembly. Assembly answers use bounded checks and have no motion certificate.

### Insert a part from above or at an angle

The `approach_direction` is where the part travels to, and not where it comes from. A part that you insert from above moves down, so it has `-Z`. One that
slides in from the front has `Y`.

For a straight way at an angle, turn that direction around another one: `insert_step(lid, (-Z).turned(15deg, around: X)?, 40mm)?` moves the lid down and
15 degrees toward `Y`. This needs version `0.4.0`.
The angle is counterclockwise as seen from the tip of `around`, so `-15deg` leans the other way. It can also be an input, and
the shared model keeps the formula.

### Install or assemble a part among existing ones

One printed part needs an order too when it goes into something that is there already, such as a housing, a wall or a machine:

1. Model the surroundings as [reference parts](reference-parts.md) in their real places, with everything that the new part has to pass on its way in
2. Put them into the `base`, with the parts that you install first
3. Add one `insert_step` per part that you install, in the order in which a person would do it, and start each one outside of all other parts

```fcad insert.fcad
//! A bracket with a removable insert, inside of a housing that is open at the front

/// Width of the insert
input width: Length = 40mm in 20mm..=60mm

fn build() -> Result<Design> {
    let gap = printer.gap(.Sliding)
    let outer = width + 2 * gap + 8mm
    // a floor, a wall at the back and a roof. The housing exists already, so nobody prints it
    let shell = box(width: outer + 20mm, depth: 60mm, height: 50mm, center: (0mm, 0mm, 21mm))?
    let room = box(width: outer + 30mm, depth: 60mm, height: 42mm, center: (0mm, -4mm, 21mm))?
    let housing = reference("housing", shell.cut(room)?)?

    let block = box(width: outer, depth: 40mm, height: 20mm, center: (0mm, 0mm, 10mm))?
    let pocket = box(width: width + 2 * gap, depth: 40mm, height: 20mm, center: (0mm, -4mm, 14mm))?
    let bracket = part("bracket", block.cut(pocket)?)?
    let insert = part("insert", box(width, depth: 34mm, height: 14mm, center: (0mm, -2mm, 11mm))?)?

    let order = assembly_order(base: [housing], steps: [insert_step(bracket, Y, 80mm)?, insert_step(insert, Y, 80mm)?])?
    design(
        parts: [bracket, insert, housing],
        fits: [
            rests_on(bracket, housing)?,
            rests_on(insert, bracket)?,
            clearance(bracket, insert, .Sliding, pulled: Z * 1mm)?,
        ],
        requirements: [order],
    )
}
```

All fits hold here whichever way the insert comes. Only the order tells that it has to come from the front: with `insert_step(insert, -Z, 80mm)?` the
answer is `step 2 does not work: insert goes toward -z and meets housing`. A recipe with a rail in a cabinet is in
[a rail and a slide](recipes.md#a-rail-and-a-slide).

## Playback in the viewer

`viewer.html` plays each motion that has a requirement, and each assembly order. You do not need to add anything for it, and the page contains no
generated script: the axes, moves and steps are stored as data.

- Both the full export and `--viewer-only` show moving reference parts. All pieces of a split part move together
- **Play** in the toolbar appears when there is something to play, and opens the controls below the part. Use them to choose the motion or the order,
  play and pause (or press Space), seek with the slider, change the speed, and rewind all parts
- A motion plays back and forth, and one that ends where it began loops. An assembly plays step by step and ends when all parts are in place
- A model whose checks fail has no export, and therefore no viewer. The answer gives the drive position or the step at which parts collide

Other controls help you inspect a mechanism:

- The pill in the bottom left shows the overall width × depth × height in millimeters. It covers the parts that show, and in **Build Plate** those on that plate.
  Press it to draw the three sizes beside the part
- The cube in the bottom right shows which way X, Y and Z run. Press a face or a corner to look from there, or drag the cube to turn the part. With the keyboard, move to a
  face and press Enter. Hover over the cube to show the home button. **Reset view** (or `R`) frames all parts from the default corner
- On a phone the tools are below the part. Where the page gives the part only a low frame, they are in the **Tools** menu in the top right
- **Explode** moves the parts apart and opens a slider for how far. **Reassemble** beside the slider returns exploded parts to `0%` and rewinds any active motion or assembly track back to its assembled place
- **Ghost** next to a part makes it a transparent shell with visible edges, so that you can see gears, slides and springs inside. **Only** hides all others
- The page adapts to a frame of any size, such as an `<iframe>` in your own page. A same-origin host page can drive it with `postMessage({ type: "fcad:viewer", action })`, where `action` is `"assemble"`, `"explode"` (with optional `percent` clamped to `0..100`), `"play"`, `"pause"`, or `"rewind"`
- The host page can also carry the view, including zoom, pan and orbit, from one viewer to the next. Read it from the old page with `iframe.contentWindow.fcadViewer.view()`, put that text in the `data-fcad-view` attribute of the `<iframe>`, and then load the new page. This also requires the same origin
- To show a new version of the same model without loading a page, call `iframe.contentWindow.fcadViewer.updateHtml(html)` with the text of its `viewer.html`. The page takes the
  model from the text, never its scripts, and keeps the camera, the mode, the cut and the other settings. It returns `false`, and changes nothing, if the text has no model that it can show

## A link to a view

The URL fragment describes what the page shows, and updates as you interact. All keys are optional:

| Key | Example | What it does |
|---|---|---|
| `view` | `view=front`, `view=plate-2,top` | `assembled` or `plate-` with a number, and one of `iso`, `front`, `back`, `left`, `right`, `top` and `bottom` |
| `up` | `up=y` | Which axis points up, such as `y` for an object that hangs on a wall |
| `cut` | `cut=x:50%`, `cut=-z:30` | Use `%` or a signed axis for percent. An unsigned axis with a bare number gives a position in mm. A `-` keeps the lower side, and a `+` the upper one |
| `explode` | `explode=40` | How far the parts are moved apart, in percent. Bare numbers from 0 to 1 are fractions |
| `dims` | `dims=on` | Draws the overall sizes beside the part |
| `track` | `track=1:25` | The number of the motion or order, and its playback position in percent |
| `hide`, `ghost` | `hide=lid,base` | Part names separated by commas. A comma inside a name is `%2C` |

For example, `viewer.html#view=front&cut=y:50%&ghost=base` looks into a box from the front.

## A quick look

```sh
feruscad export box.fcad --viewer-only
```

This runs the usual checks, and writes only `viewer.html` and `report.json`. It skips the slow outputs: slicer files, STL files,
pictures and the thin-wall search. It ignores the part positions in `part-order.json`, so it is never refused with `order_changed`
because a part was added or removed. Files of an earlier export are kept, and `check` reports them as stale until you export again. Do that before you print.
Files that you modified by hand are reported as `changed`, because no export replaces them.
