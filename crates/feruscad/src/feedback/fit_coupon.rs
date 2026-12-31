//! Gauges with openings in steps around a mate, with a number at each one

use crate::text::tidy;
use crate::{
    DesignedGap, Direction, Fault, FaultCode, GapBasis, Length, Loop, Move, Part, Plane, Result,
    degrees, mm,
};

use super::coupon::{BEVEL, WEB};
use super::marks::{self, Letter};
use super::{CheckKind, Coupon, CouponManifest, FitGeometry, Orientation, Size, Target};

/// Openings beside each other before the next row starts
const COLUMNS: usize = 8;
/// Openings on one coupon, which is more than anybody tries by hand
const MOST_OPENINGS: usize = 96;
/// Room between a mark and what is beside it
const ASIDE: f64 = 1.5;
/// How much longer a slot is than its tab, so that only its width holds
const END_ROOM: f64 = 1.0;
/// How long a tab is, whatever its width
const TAB_LENGTHS: [f64; 2] = [10.0, 16.0];
/// How thick the base of a mate is
const BASE: f64 = 2.0;
/// How far a mate reaches out of the other side of a gauge
const PAST: f64 = 3.0;
/// The least room between a wall of a mate and the edge of its base
const RIM: f64 = 2.5;
/// Marks count these
const PER_MM: f64 = 100.0;

/// One opening of the gauge
struct Opening {
    size: Size,
    gap: DesignedGap,
    mark: String,
    /// The opening across, which the gap changes
    wide: Size,
}

/// Openings of one size beside each other, below each of them its mark
struct Row<'a> {
    size: Size,
    openings: &'a [Opening],
}

pub(super) fn build(
    geometry: FitGeometry,
    nominals: &[Length],
    steps: &[DesignedGap],
    depth: Length,
) -> Result<Coupon> {
    let sizes = sorted_sizes(nominals)?;
    let (basis, steps) = sorted_steps(steps)?;
    if sizes.len() * steps.len() > MOST_OPENINGS {
        return Err(Fault::new(
            FaultCode::TooLarge,
            "coupon",
            format!("it has more than {MOST_OPENINGS} openings"),
        ));
    }
    let upright = match geometry.orientation() {
        Orientation::Upright => true,
        Orientation::Sideways => false,
        Orientation::Leaning(_) => {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "coupon",
                "its openings are Upright or Sideways",
            ));
        }
    };
    let depth_mm = Size::try_from(depth.in_mm())?;
    let mut openings = Vec::new();
    for &size in &sizes {
        for &gap in &steps {
            openings.push(Opening {
                size,
                gap,
                mark: mark_of(gap),
                wide: Size::try_from(gap.opening(size.length()).in_mm()).map_err(|_| {
                    let name = format!("coupon of {} mm", f64::from(size));
                    let reason = format!("a gap of {gap} leaves no opening");
                    Fault::new(FaultCode::OutOfRange, name, reason)
                })?,
            });
        }
    }
    let rows: Vec<_> = openings
        .chunks(steps.len())
        .flat_map(|own| own.chunks(COLUMNS))
        .map(|openings| Row {
            size: openings[0].size,
            openings,
        })
        .collect();
    let gauge = gauge(geometry, &rows, basis, depth.in_mm())?;
    // the openings lie along the bed once the gauge stands on its front edge
    let gauge = if upright {
        gauge
    } else {
        gauge.with_print(Move::turn(degrees(90.0), Direction::X))?
    };

    let mut parts = vec![gauge];
    let mut targets = Vec::new();
    for own in &openings {
        targets.push(Target {
            feature: format!("{}@{}", f64::from(own.size), own.mark).try_into()?,
            mark: Some(own.mark.clone()),
            kind: geometry.into(),
            nominal_mm: own.size,
            designed_gap: Some(own.gap),
            target_mm: own.wide,
            depth_mm,
        });
    }
    let mate = match geometry {
        FitGeometry::PinInHole(_) => Some(Mate::Pin),
        FitGeometry::TabInSlot(_) => Some(Mate::Tab),
        FitGeometry::HoleGauge(_) => None,
    };
    for (i, &size) in sizes.iter().enumerate() {
        let Some(mate) = &mate else { break };
        let name = format!("{}-{}", mate.as_str(), i + 1);
        parts.push(mate.part(&name, size, depth.in_mm(), i)?);
        targets.push(Target {
            feature: name.try_into()?,
            mark: Some(f64::from(size).to_string()),
            kind: CheckKind::OuterWidth(Orientation::Upright),
            nominal_mm: size,
            designed_gap: None,
            target_mm: size,
            depth_mm: Size::try_from(depth.in_mm() + PAST)?,
        });
    }
    Ok(Coupon {
        parts,
        manifest: CouponManifest {
            nominal_mm: sizes[0],
            depth_mm,
            targets,
        },
    })
}

