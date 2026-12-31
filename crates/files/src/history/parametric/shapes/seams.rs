//! Seams that cut a finished part into pieces for the bed.
use super::*;
pub use crate::parametric::formula::printer::{FitClass, PlannedPrinter, PrinterDerived};
use crate::parametric::{CardinalAxis, FormulaError, PlannedDirection, PlannedPart, Rebuilt};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Most cuts through one part, as in the SDK.
pub const MAX_SEAMS: usize = 20;
const MAX_JOINTS: usize = 100;

/// Why seams or their options make no split.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum SeamCountError {
    /// A choice without options.
    #[error("a choice between joints needs at least one option")]
    NoOptions,
    /// A split without seams, or with too many of them.
    #[error("a split part has 1 to {MAX_SEAMS} seams")]
    Seams,
}

/// One of several options, named by a formula that gives its index from 0.
///
/// A lookup table of an authored choice makes a good index, since the edit of the choice then
/// moves the index as well.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked<T> {
    /// Index of the option.
    pub index: Formula,
    options: Vec<T>,
}

impl<T> Picked<T> {
    /// Options in index order.
    pub fn new(index: Formula, options: Vec<T>) -> Result<Self, SeamCountError> {
        if options.is_empty() {
            return Err(SeamCountError::NoOptions);
        }
        Ok(Self { index, options })
    }
    /// The only option there is.
    pub fn always(option: T) -> Self {
        Self {
            index: Formula::number(0.),
            options: vec![option],
        }
    }
    /// All options in index order.
    pub fn options(&self) -> &[T] {
        &self.options
    }
    fn chosen(&self, p: &Parameters) -> Result<&T, SplitFault> {
        let last = i32::try_from(self.options.len() - 1).unwrap_or(i32::MAX);
        let index = p.integer(&self.index, 0..=last)?;
        Ok(&self.options[index as usize])
    }
}

/// What lines up both sides of a seam. The sizes are those of the SDK joints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[expect(missing_docs, reason = "the sizes follow the SDK")]
pub enum SeamJoint<F, D> {
    /// Flat faces for glue.
    Flat,
    /// Round pins square to the cut.
    Pins {
        diameter: F,
        depth: F,
        count: F,
        wall: F,
        gap: FitClass,
        upright_holes: bool,
        fixed: bool,
    },
    /// Tails that slide in along the cut.
    Dovetails {
        slide: D,
        width: F,
        depth: F,
        count: F,
        wall: F,
        gap: FitClass,
    },
}

impl<F, D> SeamJoint<F, D> {
    /// Convert all sizes and directions without changing the kind of the joint.
    pub fn try_map<R, S, E>(
        &self,
        f: impl Fn(&F) -> Result<R, E>,
        d: impl Fn(&D) -> Result<S, E>,
    ) -> Result<SeamJoint<R, S>, E> {
        Ok(match self {
            Self::Flat => SeamJoint::Flat,
            Self::Pins {
                diameter,
                depth,
                count,
                wall,
                gap,
                upright_holes,
                fixed,
            } => SeamJoint::Pins {
                diameter: f(diameter)?,
                depth: f(depth)?,
                count: f(count)?,
                wall: f(wall)?,
                gap: *gap,
                upright_holes: *upright_holes,
                fixed: *fixed,
            },
            Self::Dovetails {
                slide,
                width,
                depth,
                count,
                wall,
                gap,
            } => SeamJoint::Dovetails {
                slide: d(slide)?,
                width: f(width)?,
                depth: f(depth)?,
                count: f(count)?,
                wall: f(wall)?,
                gap: *gap,
            },
        })
    }

    /// How much longer than its share of the length the joint makes a piece, if it does.
    pub fn reach(&self) -> Option<&F> {
        match self {
            Self::Dovetails { depth, .. }
            | Self::Pins {
                depth, fixed: true, ..
            } => Some(depth),
            _ => None,
        }
    }
}

