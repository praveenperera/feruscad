//! Lower repeated bodies and tools without expanding their seed.

use super::{Dim, ScopeTag, rigid, sketch::Dimensions};
use crate::{Axis, DimRow};
use feruscad_files::parametric::{
    Boolean, Formula, MAX_PATTERN_INSTANCES, Operand, PatternLayout, PatternOp, PlannedDirection,
    PlannedPattern, Work,
};
use feruscad_kernel::{REACH, SPECK, V3};
use feruscad_units::Angle;

#[derive(Debug)]
pub(crate) enum PatternRecipe {
    Row(DimRow),
    Grid(DimRow, DimRow),
    Circle(Axis, Dim<f64>, Option<Dim<Angle>>),
}

// The placement IR accepts coincident copies. Carry the SDK's stricter
// domain as a dimensionless factor equal to one wherever the margin is positive.
fn require_positive(margin: Formula) -> Formula {
    margin.clone().positive_length() / margin
}

fn row(r: &DimRow, sizes: &mut Dimensions) -> (Formula, [Formula; 3]) {
    let count = sizes.size(r, "count", &r.count);
    let spacing = sizes.size(r, "spacing", &r.spacing);
    let alone = (Formula::number(2.) - count.clone()) * Formula::mm(REACH * 2.);
    let room = (spacing.clone().abs() - Formula::mm(SPECK))
        .min(Formula::mm(REACH.next_up()) - spacing.clone().abs())
        .max(alone);
    let step = spacing * require_positive(room);
    let v = r.along.0.vector();
    (
        count,
        [v.x, v.y, v.z].map(|x| {
            if x == 0. {
                Formula::mm(0.)
            } else {
                step.clone() * x
            }
        }),
    )
}

fn increment(count: Formula, sweep: Formula) -> Formula {
    // The SDK includes both endpoints except on a full turn. Distinct
    // representable sweeps below 360 differ by at least one ULP there.
    let remaining = Formula::degrees(360.) - sweep.clone().abs();
    let ulp = Formula::degrees(360. - 360_f64.next_down());
    let partial = (remaining.clone() / ulp.clone()).min(Formula::number(1.));
    let gaps = (count - partial).max(Formula::number(1.));
    let margin = sweep.clone().abs().min(remaining + ulp) / Formula::degrees(1.) * Formula::mm(1.);
    sweep / gaps * require_positive(margin)
}

impl PatternRecipe {
    pub(super) fn check_limit(&self) -> Result<(), super::ParametricError> {
        let copies = match self {
            Self::Row(r) => r.count.value(),
            Self::Grid(a, b) => a.count.value() * b.count.value(),
            Self::Circle(_, n, _) => n.value(),
        };
        if copies > MAX_PATTERN_INSTANCES as f64 {
            return Err(super::ParametricError::unsupported(format!(
                "a shared pattern holds at most {MAX_PATTERN_INSTANCES} copies"
            )));
        }
        Ok(())
    }

    pub fn tag(&self) -> ScopeTag {
        let row = |r: &DimRow| r.count.tag().with(r.spacing.tag());
        match self {
            Self::Row(r) => row(r),
            Self::Grid(a, b) => row(a).with(row(b)),
            Self::Circle(_, n, sweep) => n
                .tag()
                .with(sweep.as_ref().map_or(ScopeTag::Literal, Dim::tag)),
        }
    }

    pub(super) fn tool(&self, sizes: &mut Dimensions, op: Boolean, tool: Operand) -> Work {
        self.work(
            sizes,
            match op {
                Boolean::Cut => PatternOp::Cut(tool),
                Boolean::Join => PatternOp::Join(tool),
                Boolean::Common => unreachable!("intersection keeps a patterned body operand"),
            },
        )
    }

    pub(super) fn work(&self, sizes: &mut Dimensions, op: PatternOp) -> Work {
        let layout = match self {
            Self::Row(r) => {
                let (count, step) = row(r, sizes);
                PatternLayout::Linear {
                    count,
                    step,
                    centered: false,
                }
            }
            Self::Grid(a, b) => {
                // The kernel advances the second index first.
                let (rows, step_y) = row(a, sizes);
                let (cols, step_x) = row(b, sizes);
                PatternLayout::Grid {
                    cols,
                    rows,
                    step_x,
                    step_y,
                    centered: false,
                    row_stagger: None,
                }
            }
            Self::Circle(axis, n, sweep) => {
                let count = sizes.size(self, "count", n);
                let step_angle = sweep
                    .as_ref()
                    .map(|s| increment(count.clone(), sizes.size(self, "sweep", s)));
                let coords = |p: V3| [p.x, p.y, p.z].map(Formula::mm);
                let way = axis.direction.0;
                PatternLayout::Circular {
                    count,
                    origin: coords(axis.through.into()),
                    axis: rigid::cardinal(way).map_or_else(
                        || PlannedDirection::Vector(coords(way.vector())),
                        PlannedDirection::Cardinal,
                    ),
                    start_angle: Formula::degrees(0.),
                    step_angle,
                }
            }
        };
        Work::Pattern(PlannedPattern::new(layout, op))
    }
}
