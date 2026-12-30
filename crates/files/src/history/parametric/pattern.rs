//! Bounded repetition of a single evaluated tool or body.

use std::sync::Arc;

use feruscad_kernel::{Affine, Axis, Solid, V3, v3};
use feruscad_units::Dimension;

use super::super::{Formula, FormulaError, ParametricModel, PlannedDirection, Sized};
use super::{
    FrameError, Growing, History, Operand, Parameters, PlannedBody, RebuildError, Step, Work,
};
use crate::history::Similarity;

/// Maximum number of placements in one pattern, including the seed position.
pub const MAX_PATTERN_INSTANCES: usize = 256;

/// A single operation applied at every placement.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedPattern {
    /// What to repeat.
    pub op: PatternOp,
    /// Where each instance goes.
    pub layout: Box<PatternLayout>,
}

/// How to combine the instances.
#[derive(Clone, Debug, PartialEq)]
pub enum PatternOp {
    /// Subtract the tools from the current body.
    Cut(Operand),
    /// Fuse the tools to the current body.
    Join(Operand),
    /// Replace the body with the union of its placed copies.
    Body,
}

/// Placements relative to the seed in part coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum PatternLayout {
    /// Equally spaced copies.
    Linear {
        /// Number of copies.
        count: Formula,
        /// Translation per copy.
        step: [Formula; 3],
        /// Put the midpoint at the seed.
        centered: bool,
    },
    /// Rows of equally spaced copies.
    Grid {
        /// Copies per row.
        cols: Formula,
        /// Number of rows.
        rows: Formula,
        /// Translation per column.
        step_x: [Formula; 3],
        /// Translation per row.
        step_y: [Formula; 3],
        /// Center both index ranges before staggering.
        centered: bool,
        /// Extra X translation on odd rows, counting from zero.
        row_stagger: Option<Formula>,
    },
    /// Right-handed rotations around a line.
    Circular {
        /// Number of copies.
        count: Formula,
        /// Point on the axis.
        origin: [Formula; 3],
        /// Direction of the axis.
        axis: PlannedDirection,
        /// Rotation of the first copy.
        start_angle: Formula,
        /// Increment, defaulting to one turn divided by count.
        step_angle: Option<Formula>,
    },
    /// Shifts from the center of a circle in the XY plane onto it. The copies do not turn.
    Ring {
        /// Number of copies.
        count: Formula,
        /// Radius of the circle.
        radius: Formula,
        /// Angle of the first copy, counterclockwise from X.
        start_angle: Formula,
        /// Increment.
        step_angle: Formula,
    },
}

impl ParametricModel {
    /// Validate even literal pattern counts before accepting a project, without building solids.
    pub fn check_pattern_counts(&self) -> Result<(), FormulaError> {
        let bodies = self.parts().iter().flat_map(|part| part.bodies());
        // a requirement can have solids of its own
        let tools = self.requirements().flat_map(|(own, _)| own.check.tools());
        for body in bodies.chain(tools) {
            body.check_pattern_counts(self.parameters())?;
        }
        Ok(())
    }
}

impl PlannedBody {
    fn check_pattern_counts(&self, p: &Parameters) -> Result<(), FormulaError> {
        for step in &self.then {
            if let Work::Pattern(plan) = &step.work {
                plan.layout.counts(p)?;
            }
            if let Some(tool) = step.construction() {
                tool.check_pattern_counts(p)?;
            }
        }
        Ok(())
    }

    pub(in super::super) fn has_pattern(&self) -> bool {
        self.then.iter().any(|f| {
            matches!(f.work, Work::Pattern(_)) || f.construction().is_some_and(Self::has_pattern)
        })
    }
}

impl PlannedPattern {
    /// Keep the placement equations out of the storage of unrelated work steps.
    pub fn new(layout: PatternLayout, op: PatternOp) -> Self {
        Self {
            layout: Box::new(layout),
            op,
        }
    }