/// A joint whose sizes follow parameters.
pub type PlannedJoint = SeamJoint<Formula, PlannedDirection>;
/// A joint with the sizes of now.
pub type ResolvedJoint = SeamJoint<f64, Direction>;

impl PlannedJoint {
    fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Flat => vec![],
            Self::Pins {
                diameter: across,
                depth,
                count,
                wall,
                ..
            }
            | Self::Dovetails {
                width: across,
                depth,
                count,
                wall,
                ..
            } => {
                let mut all = vec![
                    Sized::positive("joint size", across),
                    Sized::positive("joint depth", depth),
                    Sized::positive("joint wall", wall),
                ];
                all.extend(numbers("joint count", std::slice::from_ref(count)));
                if let Self::Dovetails { slide, .. } = self {
                    all.extend(slide.sizes());
                }
                all
            }
        }
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Flat => vec![],
            Self::Pins {
                diameter,
                depth,
                count,
                wall,
                ..
            } => vec![diameter, depth, count, wall],
            Self::Dovetails {
                slide,
                width,
                depth,
                count,
                wall,
                ..
            } => {
                let mut all = slide.formulas_mut();
                all.extend([width, depth, count, wall]);
                all
            }
        }
    }
    fn resolved(&self, p: &Parameters) -> Result<ResolvedJoint, SplitFault> {
        let joint = self.try_map(
            |f| Ok::<_, SplitFault>(p.value_of(f)?.value),
            |d| Ok(d.resolve(p)?),
        )?;
        let (SeamJoint::Pins {
            diameter: across,
            depth,
            count,
            wall,
            ..
        }
        | SeamJoint::Dovetails {
            width: across,
            depth,
            count,
            wall,
            ..
        }) = &joint
        else {
            return Ok(joint);
        };
        if ![across, depth]
            .iter()
            .all(|size| (1.0..=1000.).contains(*size))
        {
            return Err(SplitFault::Seams(
                "the sizes of a joint go from 1 to 1000 mm",
            ));
        }
        if !(0.1..=1000.).contains(wall) {
            return Err(SplitFault::Seams(
                "the wall around a joint goes from 0.1 to 1000 mm",
            ));
        }
        if count.fract() != 0. || !(1.0..=MAX_JOINTS as f64).contains(count) {
            return Err(SplitFault::Seams("a joint has 1 to 100 at each place"));
        }
        Ok(joint)
    }
}

/// A plane that cuts a part in two, with its joint.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedSeam {
    /// The piece in front of it goes on behind it.
    pub plane: PlannedPlane,
    /// What lines both sides up.
    pub joint: Picked<PlannedJoint>,
}

/// The motion of a seam from the start to the end of a part.
#[derive(Clone, Debug, PartialEq)]
pub enum SeamSpan {
    /// Around a world axis through the origin.
    Turned {
        /// Signed axis.
        axis: CardinalAxis,
        /// Angles at the start and at the end.
        angles: [Formula; 2],
    },
    /// Along a line.
    Shifted([[Formula; 3]; 2]),
}

/// Where a part is cut.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedSeams {
    /// One after the other.
    Listed(Vec<PlannedSeam>),
    /// Cuts into a number of pieces that all take the same share of a span.
    Even {
        /// How many pieces, which is one more than the seams. A part in one piece is not cut.
        pieces: Formula,
        /// The seam before its motion.
        seam: Box<PlannedSeam>,
        /// From the start to the end of the part.
        span: Box<SeamSpan>,
    },
}

/// Seams of a part that is cut into pieces for the bed.
///
/// The solid of the part stays whole, as in the SDK before a design cuts it for its printer. The
/// seams of a rebuild say where, see [`Rebuilt::split`].
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedSplit {
    seams: PlannedSeams,
    /// Longest unsupported reach for each choice, where the model sets one.
    pub most_reach: Option<Picked<Option<Formula>>>,
}

/// A seam with the numbers of now.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSeam {
    /// The cut in part coordinates.
    pub plane: Plane,
    /// Its joint.
    pub joint: ResolvedJoint,
}

