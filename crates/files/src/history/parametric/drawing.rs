//! Flat drawings that follow from inputs, sketches and equations.
use feruscad_kernel::{self as k, Affine2, Drawing, ShapeError, TextAlign, TextOptions, v2};
use feruscad_units::Dimension;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::super::super::shapes::solid_op::MAX_NESTED_SOLIDS;
use super::super::super::sketch::{NoDrawing, Sized, SolvedPlan};
use super::super::super::{
    Boolean, ModelError, ModelParts, PlannedPlane, PlannedSection, PlannedSketch,
};
use super::super::{Formula, FormulaError, Key, Parameters};
use super::{ContentError, Reference, content_error};

/// Why strokes make no outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum OutlineError {
    /// Nothing follows the start.
    #[error("an outline needs at least one stroke after its start")]
    Empty,
    /// The first stroke continues or rounds a stroke that is not there.
    #[error("a tangent arc or a rounded corner needs a stroke before it")]
    NoStrokeBefore,
}

fn mapped<F, R, E>(own: &[F; 2], f: &impl Fn(&F) -> Result<R, E>) -> Result<[R; 2], E> {
    let [x, y] = own;
    Ok([f(x)?, f(y)?])
}

fn lengths<'a>(label: &'static str, values: &'a [Formula]) -> impl Iterator<Item = Sized<'a>> {
    values.iter().map(move |own| Sized::length(label, own))
}

/// One stroke of the pen from where the last one ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PathStroke<F> {
    /// A straight line to a point.
    Line([F; 2]),
    /// A circular arc through a point to another.
    Arc {
        /// On the way.
        through: [F; 2],
        /// Where it ends.
        to: [F; 2],
    },
    /// A circular arc that goes on in the direction of the pen.
    TangentArc([F; 2]),
    /// A cubic Bezier curve.
    Curve {
        /// The control point that it leaves toward.
        leave: [F; 2],
        /// The control point that it arrives from.
        arrive: [F; 2],
        /// Where it ends.
        to: [F; 2],
    },
    /// Round the corner between the last two strokes with this radius.
    Round(F),
}

impl<F> PathStroke<F> {
    /// Convert every size without changing the kind of the stroke.
    pub fn try_map<R, E>(&self, f: impl Fn(&F) -> Result<R, E>) -> Result<PathStroke<R>, E> {
        Ok(match self {
            Self::Line(to) => PathStroke::Line(mapped(to, &f)?),
            Self::Arc { through, to } => PathStroke::Arc {
                through: mapped(through, &f)?,
                to: mapped(to, &f)?,
            },
            Self::TangentArc(to) => PathStroke::TangentArc(mapped(to, &f)?),
            Self::Curve { leave, arrive, to } => PathStroke::Curve {
                leave: mapped(leave, &f)?,
                arrive: mapped(arrive, &f)?,
                to: mapped(to, &f)?,
            },
            Self::Round(radius) => PathStroke::Round(f(radius)?),
        })
    }
}

impl PathStroke<Formula> {
    fn sizes(&self) -> Vec<Sized<'_>> {
        let points: Vec<&[Formula; 2]> = match self {
            Self::Line(to) | Self::TangentArc(to) => vec![to],
            Self::Arc { through, to } => vec![through, to],
            Self::Curve { leave, arrive, to } => vec![leave, arrive, to],
            Self::Round(radius) => return vec![Sized::positive("radius", radius)],
        };
        points
            .into_iter()
            .flat_map(|p| lengths("outline", p))
            .collect()
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Line(to) | Self::TangentArc(to) => to.iter_mut().collect(),
            Self::Arc { through, to } => through.iter_mut().chain(to).collect(),
            Self::Curve { leave, arrive, to } => leave.iter_mut().chain(arrive).chain(to).collect(),
            Self::Round(radius) => vec![radius],
        }
    }
}

/// A closed outline of lines, arcs and Bezier curves.
///
/// A straight line goes back to the start unless the last stroke ends there.
#[derive(Clone, Debug, PartialEq)]
pub struct CurvedOutline {
    start: [Formula; 2],
    strokes: Vec<PathStroke<Formula>>,
}

impl CurvedOutline {
    /// Strokes from a start in drawing order.
    pub fn new(
        start: [Formula; 2],
        strokes: Vec<PathStroke<Formula>>,
    ) -> Result<Self, OutlineError> {
        match strokes.first() {
            None => Err(OutlineError::Empty),
            Some(PathStroke::TangentArc(_) | PathStroke::Round(_)) => {
                Err(OutlineError::NoStrokeBefore)
            }
            Some(_) => Ok(Self { start, strokes }),
        }
    }
    /// Where the pen starts.
    pub fn start(&self) -> &[Formula; 2] {
        &self.start
    }
    /// Its strokes in drawing order.
    pub fn strokes(&self) -> &[PathStroke<Formula>] {
        &self.strokes
    }
    fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all: Vec<_> = lengths("outline", &self.start).collect();
        all.extend(self.strokes.iter().flat_map(PathStroke::sizes));
        all
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all: Vec<_> = self.start.iter_mut().collect();
        all.extend(self.strokes.iter_mut().flat_map(PathStroke::formulas_mut));
        all
    }
}