    pub(in super::super) fn tool(&self) -> Option<&Operand> {
        match &self.op {
            PatternOp::Cut(t) | PatternOp::Join(t) => Some(t),
            PatternOp::Body => None,
        }
    }

    pub(in super::super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = self.layout.formulas_mut();
        if let PatternOp::Cut(t) | PatternOp::Join(t) = &mut self.op {
            all.extend(t.formulas_mut());
        }
        all
    }
    pub(in super::super) fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = self.layout.sizes();
        if let Some(tool) = self.tool() {
            all.extend(tool.sizes());
        }
        all
    }
}
impl PatternLayout {
    pub(in super::super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = Vec::new();
        match self {
            PatternLayout::Linear { count, step, .. } => {
                all.push(count);
                all.extend(step);
            }
            PatternLayout::Grid {
                cols,
                rows,
                step_x,
                step_y,
                row_stagger,
                ..
            } => {
                all.extend([cols, rows]);
                all.extend(step_x);
                all.extend(step_y);
                all.extend(row_stagger);
            }
            PatternLayout::Circular {
                count,
                origin,
                axis,
                start_angle,
                step_angle,
            } => {
                all.extend([count, start_angle]);
                all.extend(origin);
                all.extend(axis.formulas_mut());
                all.extend(step_angle);
            }
            PatternLayout::Ring {
                count,
                radius,
                start_angle,
                step_angle,
            } => all.extend([count, radius, start_angle, step_angle]),
        }
        all
    }

    pub(in super::super) fn sizes(&self) -> Vec<Sized<'_>> {
        let number = |label, formula| Sized {
            positive: false,
            label,
            formula,
            dimension: Dimension::NONE,
        };
        let mut all = Vec::new();
        match self {
            PatternLayout::Linear { count, step, .. } => {
                all.push(number("count", count));
                all.extend(step.iter().map(|f| Sized::length("step", f)));
            }
            PatternLayout::Grid {
                cols,
                rows,
                step_x,
                step_y,
                row_stagger,
                ..
            } => {
                all.extend([number("cols", cols), number("rows", rows)]);
                all.extend(step_x.iter().map(|f| Sized::length("step_x", f)));
                all.extend(step_y.iter().map(|f| Sized::length("step_y", f)));
                all.extend(row_stagger.iter().map(|f| Sized::length("row_stagger", f)));
            }
            PatternLayout::Circular {
                count,
                origin,
                axis,
                start_angle,
                step_angle,
            } => {
                all.push(number("count", count));
                all.extend(origin.iter().map(|f| Sized::length("origin", f)));
                all.extend(axis.sizes());
                all.push(Sized::angle("start_angle", start_angle));
                all.extend(step_angle.iter().map(|f| Sized::angle("step_angle", f)));
            }
            PatternLayout::Ring {
                count,
                radius,
                start_angle,
                step_angle,
            } => all.extend([
                number("count", count),
                Sized::length("radius", radius),
                Sized::angle("start_angle", start_angle),
                Sized::angle("step_angle", step_angle),
            ]),
        }
        all
    }
}
impl PlannedPattern {
    pub(super) fn apply(
        &self,
        body: &mut Growing,
        step: &Step<'_>,
        p: &Parameters,
    ) -> Result<(), RebuildError> {
        let maps = self.layout.maps(p).map_err(|e| step.frame(e))?;
        let (seed, history) = match self.tool() {
            Some(tool) => body.operand(step, tool, p)?,
            None => (Arc::clone(&body.solid), body.history.clone()),
        };
        let mut copies = Vec::new();
        let mut histories = Vec::new();
        if matches!(self.op, PatternOp::Join(_)) {
            copies.push(Arc::clone(&body.solid));
            histories.push(body.history.clone());
        }
        for (index, map) in maps.into_iter().enumerate() {
            let by = Similarity::new(map)
                .ok_or_else(|| step.shape()(feruscad_kernel::ShapeErrorKind::Singular.into()))?;
            let placed = seed.moved(map).map_err(step.shape())?;
            let named = placed
                .named(&format!("{}[{index}]", step.name))
                .map_err(step.lost())?;
            let copy = Arc::new(named);
            histories.push(history.moved(by, &copy));
            copies.push(copy);
        }
        let refs: Vec<_> = copies.iter().map(Arc::as_ref).collect();
        let made = if matches!(self.op, PatternOp::Cut(_)) {
            let made = Arc::new(body.solid.cut_all(&refs).map_err(step.shape())?);
            body.history = History::cut_blind(&body.history, histories, body.solid.bounds(), &made);
            made
        } else {
            let made = Arc::new(Solid::join_all(&refs).map_err(step.shape())?);
            body.history = History::join(histories, &made);
            made
        };
        body.solid = made;
        Ok(())
    }
}

