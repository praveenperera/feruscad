# Check a fit before you print the full part

Use `feruscad::feedback` to print a small test piece, record the result and
estimate the size of the next print. Keep the print orientation, filament and
slicer settings the same as for the full part.

## Print a coupon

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

## Record a physical print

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

## Check the calibration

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

## Correct the next part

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

| Drawn as | Call | In the report |
| --- | --- | --- |
| A gap | `clearance` | `clearance (+)` |
| No gap | `line_to_line`, or `seats` with a [`reference`](reference-parts.md#parts-that-touch) | `line-to-line (0)` |
| An overlap | `press` | `interference (−)` |
| What the profile has for a class | `fit_of`, or `clearance` with a class | One of the three |

The report gives each gap per side and in total. It says **how the parts are drawn, and nothing about how
they feel**: only a trial tells whether 0 mm slides or needs a hammer. `clearance` stays strict and refuses
a length of 0.02 mm or less, as parts that touch would pass.

If a coupon shows that a class needs no gap at the sizes that you print, write `"snug": { "value": 0, "source": "measured" }` into
the profile. One number goes for every size there, so give a size with another gap a length of its own.
