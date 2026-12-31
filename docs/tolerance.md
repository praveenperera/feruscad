# Tolerances

No printed dimension matches the model exactly. A tolerance stack adds up the possible deviations and determines whether a gap, an axis or a step still
stays within its limits. It distinguishes what is **proven for every combination** from what was only **sampled**.

```fcad
//! A lid above a tray, with the possible deviations

fn build() -> Result<Design> {
    let tray = part("tray", box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?)?
    let lid = part("lid", box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 15.3mm))?)?
    let gap = clearance_stack("lid-gap", tray, lid, .AtLeast(0.1mm), tolerances: [
        part_tolerance("lid-size", lid, 0.05mm),
        part_tolerance("tray-layers", tray, printer_tolerance(.Layers)),
    ])?
    design(parts: [tray, lid], requirements: [tolerance_stack(gap)])
}
```

`feruscad check` then prints one line for the stack:

```text
holds tolerance-stack:tray+lid/lid-gap: 0.15mm (should be at least 0.1mm) [PROVEN] the gap between tray and lid stays from 0.15 to 0.45 mm in every combination of the tolerances. ...
```

## Meaning of the marks

| Mark | Basis | Verdict |
| --- | --- | --- |
| `[PROVEN]` | A range that covers every combination of the tolerances | `holds` if the whole range is within the limits, or `fails` with a combination that breaks one |
| `[SAMPLED]` | Only the combinations that were tried. Others can be worse | `not_clear`, or `fails` if one of them breaks a limit. **Never `holds`** |
| `[NOT PROVEN]` | Insufficient evidence: the parts touch as modeled, a face is missing, the budget was used up, or the facet error of a curve is unknown | `not_clear`, `fails` if touching parts break a limit, or `not_supported` if a part lacks the face that the stack refers to. **Never `holds`** |

A failing stack names the combination, as in `it is 0 mm with lid-size = +0.2 mm, tray-layers = +0.1 mm`. After `[SAMPLED]`, the text has both
the sampled range and the wider proven one. A larger gap or a tighter tolerance reduces the difference between the two.
A proven gap that starts below zero, as in `-0.126 mm`, means that the parts can touch, and gives the size of the shortfall.

The estimate in the text (RSS, 3 sigma) treats each tolerance as independent, centered in its range and six standard deviations wide. It
shows the typical result, and never affects the verdict.

## Lengths that add up

Use a chain for lengths that are not modeled in any part, or that appear only on a drawing. Each contributor is a length that counts once, or
`times` times. The chain adds them up along one direction, x unless you set `along`.

```fcad
//! A block in a gap, with washers on both sides

fn build() -> Result<Design> {
    let block = part("block", box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?)?
    let play = tolerance_chain("end-play", [
        tolerance_contributor("room", 22.6mm, .Unilateral(plus: 0.2mm, minus: 0mm))?,
        tolerance_contributor("block", 20mm, 0.1mm, of: block, times: -1)?,
        tolerance_contributor("washer", 1mm, .Unilateral(plus: 0mm, minus: 0.05mm), times: -2)?,
    ])?
    design(parts: [block], requirements: [tolerance_stack(play, .Between(least: 0.3mm, most: 1mm))?])
}
```

- The worst-case range is exact: it adds the ends of each tolerance, rounded outward. A chain never produces `[SAMPLED]`
- **Enter a length that is subtracted as a positive value, with `times: -1`.** This also reverses its tolerance: a washer that is up to 0.05 mm
  thinner leaves up to 0.05 mm more room. A minus on the length alone, as in `-1mm`, reverses the length but leaves the tolerance as
  written, so `plus` still makes the sum larger. For a symmetric tolerance, as in `0.1mm`, both give the same result
- `times: -2` subtracts one length twice, so both washers deviate in the same way. For washers that vary independently, write two contributors
- A contributor `along` another direction counts with its component along the chain, and a perpendicular one does not count
- `.Hole` and `.Shaft` are diameter tolerances. In a chain they count in full, and on a solid each wall moves by half

## Lengths between two parts

| Call | What it measures |
| --- | --- |
| `clearance_stack` | The gap at the closest point between the two. The limits `.Fit(.Sliding)` require the gap to stay in that class, closer to its gap than to that of the next class. A gap is never below zero, so `.Fit(.Press)` and a negative upper limit are refused |
| `coaxial_stack` | The distance between the axis of a round face of the second part and the axis of the first |
| `step_stack` | How much farther the second part extends in a direction, for example between two top faces |