impl PatternLayout {
    // Bound the second factor by division before multiplying or allocating.
    pub(in super::super) fn counts(&self, p: &Parameters) -> Result<(i32, i32), FormulaError> {
        let max = MAX_PATTERN_INSTANCES as i32;
        match self {
            Self::Linear { count, .. }
            | Self::Circular { count, .. }
            | Self::Ring { count, .. } => Ok((p.integer(count, 1..=max)?, 1)),
            Self::Grid { cols, rows, .. } => {
                let cols = p.integer(cols, 1..=max)?;
                Ok((cols, p.integer(rows, 1..=max / cols)?))
            }
        }
    }

    pub(in super::super) fn maps(&self, p: &Parameters) -> Result<Vec<Affine>, FrameError> {
        let length = |f: &Formula| p.as_kind(f, Dimension::LENGTH);
        let angle = |f| p.as_kind(f, Dimension::ANGLE);
        let vector = |[x, y, z]: &[Formula; 3]| -> Result<V3, FrameError> {
            Ok(v3(length(x)?, length(y)?, length(z)?))
        };
        let (count, rows) = self.counts(p)?;
        let offset = |i: i32, count: i32, centered: bool| {
            f64::from(i)
                - if centered {
                    f64::from(count - 1) / 2.
                } else {
                    0.
                }
        };
        let mut maps = Vec::with_capacity((count * rows) as usize);
        match self {
            Self::Linear { step, centered, .. } => {
                let step = vector(step)?;
                for i in 0..count {
                    maps.push(Affine::shift(step * offset(i, count, *centered)));
                }
            }
            Self::Grid {
                step_x,
                step_y,
                centered,
                row_stagger,
                ..
            } => {
                let cols = count;
                let x = vector(step_x)?;
                let y = vector(step_y)?;
                let stagger = row_stagger
                    .as_ref()
                    .map(length)
                    .transpose()?
                    .unwrap_or_default();
                for j in 0..rows {
                    let row =
                        y * offset(j, rows, *centered) + v3(stagger * f64::from(j % 2), 0., 0.);
                    for i in 0..cols {
                        maps.push(Affine::shift(row + x * offset(i, cols, *centered)));
                    }
                }
            }
            Self::Circular {
                origin,
                axis,
                start_angle,
                step_angle,
                ..
            } => {
                let axis = Axis {
                    through: vector(origin)?,
                    direction: axis.resolve(p)?,
                };
                let start = angle(start_angle)?;
                let delta = step_angle
                    .as_ref()
                    .map(angle)
                    .transpose()?
                    .unwrap_or(360. / f64::from(count));
                for i in 0..count {
                    maps.push(Affine::turn(start + f64::from(i) * delta, axis));
                }
            }
            Self::Ring {
                radius,
                start_angle,
                step_angle,
                ..
            } => {
                let (radius, start, step) =
                    (length(radius)?, angle(start_angle)?, angle(step_angle)?);
                for i in 0..count {
                    let outward = Affine::turn_z(start + f64::from(i) * step).x;
                    maps.push(Affine::shift(outward * radius));
                }
            }
        }
        Ok(maps)
    }
}