/// All seams of a rebuilt part.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSplit {
    /// From the outside in, as the last one goes together first.
    pub seams: Vec<ResolvedSeam>,
    /// Longest unsupported reach, if the model sets it for the current choice.
    pub most_reach: Option<f64>,
}

/// Why the seams have no places.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum SplitFault {
    /// A size without a value.
    #[error(transparent)]
    Formula(#[from] FormulaError),
    /// A plane or direction that the kernel refuses.
    #[error(transparent)]
    Shape(#[from] k::ShapeError),
    /// A joint or a number of pieces outside of its range.
    #[error("{0}")]
    Seams(&'static str),
}

impl From<crate::parametric::frame::FrameError> for SplitFault {
    fn from(own: crate::parametric::frame::FrameError) -> Self {
        use crate::parametric::frame::FrameError;
        match own {
            FrameError::Formula(why) => Self::Formula(why),
            FrameError::Shape(why) => Self::Shape(why),
        }
    }
}

impl SeamSpan {
    fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Turned { angles, .. } => {
                angles.iter().map(|a| Sized::angle("angle", a)).collect()
            }
            Self::Shifted(ends) => lengths("shift", ends.as_flattened()).collect(),
        }
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Turned { angles, .. } => angles.iter_mut().collect(),
            Self::Shifted(ends) => ends.as_flattened_mut().iter_mut().collect(),
        }
    }
    fn at(&self, share: f64, p: &Parameters) -> Result<Affine, SplitFault> {
        let between = |a: &Formula, b: &Formula| -> Result<f64, SplitFault> {
            let (a, b) = (p.value_of(a)?.value, p.value_of(b)?.value);
            Ok(a + (b - a) * share)
        };
        Ok(match self {
            Self::Turned {
                axis,
                angles: [a, b],
            } => Affine::turn(
                between(a, b)?,
                Axis {
                    direction: axis.direction(),
                    ..Default::default()
                },
            ),
            Self::Shifted([[ax, ay, az], [bx, by, bz]]) => {
                Affine::shift(v3(between(ax, bx)?, between(ay, by)?, between(az, bz)?))
            }
        })
    }
}

impl PlannedSeam {
    fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = self.plane.sizes();
        all.extend(numbers("joint", std::slice::from_ref(&self.joint.index)));
        all.extend(self.joint.options.iter().flat_map(PlannedJoint::sizes));
        all
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = self.plane.formulas_mut();
        all.push(&mut self.joint.index);
        all.extend(
            self.joint
                .options
                .iter_mut()
                .flat_map(PlannedJoint::formulas_mut),
        );
        all
    }
    fn resolved(&self, p: &Parameters) -> Result<ResolvedSeam, SplitFault> {
        Ok(ResolvedSeam {
            plane: self.plane.resolve(p)?,
            joint: self.joint.chosen(p)?.resolved(p)?,
        })
    }
}

impl PlannedSplit {
    /// Seams without a reach of their own.
    pub fn new(seams: PlannedSeams) -> Result<Self, SeamCountError> {
        if let PlannedSeams::Listed(all) = &seams
            && !(1..=MAX_SEAMS).contains(&all.len())
        {
            return Err(SeamCountError::Seams);
        }
        Ok(Self {
            seams,
            most_reach: None,
        })
    }
    /// Where the part is cut.
    pub fn seams(&self) -> &PlannedSeams {
        &self.seams
    }