Each takes `tolerances` of its two parts:

| Tolerance | Allowed deviation |
| --- | --- |
| `0.1mm` or `.Bilateral(0.1mm)` | Every point of the surface can be up to 0.1 mm outside or inside its modeled position, as in a profile tolerance |
| `.Unilateral(plus:, minus:)` | The same with separate values |
| `.Hole(plus:, minus:)`, `.Shaft(plus:, minus:)` | The diameter varies |
| `.Shifted(along:, plus:, minus:)` | The part is displaced along a direction |
| `.Position(radius, around:)` | The part can be anywhere in a circle. A true position of 0.2 mm on a drawing has the radius 0.1 mm |
| `.Angular(angle, around:)` | The part tilts, by at most 45 degrees |

The proof starts from the modeled gap and subtracts the maximum that both parts can move toward each other, plus the facet
error of curves. For flat walls that is exact. Two shifts of a round peg each count in full, though no single combination
uses both that way, so a round fit can be `[SAMPLED]` even if a small gap remains. Replacing two shifts with one `.Position` often proves it.

The `assumptions` of an answer list what its proof assumes:

- **A size tolerance moves each point of a surface, so a sharp corner becomes rounded.** Two cubes whose corners face each other 1.73 mm apart keep at
  least 1.23 mm if one of them is up to 0.5 mm larger. If whole flat faces move out by 0.5 mm, as in a model with larger sizes, the
  corner itself moves by 0.87 mm and leaves 0.87 mm. If two such corners are the closest points, multiply the size tolerance by 1.73
- **The triangles of a mesh are its exact shape** if no underlying surface was recorded for them, up to the precision of its points. This applies to
  STL and 3MF files, and also to threads
- Curved faces that are tangent to another one, such as a round, meet it where their facets do

The facet error is computed from the underlying surface. A free-form wall uses the bound guaranteed by the step that created it, and
keeps it when it is moved or scaled. Where the bound is unknown, as after a stretch or along most sweeps, the answer is `[NOT PROVEN]`.

## Tolerances from the printer profile

`printer_tolerance` reads the [printer profile](printers.md). It has no values of its own:

| Effect | From the profile | What it does |
| --- | --- | --- |
| `.Outline` | half of `fits_mm.snug`, or of the next looser class if that is below 0.03 mm | A wall is displaced by up to that amount, in the plane of the bed |
| `.Layers` | half of `first_layer.height_mm` | A height deviates by up to that amount, along the print direction |
| `.Hole` | `hole_allowance_mm` | A hole prints narrower by up to that amount |
| `.FirstLayer` | `first_layer.relief_mm` | The first layer is up to that much wider on each side, and the layers above are unaffected |