impl CurvedOutline {
    fn drawn(&self, known: &Parameters) -> Result<Drawing, DrawFault> {
        let at = |[x, y]: [f64; 2]| v2(x, y);
        let value = |own: &Formula| known.value_of(own).map(|own| own.value);
        let mut path = k::Path::start(at(mapped(&self.start, &value)?))?;
        for stroke in &self.strokes {
            match stroke.try_map(value)? {
                PathStroke::Line(to) => path.line_to(at(to)),
                PathStroke::Arc { through, to } => path.arc_through(at(through), at(to)),
                PathStroke::TangentArc(to) => path.tangent_arc_to(at(to)),
                PathStroke::Curve { leave, arrive, to } => {
                    path.cubic_to(at(leave), at(arrive), at(to))
                }
                PathStroke::Round(radius) => path.cut_corner(k::CornerCut::Round(radius)),
            }?;
        }
        Ok(path.close().and_then(k::Profile::new)?.into())
    }
}

/// The letters of a drawing
#[derive(Clone, Debug, PartialEq)]
pub enum Words {
    /// Those of a text input
    Input(Reference),
    /// Always the same
    Fixed(String),
}

/// A flat drawing that follows from inputs and equations
///
/// Every name in it is a [`Reference`], so a new name and an edit of an input reach a drawing in
/// the geometry as they reach one that a parameter holds
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedDrawing {
    /// Text on one baseline that starts at the origin
    Text {
        /// The input with the font
        font: Reference,
        /// The letters
        words: Words,
        /// The height of a line without gaps
        size: Formula,
        /// Which part of the line stands at the origin
        align: TextAlign,
    },
    /// The outlines of a drawing input
    File(Reference),
    /// The drawing of a parameter
    Named(Reference),
    /// The outline of a sketch, with its holes
    Sketch(Box<PlannedSketch>),
    /// A closed outline of lines, arcs and Bezier curves
    Strokes(Box<CurvedOutline>),
    /// Another one with the middle of its bounds at the origin
    Centered(Box<Self>),
    /// Another one at another place
    Moved {
        /// What moves
        base: Box<Self>,
        /// How far along x and y
        by: Box<[Formula; 2]>,
    },
    /// Several drawings as one
    Combined {
        /// What it starts with
        base: Box<Self>,
        /// What each tool does
        op: Boolean,
        /// The others in their order, at least one
        tools: Vec<Self>,
    },
}

/// A drawing on a plane
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedArea {
    /// Where it lies
    pub on: PlannedPlane,
    /// What is on it
    pub drawing: PlannedDrawing,
}

impl PlannedArea {
    pub(in crate::history::parametric) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = self.on.formulas_mut();
        all.extend(self.drawing.formulas_mut());
        all
    }
}

impl From<PlannedSection> for PlannedArea {
    fn from(own: PlannedSection) -> Self {
        Self {
            on: own.on,
            drawing: own.sketch.into(),
        }
    }
}

impl From<PlannedSketch> for PlannedDrawing {
    fn from(own: PlannedSketch) -> Self {
        Self::Sketch(Box::new(own))
    }
}

impl From<CurvedOutline> for PlannedDrawing {
    fn from(own: CurvedOutline) -> Self {
        Self::Strokes(Box::new(own))
    }
}

/// Why a drawing has no outlines with the sizes of now
#[derive(Debug, Error)]
pub(in crate::history::parametric) enum DrawFault {
    /// A size without a value, or an input that is not there
    #[error(transparent)]
    Formula(FormulaError),
    /// The font or the kernel refuses it
    #[error(transparent)]
    Content(ContentError),
    /// The rules of a sketch have no solution
    #[error(transparent)]
    Sketch(NoDrawing),
}

impl DrawFault {
    /// The same as the fault of the parameter with the drawing
    pub(super) fn of(self, name: &Key) -> FormulaError {
        match self {
            Self::Formula(why) => why,
            Self::Content(why) => content_error(name, why),
            Self::Sketch(why) => content_error(name, ContentError::Sketch(why.to_string())),
        }
    }
}

impl From<FormulaError> for DrawFault {
    fn from(own: FormulaError) -> Self {
        Self::Formula(own)
    }
}

impl From<ShapeError> for DrawFault {
    fn from(own: ShapeError) -> Self {
        Self::Content(own.into())
    }
}

impl PlannedDrawing {
    fn children(&self) -> impl Iterator<Item = &Self> {
        let (base, tools) = match self {
            Self::Text { .. }
            | Self::File(_)
            | Self::Named(_)
            | Self::Sketch(_)
            | Self::Strokes(_) => (None, &[][..]),
            Self::Centered(base) | Self::Moved { base, .. } => (Some(base.as_ref()), &[][..]),
            Self::Combined { base, tools, .. } => (Some(base.as_ref()), tools.as_slice()),
        };
        base.into_iter().chain(tools)
    }

    pub(super) fn is_deeper_than(&self, most: usize) -> bool {
        match most.checked_sub(1) {
            None => true,
            Some(rest) => self.children().any(|own| own.is_deeper_than(rest)),
        }
    }

