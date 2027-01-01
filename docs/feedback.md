# Check a fit before you print the full part

Print a small test piece, record how it went together, and ask that record for the
gap of the next part. The [`feruscad fit`](#find-the-gap-for-a-fit) commands (version `0.4.0` or newer) do this for
a pin in a hole and a tab in a slot. `feruscad::feedback` has the same in Rust, and also
corrects [measured sizes](#measure-sizes-from-rust). Keep the print orientation, filament and
slicer settings the same as for the full part.

## Find the gap for a fit

A gap that is snug around a 4 mm pin can need force around a 10 mm tab, so one number does
not go for every size. Ask the log first, print a coupon only if it has no answer, and
record every trial:

```sh
feruscad fit query --kind tab-in-slot --size 6 --want snug --filament "PLA Pro" --slicer "Orca 2.3, 0.20 mm Standard" --nozzle 0.4 --layer 0.2 --walls 3 --flow 98 --temp 210
feruscad fit coupon --kind tab-in-slot --size 4 --size 10 --steps=-0.03,0,0.03,0.06 --per-side
feruscad fit record --manifest out/fit-coupon/coupon.json --trial 4@0=snug --trial 10@0=press-required --trial 10@03=snug --id plate-7 --date 2026-12-20 --outcome worked --filament "PLA Pro" --slicer "Orca 2.3, 0.20 mm Standard" --nozzle 0.4 --layer 0.2 --walls 3 --flow 98 --temp 210
```

Three things have names of their own, and none of them says anything about the others by itself:

| What | Names | Where it comes from |
| --- | --- | --- |
| The fit that you **want** | `loose`, `sliding`, `snug`, `press` | You, with `--want` |
| The gap that is **drawn** | `clearance (+)`, `line-to-line (0)`, `interference (−)`, per side or in total | The model |
| The fit that somebody **observed** | `loose`, `sliding`, `snug`, `press-required`, `wont-fit` | A trial, with `--trial` |

### An example: "Make this a snug fit on my printer"

A 4 mm pin goes into an upright hole. The profile has the `name` of the printer, or `--printer` gives it, and the slicer has the rest of the setup.

**1. Ask for the fit that is wanted.**

```sh
feruscad fit query --kind pin-in-hole --size 4 --want snug --profile printer.json --filament "PLA Pro" --slicer "Orca 2.3, 0.20 mm Standard" --nozzle 0.4 --layer 0.2 --walls 3 --flow 98 --temp 210
```

**2. Draw what the trials support.** Say the answer starts like this:

```text
snug at 4 mm: draw 0 mm per side, 0 mm total, which is line-to-line (0)
  the opening is 4 mm wide for a mate of 4 mm. In a model: `line_to_line(a, b, around: Z)?`
```

Then the hole is 4 mm wide, and `line_to_line(plate, pin, around: Z)?` checks the drawing. With +0.05 mm per side the hole would be 4.1 mm wide, with
`clearance(plate, pin, gap: 0.05mm, around: Z)?`. Draw this width as it is, without `printer.hole(..)`, as the trials have all that the printer does to a hole
in them.

**3. Keep a gap that somebody chose.** If the model or the user already has one, such as 0.1 mm per side, add `--at-gap 0.1 --per-side`. The
answer says whether prints support it for a snug fit, and which gap they do support. It never puts one in the place of the other. Tell the user about the
difference, and change the gap only when they say so.

**4. Print a coupon if the answer has no gap.** It then ends with the command for one, here for a pin that nobody has tried:

```sh
feruscad fit coupon --kind pin-in-hole --size 4 --steps=-0.05,0,0.05,0.1,0.15 --per-side --orientation upright
```

Log what the user felt with `feruscad fit record`, and ask again.

### Print a fit coupon

`feruscad fit coupon` writes a gauge with an opening for every size and step, and one
mate for each size. It passes all checks of a design and keeps off the
[blocked areas](printers.md#blocked-areas-of-the-bed) of the bed.

| Option | What it does |
| --- | --- |
| `--kind` | `pin-in-hole`, `tab-in-slot`, or `hole-gauge` for a bought pin, which has no mate to print |
| `--size MM` | The diameter of the pin or the width of the tab. Repeat it, as fits change with the size |
| `--steps MM,MM` | The gaps to try, in whole hundredths. Below zero the mate is larger than its opening |
| `--per-side` or `--total` | What the steps count: the room at one wall, or at both walls together. One of the two is required, as they differ by a factor of two |
| `--orientation` | `upright` by default. With `sideways` the gauge stands on its edge, so that its openings go along the bed. The mates always print upright |
| `--depth MM` | How deep the openings are, 5 mm by default |
| `--printer`, `--out`, `--anew`, `--json` | As for `export`. The folder is `out/fit-coupon` by default |

The gauge has engraved digits of 5 mm. Each row starts with its size, and below that is an underlined
**S** for steps per side or a **T** for total ones. Below each opening is its step in
hundredths of a millimeter: `-03` is −0.03 mm, `0` is no gap, and `05` is 0.05 mm. Each
mate has its size on its base.

`coupon.json` lists the openings and the mates. Every opening has its `feature` name, such as
`4@-03` for the size of 4 mm at `-03`, its `mark`, `kind`, `orientation`, `nominal_mm`,
`target_mm` as drawn, `depth_mm` and `designed_gap`:

```json
{ "per_side_mm": -0.03, "total_mm": -0.06, "basis": "per_side", "designed": "interference" }
```

Print the coupon as it is, without scaling or hole compensation in the slicer. These coupons
have not been test-printed yet. Their geometry is checked, but nobody has tried the procedure by hand.

### Record a fit

Try each mate in its row from the loosest opening on, and name every opening that you tried:

| Fit | What you feel |
| --- | --- |
| `loose` | It wobbles or falls through |
| `sliding` | It moves with a light push, without wobbling |
| `snug` | It goes in by hand and holds |
| `press-required` | It only goes in with force or a tool |
| `wont-fit` | It does not go in, also with force |

`--trial 4@0=snug` is a trial, and `--trial 4@0=snug:3.97` also has the caliper reading of the
opening. For a part that is no coupon, describe its openings yourself:

```sh
feruscad fit record --kind pin-in-hole --size 6 --per-side --feature latch=0.05 --trial latch=sliding --model latch --revision a1b2c3 --id latch-2 --date 2026-12-21 --outcome worked --filament "PLA Pro" --slicer "Orca 2.3, 0.20 mm Standard" --nozzle 0.4 --layer 0.2 --walls 3 --flow 98 --temp 210
```

The log is the nearest `fit-log.jsonl`, from the folder of the command up to the root of the
Git repository, or a new one beside `printer.json`. `--log` names another file. If the log is a symbolic link,
the first record creates its target in the existing folder. Each print is one line, and a
command only ever adds one. It refuses a known `--id`, an unknown opening, an
opening that is named twice, and a log with a broken line, and leaves the file as it was.

### Query the gap for a fit

`feruscad fit query` answers for one kind, orientation, size and setup. `--want` names the fit, and
without it the answer covers all four. A supported answer has the gap per side and in total, the width of the
opening, and the call that checks it in a model. For a positive clearance below 0.000001 mm per side,
the command gives the dimensions alone because the check cannot resolve the gap.

`--at-gap 0 --per-side` asks the other way around: which fit that gap gave. Together with `--want` it is a gap that you
chose. It stays, and `chosen_gap` in the JSON has a `verdict`: `gives_desired_fit`, `gives_another_fit` or `unknown`.

The command exits with 0 if the log supports an answer, and with 1 if not. For a chosen gap only `gives_desired_fit` exits with 0.

| `status` in the JSON | Meaning |
| --- | --- |
| `supported` | Prints agree. The answer has the `recommended` gap, every trial behind it, and the next tighter and looser gap |
| `uncertain_across_sizes` | Nobody tried this size, and the next smaller and larger sizes do not support the same answer |
| `outside_measured_range` | The size is smaller or larger than everything that was tried |
| `conflicting_evidence` | The same gap gave two fits, or a tighter gap gave a looser fit |
| `insufficient_evidence` | The size was tried, but nothing gave this fit |
| `no_matching_evidence` | No usable print has this setup, kind and orientation |

Only `supported` is a gap to draw. The other answers show what was tried, and end with the
`fit coupon` command that would find out. These rules decide:

- A trial within 0.05 mm of the size counts as that size
- For a size between two tried ones, both have to give the desired fit at the same gap, and the same fit at
  every gap that both have. Their numbers are never averaged, and nothing goes beyond the tried sizes
- Of several gaps that worked, the recommended one has the most prints, then the most room to a gap that
  gave another fit, and then the least gap or overlap
- One print is enough for an answer, and the text says when there is only one. It cannot show how much prints differ

### When a print counts

The whole setup has to match: printer, profile, filament, slicer, nozzle, layer, walls, flow and
temperature. If nothing matches, the answer names the settings in which the nearest prints differ. A print without `--flow` or
`--temp` stays in the log but never answers, and neither does one with `--outcome failed:warped-or-bed-lift`.

The profile counts by its digest. **An edit of `printer.json` changes the digest, and earlier
prints no longer match.** If the edit has nothing to do with the fit, pass the old digest from
the log as `--profile-digest`. A coupon is drawn from its sizes and steps alone, so no
value of the profile changes its openings.

## Line-to-line fits with no gap

On some printers parts are snug with 0 mm between their walls. Say so, instead of asking for a small
gap that is not there:

```fcad
fn build() -> Result<Design> {
    let plate = box(width: 30mm, depth: 30mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    let slot = box(width: 10mm, depth: 16mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let holder = part("holder", plate.cut(slot)?)?
    let tab = part("tab", box(width: 10mm, depth: 16mm, height: 12mm, center: (0mm, 0mm, 6mm))?)?
    design(parts: [holder, tab], fits: [line_to_line(holder, tab, around: Z)?])
}
```

`line_to_line` passes if the walls are at most `within` apart or that deep in each other, which is 0.02 mm unless you
say otherwise. If the kernel cannot tell how the walls lie, the check does not pass. The gap is taken where the two parts are
closest, so a part that stands on the floor of its slot passes with any gap at its sides. Ask for the sides with
`around: Z` or `along: X`.

When a split part has a filament, its pin gaps can depend on the material. A saved parametric
model leaves these piece and pin checks unchecked. Run the original design to measure them.

| Drawn as | Call | In the report |
| --- | --- | --- |
| A gap | `clearance` | `clearance (+)` |
| No gap | `line_to_line`, or `seats` with a [`reference`](reference-parts.md#parts-that-touch) | `line-to-line (0)` |
| An overlap | `press` | `interference (−)` |
| What the profile has for a class | `fit_of`, or `clearance` with a class | One of the three |

The report gives each gap per side and in total. It says **how the parts are drawn, and nothing about how
they feel**: only a trial tells whether 0 mm slides or needs a hammer. `clearance` stays strict and refuses
a length no larger than its tolerance, as parts that touch would pass. For a small signed target,
set a tighter tolerance, for example `clearance(plate, pin, gap: 0.02mm, within: 0.01mm, around: Z)?`.
Use the actual hole axis for `around` or the slot width direction for `along`. For a seated clearance,
use `pulled` to lift the mate off the floor before measuring.

If a coupon shows that a class needs no gap at the sizes that you print, write `"snug": { "value": 0, "source": "measured" }` into
the profile. One number goes for every size there, so give a size with another gap a length of its own.

## Measure sizes from Rust

### Print a gauge to measure

```rust
use feruscad::feedback::CouponSpec;
use feruscad::{Design, Exceptions, Printer, mm};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let coupon = CouponSpec::PegInHole {
        nominal: mm(6.0),
        clearances_mm: vec![0.1, 0.2, 0.3],
        depth: mm(4.0),
    }
    .build()?;
    let sheet = serde_json::to_string_pretty(&coupon.manifest)?;
    assert!(sheet.contains("hole-3"));

    let design = Design::new(&Printer::unmeasured(), coupon.parts, vec![], vec![])?;
    design.verify(&Exceptions::none())?;
    Ok(())
}
```

Use your own printer profile for the final check. Export the verified design
and keep the sheet with it. The notch marks the smallest opening. In this
example the holes measure 6.1, 6.2 and 6.3 mm in the drawing. Try the same
6 mm peg in each one. The peg is the last entry on the sheet.

Use `HoleGauge` for a pin you already have. Its offsets can be positive or
negative. Use `SlotFit` for a tab. For slots and peg holes the clearance is
the **total** increase in width or diameter. Each step must be distinct.
The 0.3 mm chamfers give the first layer room to spread and guide the part
into the opening. Measure the straight section between them. A plate thinner
than 1.6 mm is refused, as it leaves less than 1 mm of straight wall.

Print the coupon the way it was built. Its holes, slots and peg then stand
upright, and the sheet records that. It gives no information about sideways holes.

Use `CouponSpec::Fit` for the coupon of `feruscad fit coupon`, with signed steps, several sizes
and marks. `coupon.design(&printer)?` gives the design to verify.

### Record a physical print

Give each print a unique ID. Save one `PrintRun` object per line for
`PrintLog::from_jsonl`, or read a JSON array with
`serde_json::from_str::<PrintLog>`. Blank lines are skipped. This log has the
first coupon of a setup and a later print:

```jsonl
{"id":"bench-017","date":"2026-12-15","model":"peg-gauge","revision":"f6da320","setup":{"printer":"bench","profile_digest":"abc123","filament":"PLA white","slicer":"Orca 2.3, 0.20 mm Standard","nozzle_mm":0.4,"layer_mm":0.2,"walls":3,"flow_percent":98,"temperature_c":210},"outcome":"Worked","checks":[{"feature":"hole-1","kind":{"HoleDiameter":"Upright"},"nominal_mm":6.1,"prediction":"Uncalibrated","actual_mm":5.92,"fit":"TooTight"}]}
{"id":"bench-021","date":"2026-12-18","model":"hinge","revision":"0c41d7e","setup":{"printer":"bench","profile_digest":"abc123","filament":"PLA white","slicer":"Orca 2.3, 0.20 mm Standard","nozzle_mm":0.4,"layer_mm":0.2,"walls":3,"flow_percent":98,"temperature_c":210},"outcome":{"Failed":{"modes":["WarpedOrBedLift"]}},"checks":[{"feature":"pin bore","kind":{"HoleDiameter":"Upright"},"nominal_mm":6.2,"prediction":{"Predicted":{"mm":6.02,"source":"calibration of bench-017 to bench-020"}},"actual_mm":5.7,"fit":null}]}
```

**The size.** Copy the drawn size into `nominal_mm`, with any step or
allowance already in it. Enter only a caliper reading in `actual_mm`, read to
0.01 mm. Sizes must be finite and positive.

**The prediction.** Write `"Uncalibrated"` when there was no earlier data
for the print, as for a first coupon. Otherwise keep the estimate from before the
print and record its source. In Rust,
`target.measured(PriorPrediction::Uncalibrated, Reading::try_from(5.92)?, Some(FitResult::TooTight))`
copies the name, kind and target for you.

**The orientation.** Every kind except `Height` records how the feature stood on
the bed: `"Upright"`, `"Sideways"`, or `{"Leaning":45}` in whole degrees from
upright. Use the axis of a hole, peg or thread, and the walls of a slot,
gap or width. The top of a sideways hole can sag, so always measure one across
its smallest diameter.

**The setup.** `flow_percent` and `temperature_c` are optional, but a run
without them cannot be used for a calibration. `Printer::digest` returns a string
for `profile_digest` that changes with any value or the name of the printer
profile. It covers no slicer settings. Name the print preset in `slicer`, and
use a new name when you change the preset, such as its speed or its hole
compensation.

**The outcome.** Use `"Worked"`, `"Partial"` or a failure such as
`{"Failed":{"modes":["WarpedOrBedLift"]}}`. A gauge with a hole that is too
small for the peg has still worked: record that in `fit`. For a `Partial`
print, enter readings only for features that came out whole. If nothing can be
measured, record `"checks":[]`. Keep all readings from one print together.

**The trials.** `feruscad fit record` puts how mates went together into `trials`, which may be left out:

```json
"trials": [{ "feature": "4@0", "kind": { "PinInHole": "Upright" }, "nominal_mm": 4, "designed_gap": { "value_mm": 0, "basis": "per_side" }, "observed_fit": "Snug", "engagement_mm": 5, "actual_mm": 3.97 }]
```

The `kind` is `PinInHole`, `TabInSlot` or `HoleGauge` with an orientation. `nominal_mm` is the drawn size of the
mate, without the gap.

`query_fit` takes a `DesiredFit` and answers like `feruscad fit query`. `own.recommended` is the gap, `own.opening(mate)` the width to
draw, and `PartFit::of_gap(&plate, &pin, own.recommended)?` the fit that checks it. `observed_fit` tells which fit a gap gave, and
`review_gap` compares a gap that somebody chose without changing it.

### Check the calibration

Turn the setup into a `KnownSetup` with `KnownSetup::try_from(setup)?`, which
refuses one without flow or temperature. Then call
`calibrate(&log, &setup, CheckKind::HoleDiameter(Orientation::Upright))`.

These rules decide what counts:

- All setup fields, the kind and the orientation must match
- Runs with an unrecorded flow or temperature are excluded, because nothing shows
  that they match
- `Failed` runs are excluded for any failure mode, because a fused or lifted
  feature does not represent the usual size. `Worked` and `Partial` runs count
- Runs of different models and revisions are used together, because the error is
  assumed to belong to the setup. If one model behaves differently, calibrate
  from a log with only its runs

Each status has `counts` with the `worked` and `partial` runs in the fit and
the `failed` and `unrecorded` runs that were excluded. `failed` counts every
failed print of the setup, even without a matching reading. A calibration only
describes prints that do not fail, so check that number too.

- No usable runs give `Uncalibrated`. One or two give `InsufficientSamples`.
- From three runs, `Calibrated(summary)` gives each run equal weight. Bias is
  the mean of the run averages of actual minus nominal. A bias of −0.18 mm
  gives a prediction of 5.82 mm for a 6 mm hole.
- `summary.predict(Size::try_from(6.0)?)` gives the estimate and an interval.
  The half-width is the largest of twice the sample standard deviation of
  the run averages, the largest deviation of any reading's error from the
  bias, and 0.01 mm. Calipers round each reading by up to 0.005 mm, so equal
  readings do not make the size exact. The lower limit stops at zero. Future
  prints can fall outside the interval.
- `summary.measured_range()` returns the smallest and largest nominal size with a
  reading. `predict` refuses a size outside of it with
  `Unpredictable::OutsideMeasuredRange`. Print a coupon near the size you need.
- `summary.size_variation()` tells whether one bias goes for every size. With `Differs`, every print of one size is off by
  more than every print of another one, and the mean is right for neither. Calibrate from prints of the size that
  you need then. `Unclear` rests on a single print, and `OneSize` cannot tell
- `summary.models()` and `summary.revisions()` return how many different designs
  the runs come from.

With at least four usable runs, `validate_calibration(&log, &setup, kind)`
holds out each complete print in turn and fits the others. With fewer it
returns `None`.

- `accuracy()` compares the mean absolute error before and after correction,
  and has the maximum corrected error. It covers the readings that have a
  prediction, and `coverage_of_predicted()` is the fraction of those inside
  their intervals.
- `unpredicted()` lists every other reading with its run, feature, size and
  reason. The smallest and largest sizes end up here when only one print has
  them. Repeat those sizes in another print to test them.
- `coverage_of_all()` takes all readings and counts one without a prediction
  as a miss.

### Correct the next part

A bias and an allowance have opposite signs. The bias is the deviation that the printer
adds to a drawn size, and the allowance is what you add to compensate for it. If
upright holes have a bias of −0.18 mm, a hole drawn at 6.18 mm should measure
6 mm. As a profile that is `hole_allowance_mm: 0.18`, or in Rust
`printer.with_hole_allowance(mm(-summary.bias_mm()))?`.

- Correct once. `printer.hole(..)` adds the allowance to the drawing, so do
  not also draw the hole larger or turn on hole compensation in the slicer
- `hole_allowance_mm` is for upright round holes only
- The hole then measures as wide as the rod. Add the gap of a fit for a rod
  that has to move
- `fits_mm` holds gaps on **one side** and no bias. For a slot and a tab, the
  real total gap is the drawn one plus the bias of the slot minus the bias of
  the tab. A negative slot bias makes it smaller

The [calibration plate](printers.md#print-the-calibration-plate) finds the
allowance by trying a rod instead of measuring, so the two can differ a
little. These estimates leave the printer profile and recorded predictions
unchanged.
