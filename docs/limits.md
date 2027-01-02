# Limits

What a printer can do, and what FerusCAD cannot check. **Geometric clearance alone cannot establish strength.** A part that passes every check can still break or fail at its job.

## What no check tells you

| Not checked | What to do |
| --- | --- |
| A part, a hook or a clip is too weak | Print it, and load it carefully. Parts split most easily between two layers, so orient the part to carry the load along the layers |
| A clip does not bend far enough, or breaks | A `.fcad` assembly order treats the clip as rigid. For a cantilever clip you pinch before insertion, see [`FlexInstall` in Rust](motion.md#cantilever-clips-in-rust) |
| A spring is too soft or too stiff | Print it and try |
| A part has no way into its place | A static `clearance` checks only the modeled position. Add an [`assembly_order`](motion.md#the-order-of-assembly) with one `insert_step` per part. Check for short strokes and omissions in [procedure coverage](motion.md#procedure-coverage). For a part that changes orientation during insertion, see [multi-move paths](motion.md#tilt-and-multi-move-paths) |
| A hinge, a slide or a lid jams in use | Add a `motion` (`keeps_clear`), `slide`, `turn` or `mechanism` check along the travel path. These `.fcad` checks omit friction, torque, elastic deformation and unmodeled tilt |
| A floor or a lid is too thin | Use at least 0.8 mm. A floor of 0.1 mm passes every check, so look at the section view in the picture |
| A hole is in the wrong place, or missing | Compare the volume, and look at the picture |
| A cutter ended just below the surface | Extend it 1 mm past the surface. The check passes a skin of any thickness that is left behind |
| A screw, a bearing or a motor has no room | Add it as a [reference part](reference-parts.md), and `overlap` finds what blocks it |
| The plastic softens in a hot car | Choose another material |

Rust's [`SnapFitOptions` and `SnapLatchOptions`](joints.md#what-the-check-proves) estimate strain and check
room to flex separately from insertion at full deflection. They omit the intermediate bending path.

`FlexInstall` checks that the rigid core and pinched arms clear a straight path and the arms have room
to spring back at the seat. Analytic screening can flag excessive strain but cannot confirm installation.
A pass requires a printed coupon matching the arm's material and orientation. Its tests must cover the
required strain, travel and cycles. The coupon and arm must both fit the beam model, and the arm must
stay within the safe strain limit.

For removal, request a separate check of straight pusher access to every arm and withdrawal along the
entry path. It assumes you can keep the arms pinched on the way out.
Test the printed clip for release, holding force, layer strength and fatigue.

Beam-strain checks also omit three common printed-latch failures:

- **Sharp roots:** stress gathers in a sharp inner corner where an arm meets the part. The arm can
  crack there or stay bent even if its calculated strain is well below the allowed one. Fillet the root.
  For a `CantileverBeam`, round only the side away from the pinch, which is the side that stretches.
  Material on the other side is in the way of the arm, and `FlexInstall` fails with `SpringRoomBlocked`.
- **Bending too far by hand:** if there is a wide gap behind an arm, a finger can push it farther than
  the check assumes, unless a stop limits it. An arm of a tough filament such as PLA+ often does not
  break then. It stays bent a little and no longer snaps back. A rough common rule for PLA that bends
  many times is 0.5–1% strain, far below the elongation at break in a data sheet.
- **Shallow catches:** the nozzle rounds the sharp edges of a hook, and use wears them down, so a
  shallow hook holds less than its drawing says. In a `.fcad` model, `deeper_than` refuses a hook that
  catches less than [the length that you state](motion.md#the-length-for-a-latch). It says nothing about
  the force that the hook holds.

The numbers on this page come from the program, or are common rules
where the page says so.

## What the checks warn about

These values are for a 0.4 mm nozzle. A warning does not stop the export. It appears on a line that starts with `warns`:

| | Threshold | What to do |
| --- | --- | --- |
| `overhang` | More than 1 mm2 of downward-facing area is within 40 degrees of horizontal, and is not one of the short spans below | [The table below](#does-it-need-supports) |
| `mid-air` | An edge or a tip starts with nothing below it | Rotate the part, connect it with a slope, or add supports |
| `body-width` | A wall or a letter stroke is narrower than 0.5 mm, or 0.55 mm on the bed, seen from above | Make it wider. A load-carrying wall needs 1.2 mm or more |
| `foot` | A part is tall relative to its footprint, see below | Lay it down with `print:`, or give it `brim: .Width(5mm)` |
| `foot` | The center of mass of a part taller than 25 mm is not above its footprint | Rotate it, or use the brim that the warning names |
| `hollows` | A cavity is closed on all sides | Cut an opening, or leave it if nothing has to come out |

A part 25 mm tall needs a footprint about 5 mm wide, one of 50 mm needs 10 mm, and one of 130 mm needs 15 mm.

These stop the export:

| | What it means |
| --- | --- |
| `bodies` | The part is in separate pieces |
| `contact` | Less than 10 mm2 of the part touches the bed. Turn it onto a flat side |
| `overlap` | Two parts occupy the same space |
| `clearance` | The gap between two parts differs by more than 0.02 mm from the gap you asked for |
| `tolerance-stack` | A gap, an axis or a step can exceed its limits over [the tolerances that you gave](tolerance.md), or it cannot be proven to stay within them |
| `bed` | The part is larger than the bed. It must fit parallel to the sides of the bed, so a long bar that would only fit diagonally is refused too. [Cut it into pieces](recipes.md#longer-than-the-bed) |

## Wall width

`body-width` checks each body in its print position. It measures across the wall at several heights, including
narrow places between holes or beside grooves. The default widths scale with nozzle diameter. A positive
`least_width` replaces both limits and stops export if a wall is too narrow. It applies before first-layer
relief. A value of zero skips the check.

The first cut is normally 0.1 mm above the bed. A lower ledge can move the cut down.
The check looks for narrow places from that cut up, including necks below 0.1 mm.

A thin foot on the bed or on solid material counts. A gap below a tip keeps it clear of the bed,
even within the first layer. A blunt raised stroke must reach the width limit before it joins its plate.
Thin bars with pointed tops also count.
The check leaves out floor and roof thickness, including webs less than 45 degrees from level.
It also leaves out these features.

- A tip that widens steadily from air into a wider body, up or down or seen from above. Its end can be sharp,
  flat or round
- A sharp bump that tapers to zero in less than 0.4 mm on solid material
- A tapered rib that projects at most 1 mm from a wide wall, measured from the wall face to the free end
- A V-shaped transition at most 0.2 mm high that widens steadily by at least 2 mm per mm of height.
  If it reaches the width limit and is more than 0.01 mm high, it must start at no more than 20% of that
  limit. A transition that opens sideways has no starting width limit
- Seams less than 0.005 mm high

A tip has to widen by at least 0.14 mm per mm of length, or about 8 degrees. If more than 4 mm of the tip is
narrower than the limit, the rate must be at least 0.26 mm per mm, or about 15 degrees. The check measures
the rate over the full length and over 0.2 mm sections, both upright and seen from above. A fast start cannot
make up for a long section that opens too slowly. A blade that widens by 0.15 mm per mm passes a limit of
0.5 mm and fails one of 1 mm.

The tip ends where it first reaches the width limit. A narrow neck behind the wide part still counts.
A thin bridge between two blocks counts even if it widens steadily from one block to the other.
Seen from above, the width of a tip is the distance between its two sides. Its end does not reduce that width, but
holes, slots and notches behind the end do.

A foot that leans by a fraction of a degree still stands on the bed. It counts where it is wider than 20% of the limit
within 0.001 mm of its lowest point. A foot narrower than that counts as a sharp edge once it leans.

A ridge with a flat crest that slopes along its length is a long tongue in every layer. A crest of 0.2 mm that slopes by
5 degrees, on sides that open by 0.8 mm per mm of height, is narrower than 0.5 mm for about 4 mm in each layer. Such a
tongue counts unless it opens as fast as a tip has to, which takes a slope of about 10 degrees here. The check does not
warn about a level crest or a sharp one with the same sides.

If the check cannot finish the search, settle a measurement at a place or follow a stroke to both ends, it reports
`NotClear` unless it has already found a thin wall. A stroke that stays thin for longer than any tip may is a wall, even if
its ends are not clear. Check the wall and the letters in the slicer.

## What the evidence covers

Mesh checks and direct face counts can cover all discrete cases in the represented mesh. Size, gaps and continuous slide or turn
checks use geometric or numerical bounds within their documented tolerances. The support classifier, bridge reach, mid-air starts
and the `body-width` check use finite probes. A failed packing attempt reports what fits in the layouts that the packer tried. The separate optional thinnest-wall summary searches all wall candidates in the modeled
solid. If it runs out of time, it reports no measurement. A path supplied as a function is sampled, even when clearance is bounded
on the interpolation. `check --ends` samples the input space.

Printer defaults are assumptions. A geometric result against a default bed or fit uses that value as its limit, and the report
does not supply evidence that the physical printer has that bed size or makes that fit.

## Does it need supports?

These features print without supports, and `overhang` does not warn about them:

- A flat roof between two walls that are up to 20 mm apart
- A ledge supported on one side that extends 0.6 mm, or 1 mm if it is no longer than 10 mm
- A horizontal round hole up to about 8.5 mm in diameter
- A rounded bottom edge with a radius up to 2 mm

For everything else, use the first row that matches. **These are common rules for PLA and a 0.4 mm nozzle. This project has not
tested them:**

| Overhang | What it needs |
| --- | --- |
| A horizontal round hole up to 20 mm in diameter | Nothing, if a rough top is acceptable. Otherwise [a roof of 45 degrees](recipes.md#a-large-hole-from-the-side) |
| A horizontal round hole larger than 20 mm | A roof of 45 degrees, or supports |
| A rounded bottom edge with a radius up to 5 mm | Nothing, but its lowest part prints rough. A 45-degree bevel prints cleanly |
| A rounded bottom edge with a radius above 5 mm | A 45-degree bevel below it, or supports |
| A ledge supported on one side, up to 3 mm wide, such as the hook of a clip | A slope of 45 degrees below it |
| The same, wider than 3 mm | A slope of 45 degrees, another orientation, or supports |
| A flat roof that spans more than 20 mm from wall to wall | Supports, or another orientation |
| The ceiling of a closed cavity | An opening, since supports cannot be removed. Or make the ceiling a cone |

If an overhang is acceptable, declare it in the model. `part("jar", jar, most_reach: 2mm)?` accepts overhangs that extend up to 2 mm from the
supporting wall, where a flat roof between two walls counts with half its span. `most_overhang: 60mm2` accepts that much area. **Anything larger
then stops the export.** For supports, write `supports: .Everywhere`.

## Checks over input ranges

A [range check](command.md#all-sizes-at-once) visits discrete products within a build budget. For continuous sizes, scalar bounds cover
supported expressions in explicit guards. A possible zero divisor in a straight-line scalar division or remainder leaves a box
open, as does a division whose result may overflow. A computed measurement, a guard inside a helper or loop, and an unsupported
scalar function can leave a guard open. Dependency matters: two reads of the same input are bounded independently, so a narrow
range can require further splits.

Mesh validity, geometry requirements and dimensional relationships calculated from the finished geometry are checked at sample points.
A narrow interval of bad geometry can fall between all the samples. Text inputs leave their character-count domain open.
External file contents are held at the declared defaults when checking ranges.

## What the program cannot do

- **Curves are made of flat facets.** They stay within 0.01 mm of the true curve on a cylinder or a cone, up to 0.02 mm on a sphere or a torus,
  which curve in two directions, and deviate more at rounded corners. A round part therefore has slightly less volume than the formula gives, and no
  setting makes the facets finer
- **Rounds need room.** `fillet` and `chamfer` refuse a size that does not fit. Select all edges that meet at a corner in one step, since a
  second round across the first one is often refused
- **`shell` refuses some shapes.** `any_shell` tries the exact method too, and then builds the wall on a grid. Its `.way` gives the error of the grid
- **Model joint geometry explicitly in `.fcad`.** There is no built-in call for a hinge, a clip, or a ball joint, so you model them as in [recipes.md](recipes.md). `motion` (`keeps_clear`, `stays_down`), `slide`, `turn`, `mesh`, and `mechanism` check geometric clearance along declared travel, and `assembly_order` along straight assembly paths, but they do not model friction, holding torque, or snap-clip deflection
- **Limits stop a model** that builds for more than 120 seconds, creates a solid of more than 4 million triangles or needs more than
  4 GB of memory. The error names the limit
- **A design has at most 36 plates**, because OrcaSlicer cannot open more in one file

Gaps, holes and the bed size are estimates until you [measure your printer](start.md#measure-your-printer).

## Optimization limits

The optimizer samples continuous quantities and large integer ranges. A narrow feasible region can
fall between samples, and local refinement can finish near a local minimum. The result names the
best feasible build actually found. With a time cutoff, faster and slower runs can complete different
numbers of candidates, even though the candidate order is deterministic.

Geometry-based mass and cost assume a solid print in one uniform material. They omit infill
settings, support material, waste, and other costs. The time proxy is a height in mm and cannot
predict extrusion, travel, or processing time. A slicer measurement depends on its settings.
Strength requirements need independent evidence, including calibration where relevant. An
unsupported or uncertain requirement blocks feasibility.

## Continuous motion certificates

An `assembly_order` gives a bounded check of the declared rigid insertions, any driven tool paths
and the requested removals. Base parts are assumed in place. A plain order can omit parts or
start inside the obstacles' span. A verified `motion_certificate` proves the stated clearance
for its embedded geometry and motion. It says nothing about other steps. An empty
`motion_certificates` list gives no evidence of assembly.

`check --certify-motion` covers stationary parts, straight slides and fixed-axis turns.
It can use a whole convex hull or a cover of full-depth prisms from a closed triangle mesh.
The `certify-motion` command also accepts JSON requests for chained slides and turns or contact
at one fixed pose with a separating coordinate plane. A contact proof covers only that pose.
Use `feruscad-check motion` to replay a proof against its embedded geometry.
The [motion certificate guide](motion-certificates.md) lists numeric and search limits.