    /// Pin fits needed by numbered walls across all choices. Dovetail walls cannot be replayed.
    pub fn pin_fits(&self) -> Option<Vec<(FitClass, bool)>> {
        let seams = match self.seams() {
            PlannedSeams::Listed(all) => all.as_slice(),
            PlannedSeams::Even { seam, .. } => std::slice::from_ref(seam.as_ref()),
        };
        let mut fits = Vec::new();
        for joint in seams.iter().flat_map(|seam| seam.joint.options()) {
            match joint {
                SeamJoint::Flat => {}
                SeamJoint::Dovetails { .. } => return None,
                SeamJoint::Pins {
                    gap, upright_holes, ..
                } => {
                    let fit = (*gap, *upright_holes);
                    if !fits.contains(&fit) {
                        fits.push(fit);
                    }
                }
            }
        }
        Some(fits)
    }
    fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = match &self.seams {
            PlannedSeams::Listed(all) => all.iter().flat_map(PlannedSeam::sizes).collect(),
            PlannedSeams::Even { pieces, seam, span } => {
                let mut all = seam.sizes();
                all.extend(numbers("pieces", std::slice::from_ref(pieces)));
                all.extend(span.sizes());
                all
            }
        };
        if let Some(reach) = &self.most_reach {
            all.extend(numbers("most_reach", std::slice::from_ref(&reach.index)));
            let limits = reach.options.iter().flatten();
            all.extend(limits.map(|f| Sized::length("most_reach", f)));
        }
        all
    }
    pub(in crate::history::parametric) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = match &mut self.seams {
            PlannedSeams::Listed(all) => {
                all.iter_mut().flat_map(PlannedSeam::formulas_mut).collect()
            }
            PlannedSeams::Even { pieces, seam, span } => {
                let mut all = seam.formulas_mut();
                all.push(pieces);
                all.extend(span.formulas_mut());
                all
            }
        };
        if let Some(reach) = &mut self.most_reach {
            all.push(&mut reach.index);
            all.extend(reach.options.iter_mut().flatten());
        }
        all
    }
    /// The seams for the current parameters.
    pub fn resolved(&self, p: &Parameters) -> Result<ResolvedSplit, SplitFault> {
        let seams = match &self.seams {
            PlannedSeams::Listed(all) => all
                .iter()
                .map(|s| s.resolved(p))
                .collect::<Result<_, _>>()?,
            PlannedSeams::Even { pieces, seam, span } => {
                let pieces = p.integer(pieces, 1..=MAX_SEAMS as i32 + 1)?;
                let seam = seam.resolved(p)?;
                (1..pieces)
                    .map(|i| {
                        let by = span.at(f64::from(i) / f64::from(pieces), p)?;
                        Ok(ResolvedSeam {
                            plane: seam.plane.moved(by)?,
                            joint: seam.joint.clone(),
                        })
                    })
                    .collect::<Result<_, SplitFault>>()?
            }
        };
        let most_reach = match &self.most_reach {
            Some(reach) => match reach.chosen(p)? {
                Some(f) => Some(p.value_of(f)?.value),
                None => None,
            },
            None => None,
        };
        if most_reach.is_some_and(|reach| reach < 0.) {
            return Err(SplitFault::Seams("the longest reach is not below zero"));
        }
        Ok(ResolvedSplit { seams, most_reach })
    }
}

impl Rebuilt {
    /// The seams of a part with the sizes of this rebuild, or nothing for a part without a split.
    pub fn split(&self, part: &Key) -> Result<Option<ResolvedSplit>, SplitFault> {
        let model = self.model();
        let part = model.parts().iter().find(|p| p.name == *part);
        part.and_then(PlannedPart::planned_split)
            .map(|split| split.resolved(model.parameters()))
            .transpose()
    }
}

impl PlannedSplit {
    pub(in crate::history::parametric) fn check(
        &self,
        model: &ModelParts,
        name: &Key,
    ) -> Result<(), ModelError> {
        model.check_sizes(name.as_str(), self.sizes())?;
        let invalid = |why| ModelError::InvalidShape {
            feature: name.clone(),
            why,
        };
        let found = self.resolved(&model.parameters);
        found.map(drop).map_err(|e| match e {
            SplitFault::Formula(why) => formula_error(name.as_str(), why),
            SplitFault::Seams(why) => invalid(why),
            SplitFault::Shape(_) => invalid("a seam needs a plane with a direction"),
        })
    }
}