impl Size {
    /// Nearest positive size in whole hundredths, as engraved on a coupon.
    pub fn coupon_mm(self) -> f64 {
        (f64::from(self) * PER_MM).round().max(1.) / PER_MM
    }
}

fn sorted_sizes(nominals: &[Length]) -> Result<Vec<Size>> {
    let mut sizes = Vec::with_capacity(nominals.len());
    for own in nominals {
        let own = Size::try_from(tidy(own.in_mm()))?;
        // more digits than this do not fit beside an opening, and no drawing needs them
        if !is_whole(f64::from(own) * PER_MM) {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "coupon size",
                format!("{} mm is no whole number of hundredths", f64::from(own)),
            ));
        }
        sizes.push(own);
    }
    sizes.sort_by(|a, b| f64::from(*a).total_cmp(&f64::from(*b)));
    if sizes.is_empty() {
        return Err(Fault::new(FaultCode::BadCount, "coupon", "no sizes"));
    }
    if sizes.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(Fault::new(
            FaultCode::BadOptions,
            "coupon",
            "duplicate size",
        ));
    }
    Ok(sizes)
}

/// The steps from the tightest to the loosest, which all count the same
fn sorted_steps(steps: &[DesignedGap]) -> Result<(GapBasis, Vec<DesignedGap>)> {
    let Some(basis) = steps.first().map(|own| own.basis()) else {
        return Err(Fault::new(FaultCode::BadCount, "coupon", "no steps"));
    };
    let bad = |reason: String| Err(Fault::new(FaultCode::BadOptions, "coupon", reason));
    if steps.iter().any(|own| own.basis() != basis) {
        return bad("some steps count one side, and others both".into());
    }
    if let Some(own) = steps.iter().find(|own| !is_whole(own.value_mm() * PER_MM)) {
        return bad(format!(
            "a step of {} mm is no whole number of hundredths, which the marks count",
            own.value_mm()
        ));
    }
    let mut steps = steps.to_vec();
    steps.sort_by(|a, b| a.value_mm().total_cmp(&b.value_mm()));
    if steps.windows(2).any(|pair| pair[0] == pair[1]) {
        return bad("duplicate step".into());
    }
    Ok((basis, steps))
}

fn is_whole(own: f64) -> bool {
    (own - own.round()).abs() < 1e-6
}

/// Hundredths of a millimeter with two digits, and zero as one
fn mark_of(gap: DesignedGap) -> String {
    let count = (gap.value_mm() * PER_MM).round() as i64;
    match count {
        0 => "0".into(),
        1.. => format!("{count:02}"),
        _ => format!("-{:02}", -count),
    }
}

/// How far the opening for a mate reaches along the rows and across them
fn extent(geometry: FitGeometry, own: &Opening) -> [f64; 2] {
    let wide = f64::from(own.wide);
    let long = tab_length(own.size) + END_ROOM;
    match geometry {
        FitGeometry::PinInHole(_) | FitGeometry::HoleGauge(_) => [wide, wide],
        // the walls of a sideways slot lie along the bed, and the rows of its gauge stand on each other
        FitGeometry::TabInSlot(Orientation::Sideways) => [long, wide],
        FitGeometry::TabInSlot(_) => [wide, long],
    }
}

fn tab_length(size: Size) -> f64 {
    let [least, most] = TAB_LENGTHS;
    (2.0 * f64::from(size)).clamp(least, most)
}