- Each contributor in `report.json` gives its `origin` and, when it comes from a printer,
  its `setting`. The origin is the [source of the setting](printers.md#where-each-value-comes-from).
  Even a measured snug gap gives only a rule of thumb for the position of one wall.
- For a design limit, use `manufacturing_tolerance(.Outline, plus: 0.06mm, minus: 0.04mm)?`
  (`design`). For deviations observed across prints, use
  `measured_variation(.Outline, plus: 0.06mm, minus: 0.04mm)?` (`measured_variation`).
  Both take magnitudes and have no profile setting. The Rust calls are
  `ManufacturingTolerance::given` and `ManufacturingTolerance::measured_variation`.
- On a solid, the bed and layer directions are those of the print orientation, not of the assembled object
- A reference part or a part split into pieces has no single print direction. A printer tolerance you assign to it applies in every direction
- A stack measures each part as modeled, without its `relief`, while a plain fit measures the narrowed part. For a part with
  relief, `.FirstLayer` therefore overstates the remaining spread: specify the remainder with `manufacturing_tolerance`

## Choosing by a stack

`check_tolerance_stack` takes the same arguments as `tolerance_stack` and returns the results to the model. It adds no requirement to the design, so pass the
stack to `requirements` too. `holds` is only true with a proof, and `told` has the text of the report.

```fcad
//! A lid that sits close to its tray if that is safe, and farther away if not

fn lid(gap: Length) -> Result<Part> {
    part("lid", box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 15mm + gap))?)
}

fn between(tray: Part, lid: Part) -> Result<GeometricStack> {
    let off = part_tolerance("lid-size", lid, 0.1mm)
    clearance_stack("lid-gap", tray, lid, .AtLeast(0.1mm), tolerances: [off])
}

fn build() -> Result<Design> {
    let tray = part("tray", box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?)?
    let close = check_tolerance_stack(between(tray, lid(0.15mm)?)?)?
    match close.evidence {
        .Proven(worst_min, ..) => dbg(worst_min)
        .Sampled(observed_min, ..) => dbg(observed_min)
        .NotProven(reason) => dbg(reason)
    }
    let gap = if close.holds { 0.15mm } else { 0.25mm }
    let lid = lid(gap)?
    design(parts: [tray, lid], requirements: [tolerance_stack(between(tray, lid)?)])
}
```

## In Rust

```rust
use feruscad::{
    Contributor, Design, Exceptions, Fit, GeometricStack, ManufacturingTolerance, Part, PartTolerance, Point3, PrintEffect, Printer,
    Requirement, Solid, StackEvidence, StackLimits, ToleranceChain, mm,
};

fn main() -> feruscad::Result<()> {
    let printer = Printer::unmeasured();
    let cube = |name: &str, x: f64| {
        let middle = Point3::new(mm(x), mm(0.0), mm(5.0));
        Part::new(name, &Solid::block(mm(10.0), mm(10.0), mm(10.0), middle)?)
    };
    let (tray, lid) = (cube("tray", 0.0)?, cube("lid", 10.5)?);
    let wall = ManufacturingTolerance::of(PrintEffect::Outline, &printer);
    let gap = GeometricStack::clearance("lid-gap", &tray, &lid, StackLimits::at_least(mm(0.1))?)?
        .tolerance("lid-size", &lid, PartTolerance::bilateral(mm(0.1))?)?
        .tolerance("tray-wall", &tray, wall)?;
    let design = Design::new(&printer, vec![tray, lid], vec![], vec![Requirement::tolerance_stack(gap)])?;
    assert!(design.verify(&Exceptions::none()).is_ok());

    // a chain can also be checked on its own
    let chain = ToleranceChain::new("play", vec![
        Contributor::new("room", mm(20.4), PartTolerance::bilateral(mm(0.1))?)?,
        Contributor::new("block", mm(20.0), PartTolerance::bilateral(mm(0.1))?)?.times(-1.0)?,
    ])?;
    let report = chain.judged(StackLimits::at_least(mm(0.1))?, &printer);
    assert!(report.verdict().is_proven());
    assert!(matches!(report.evidence(), StackEvidence::Proven { .. }));
    let _class = StackLimits::from(Fit::Sliding);
    Ok(())
}
```

## In `report.json`

An answer about a stack has the field `tolerance_stack`, in `feruscad check --json` as well. Unknown values are `null`.
The answer itself has `evidence` set to `proof` when a bound settles the check, `sampled` for a failure found at a single combination,
and `none` for an inconclusive or unsupported check.

| Field | Contents |
| --- | --- |
| `name` | The name of the stack |
| `evidence` | `proven`, `sampled` or `not-proven` |
| `method` | How the range was proven: `interval-sum`, `triangle-inequality` or `separating-plane` |
| `reason` | Why no range is proven |
| `nominal_mm`, `worst_min_mm`, `worst_max_mm` | The length as modeled, and the proven range |
| `estimate` | `mean_mm`, `rss_sigma_mm` and `rss_3sigma_mm` |
| `samples` | `observed_min_mm`, `observed_max_mm`, `corners_checked` and `random_samples`, if the proven range does not settle the check. `unclear_samples` counts the additional samples that produced no length |
| `contributors` | Each tolerance with its `name`, `part`, `tolerance` in readable form, `origin`, the printer `setting` that it comes from or `null`, `least_mm`, `most_mm`, `share` and `variance_share`, the largest first |
| `witness` | The combination that breaks a limit: `length_mm`, `is_at_most` if that is only an upper bound, and the `values` of all tolerances |

## Good to know

- Sampling is deterministic: the same model always tries the same combinations, selected by `seed`. `samples` is 64 by default,
  and at most 10,000. All corners are tried if there are up to 128 of them. Otherwise the check tries those that close
  and open the gap most, with a selection of the others
- Parts that touch as modeled have no initial gap. Use `press` for those
- A length counts as within a limit up to 0.000001 mm past it, because sizes such as 0.1 mm have no exact binary representation
- A size tolerance does not move an axis, so a `coaxial_stack` counts only shifts, positions and angles
- A stack covers two parts. For more, use a chain
- Deviations from loads, heat or bearing play are not included