    /// Every sketch in it
    pub fn sketches(&self) -> Vec<&PlannedSketch> {
        let mut all: Vec<_> = self.children().flat_map(Self::sketches).collect();
        if let Self::Sketch(sketch) = self {
            all.push(sketch);
        }
        all
    }

    pub(in crate::history::parametric) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Text {
                font, words, size, ..
            } => {
                let mut all = vec![&mut font.0, size];
                if let Words::Input(name) = words {
                    all.push(&mut name.0);
                }
                all
            }
            Self::File(name) | Self::Named(name) => vec![&mut name.0],
            Self::Sketch(sketch) => sketch.formulas_mut(),
            Self::Strokes(outline) => outline.formulas_mut(),
            Self::Centered(base) => base.formulas_mut(),
            Self::Moved { base, by } => {
                let mut all = base.formulas_mut();
                all.extend(by.iter_mut());
                all
            }
            Self::Combined { base, tools, .. } => {
                let mut all = base.formulas_mut();
                all.extend(tools.iter_mut().flat_map(Self::formulas_mut));
                all
            }
        }
    }

    /// Whether its inputs are there and its sizes have values
    pub(in crate::history::parametric) fn check(
        &self,
        of: &Key,
        model: &ModelParts,
    ) -> Result<(), ModelError> {
        let refused = |why| ModelError::Formula {
            of: of.to_string(),
            why,
        };
        if self.is_deeper_than(MAX_NESTED_SOLIDS) {
            return Err(refused(content_error(of, ContentError::Nesting)));
        }
        self.check_leaves(model, of, &refused)
    }

    fn check_leaves(
        &self,
        model: &ModelParts,
        of: &Key,
        refused: &impl Fn(FormulaError) -> ModelError,
    ) -> Result<(), ModelError> {
        let known = &model.parameters;
        let size = |sizes| model.check_sizes(of.as_str(), sizes);
        match self {
            Self::Text {
                font,
                words,
                size: own,
                ..
            } => {
                known.drawn.font(font.name()).map_err(refused)?;
                match words {
                    Words::Input(name) => known.drawn.text(name.name()).map(drop),
                    Words::Fixed(own) if own.trim().is_empty() => {
                        Err(content_error(of, ContentError::Blank))
                    }
                    Words::Fixed(_) => Ok(()),
                }
                .map_err(refused)?;
                size(vec![Sized::positive("text size", own)])?;
            }
            Self::File(name) => known.drawn.file(name.name()).map(drop).map_err(refused)?,
            Self::Named(name) => known.drawing_of(name.name()).map(drop).map_err(refused)?,
            Self::Sketch(sketch) => size(sketch.sizes())?,
            Self::Strokes(outline) => size(outline.sizes())?,
            Self::Moved { by, .. } => size(lengths("shift", &**by).collect())?,
            Self::Combined { tools, .. } if tools.is_empty() => {
                return Err(refused(content_error(of, ContentError::NoTool)));
            }
            Self::Centered(_) | Self::Combined { .. } => {}
        }
        self.children()
            .try_for_each(|own| own.check_leaves(model, of, refused))
    }

    /// Its outlines with the inputs and the sizes of now. `solved` gets every sketch on the way
    pub(in crate::history::parametric) fn drawn(
        &self,
        known: &Parameters,
        solved: &mut dyn FnMut(&SolvedPlan),
    ) -> Result<Drawing, DrawFault> {
        let mm = |own| known.as_kind(own, Dimension::LENGTH);
        Ok(match self {
            Self::Text {
                font,
                words,
                size,
                align,
            } => {
                let letters = match words {
                    Words::Input(input) => known.drawn.text(input.name())?,
                    Words::Fixed(letters) => letters,
                };
                let options = TextOptions {
                    size: mm(size)?,
                    align: *align,
                    ..TextOptions::default()
                };
                let made = known.drawn.font(font.name())?.draw(letters, &options);
                made.map_err(|own| DrawFault::Content(own.into()))?
            }
            Self::File(input) => known.drawn.file(input.name())?.clone(),
            Self::Named(name) => known.drawing_of(name.name())?.clone(),
            Self::Sketch(sketch) => {
                let made = sketch.solved(known).map_err(DrawFault::Sketch)?;
                solved(&made);
                made.drawing
            }
            Self::Strokes(outline) => outline.drawn(known)?,
            Self::Centered(base) => base.drawn(known, solved)?.centered(v2(0., 0.))?,
            Self::Moved { base, by } => {
                let shift = Affine2::shift(mm(&by[0])?, mm(&by[1])?);
                base.drawn(known, solved)?.moved(shift)?
            }
            Self::Combined { base, op, tools } => {
                let mut made = base.drawn(known, solved)?;
                for tool in tools {
                    let tool = tool.drawn(known, solved)?;
                    made = match op {
                        Boolean::Join => made.join(&tool),
                        Boolean::Cut => made.cut(&tool),
                        Boolean::Common => made.common(&tool),
                    }?;
                }
                made
            }
        })
    }
}