fn gauge(geometry: FitGeometry, rows: &[Row<'_>], basis: GapBasis, depth: f64) -> Result<Part> {
    let title = |row: &Row<'_>| marks::letters_of(&f64::from(row.size).to_string());
    let widest = |letters: &mut dyn Iterator<Item = f64>| letters.fold(0.0, f64::max);
    let titles = widest(&mut rows.iter().map(|row| marks::width_of(&title(row)))) + 2.0 * ASIDE;
    let pitch = |row: &Row<'_>| {
        widest(&mut row.openings.iter().map(|own| {
            let mark = marks::width_of(&marks::letters_of(&own.mark)) + ASIDE;
            mark.max(extent(geometry, own)[0] + WEB)
        }))
    };
    let width = widest(
        &mut rows
            .iter()
            .map(|row| pitch(row) * row.openings.len() as f64),
    );
    let width = titles + width + ASIDE;

    let mut holes = Vec::new();
    let mut tools = Vec::new();
    let mut y = ASIDE;
    // the first row is at the back, so it goes from the front to the last one
    for row in rows.iter().rev() {
        let high = widest(&mut row.openings.iter().map(|own| extent(geometry, own)[1]));
        let high = high.max(2.0 * marks::HALF_HEIGHT);
        let line = y + marks::BAR_REACH;
        let middle = line + marks::HALF_HEIGHT + ASIDE + high / 2.0;
        let letter = match basis {
            GapBasis::PerSide => Letter::PerSide,
            GapBasis::Total => Letter::Total,
        };
        tools.extend(marks::engraving(&[letter], [titles / 2.0, line], depth)?);
        tools.extend(marks::engraving(
            &title(row),
            [titles / 2.0, middle],
            depth,
        )?);
        let pitch = pitch(row);
        for (i, own) in row.openings.iter().enumerate() {
            let x = titles + pitch * (i as f64 + 0.5);
            let [along, across] = extent(geometry, own);
            let hole = match geometry {
                FitGeometry::TabInSlot(_) => Loop::rectangle(mm(along), mm(across))?,
                _ => Loop::circle(own.wide.length() / 2.0)?,
            };
            holes.push(hole.moved((mm(x), mm(middle)))?);
            let mark = marks::letters_of(&own.mark);
            tools.extend(marks::engraving(&mark, [x, line], depth)?);
        }
        y = middle + high / 2.0 + WEB;
    }
    let outline = Loop::rectangle(mm(width), mm(y))?.moved((mm(width / 2.0), mm(y / 2.0)))?;
    // the bevels keep the first layers out of the way, and guide the mate in from both sides
    let plate =
        outline
            .with_holes(&holes)?
            .extrude_beveled(Plane::ground(), mm(depth), mm(BEVEL))?;
    // between the strokes of a digit is 0.1 mm of material, and it does not matter whether that prints
    Part::new("gauge", &plate.cut_all(&tools)?)?.with_least_width(mm(0.0))
}

/// What goes into the openings
enum Mate {
    Pin,
    Tab,
}

impl Mate {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Pin => "pin",
            Self::Tab => "tab",
        }
    }

    /// It prints upright on a base that is also its grip, with its size beside it
    fn part(&self, name: &str, size: Size, depth: f64, index: usize) -> Result<Part> {
        let wide = f64::from(size);
        let high = depth + PAST;
        let long = match self {
            Self::Pin => wide,
            Self::Tab => tab_length(size),
        };
        let letters = marks::letters_of(&wide.to_string());
        let right = wide / 2.0 + RIM + marks::width_of(&letters) + ASIDE;
        let half = (long / 2.0 + RIM).max(marks::HALF_HEIGHT + ASIDE);
        let left = wide / 2.0 + RIM;
        let base = Loop::rectangle(mm(left + right), mm(2.0 * half))?
            .moved((mm((right - left) / 2.0), mm(0.0)))?
            .drawing()
            .extrude_beveled(Plane::ground(), mm(BASE), mm(BEVEL))?;
        let shape = match self {
            Self::Pin => Loop::circle(size.length() / 2.0)?,
            Self::Tab => Loop::rectangle(size.length(), mm(long))?,
        };
        let post = shape.drawing().extrude(mm(BASE / 2.0 + high))?.moved((
            mm(0.0),
            mm(0.0),
            mm(BASE / 2.0),
        ))?;
        let label = [wide / 2.0 + (right - wide / 2.0) / 2.0 + ASIDE / 2.0, 0.0];
        let made = base
            .join(&post)?
            .cut_all(&marks::engraving(&letters, label, BASE)?)?;
        // beside the gauge, each one behind the last
        let place = (
            mm(-right - WEB),
            mm((2.0 * half + WEB) * index as f64 + half),
            mm(0.0),
        );
        Part::new(name, &made.moved(place)?)?.with_least_width(mm(0.0))
    }
}
