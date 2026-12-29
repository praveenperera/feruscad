//! Formula-driven planar drawings in a solved sketch.

use std::collections::BTreeMap;

use feruscad_kernel::{Affine2, Drawing, Loop, Path, Profile, ShapeError, V2, v2};
use feruscad_units::Dimension;

use super::{Formula, Key, NoDrawing, Parameters, PlannedLoop, Sized, SketchPlanError};

/// How the offset joins two edges at a corner.
pub use feruscad_kernel::CornerJoin as PlannedCornerJoin;

/// One stroke from the current pen position, in sketch coordinates.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "the variants explain their fields")]
pub enum PlannedSegment2d {
    /// A straight line to (x, y).
    LineTo { x: Formula, y: Formula },
    /// A circular arc through the given point to (x, y).
    ArcTo {
        through: [Formula; 2],
        x: Formula,
        y: Formula,
    },
}

/// The material to keep from two planar drawings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileBoolOp {
    /// Either drawing.
    Union,
    /// The left drawing outside the right one.
    Difference,
    /// The area common to both drawings.
    Intersection,
}

/// A drawing evaluated in the plane of its sketch before extrusion.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "the variants explain their fields")]
pub enum PlannedProfile2d {
    /// Axis-aligned ellipse with positive semi-axes in sketch coordinates.
    Ellipse {
        center: [Formula; 2],
        radius_x: Formula,
        radius_y: Formula,
    },
    /// A closed path. A final straight segment fills any gap back to the start.
    Path {
        start: [Formula; 2],
        segments: Vec<PlannedSegment2d>,
        closed: bool,
    },
    /// A slot between the centers of its semicircular ends.
    Slot {
        from: [Formula; 2],
        to: [Formula; 2],
        width: Formula,
    },
    /// Circumradius and counterclockwise rotation from a first vertex on +Y.
    RegularPolygon {
        center: [Formula; 2],
        radius: Formula,
        sides: Formula,
        rotation: Formula,
    },
    /// Combine the two drawings, keeping all resulting areas and holes.
    Boolean {
        op: ProfileBoolOp,
        left: Box<Self>,
        right: Box<Self>,
    },
    /// Move the boundary outward for positive distances and inward for negative ones.
    Offset {
        base: Box<Self>,
        distance: Formula,
        join: PlannedCornerJoin,
    },
    /// An outline defined by the sketch's named points.
    Loop(Box<PlannedLoop>),
}

impl PlannedLoop {
    pub(super) fn validate(&self, depth: usize) -> Result<(), SketchPlanError> {
        match self {
            Self::Polygon(p) | Self::UnorientedPolygon(p) if p.len() < 3 => {
                Err(SketchPlanError::TooFewPoints)
            }
            Self::Profile2d(profile) => profile.validate(depth),
            _ => Ok(()),
        }
    }
}

impl PlannedProfile2d {
    fn validate(&self, depth: usize) -> Result<(), SketchPlanError> {
        if depth >= 32 {
            return Err(SketchPlanError::ProfileNesting);
        }
        match self {
            Self::Path {
                closed, segments, ..
            } if !closed || segments.is_empty() => Err(SketchPlanError::InvalidPath),
            Self::Boolean { left, right, .. } => {
                left.validate(depth + 1)?;
                right.validate(depth + 1)
            }
            Self::Offset { base, .. } => base.validate(depth + 1),
            Self::Loop(own) => own.validate(depth + 1),
            _ => Ok(()),
        }
    }

    pub(super) fn points(&self) -> Vec<&Key> {
        match self {
            Self::Loop(own) => own.points(),
            Self::Boolean { left, right, .. } => {
                let mut points = left.points();
                points.extend(right.points());
                points
            }
            Self::Offset { base, .. } => base.points(),
            Self::Ellipse { .. }
            | Self::Path { .. }
            | Self::Slot { .. }
            | Self::RegularPolygon { .. } => vec![],
        }
    }

    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        fn xy([x, y]: [&Formula; 2]) -> [Sized<'_>; 2] {
            [Sized::length("x", x), Sized::length("y", y)]
        }
        match self {
            Self::Path {
                start, segments, ..
            } => {
                let mut sizes = Vec::from(xy(start.each_ref()));
                for segment in segments {
                    match segment {
                        PlannedSegment2d::LineTo { x, y } => sizes.extend(xy([x, y])),
                        PlannedSegment2d::ArcTo { through, x, y } => {
                            sizes.extend(xy(through.each_ref()));
                            sizes.extend(xy([x, y]));
                        }
                    }
                }
                sizes
            }
            Self::Ellipse {
                center: [x, y],
                radius_x,
                radius_y,
            } => vec![
                Sized::length("x", x),
                Sized::length("y", y),
                Sized::positive("radius_x", radius_x),
                Sized::positive("radius_y", radius_y),
            ],
            Self::Slot { from, to, width } => {
                let mut sizes = Vec::from(xy(from.each_ref()));
                sizes.extend(xy(to.each_ref()));
                sizes.push(Sized::length("width", width));
                sizes
            }
            Self::RegularPolygon {
                center: [x, y],
                radius,
                sides,
                rotation,
            } => vec![
                Sized::length("x", x),
                Sized::length("y", y),
                Sized::length("radius", radius),
                Sized {
                    positive: false,
                    label: "sides",
                    formula: sides,
                    dimension: Dimension::NONE,
                },
                Sized::angle("rotation", rotation),
            ],
            Self::Loop(own) => own.sizes(),
            Self::Boolean { left, right, .. } => {
                let mut sizes = left.sizes();
                sizes.extend(right.sizes());
                sizes
            }
            Self::Offset { base, distance, .. } => {
                let mut sizes = base.sizes();
                sizes.push(Sized::length("distance", distance));
                sizes
            }
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Path {
                start, segments, ..
            } => {
                let mut formulas: Vec<_> = start.iter_mut().collect();
                for segment in segments {
                    match segment {
                        PlannedSegment2d::LineTo { x, y } => formulas.extend([x, y]),
                        PlannedSegment2d::ArcTo { through, x, y } => {
                            formulas.extend(through);
                            formulas.extend([x, y]);
                        }
                    }
                }
                formulas
            }
            Self::Ellipse {
                center: [x, y],
                radius_x,
                radius_y,
            } => vec![x, y, radius_x, radius_y],
            Self::Slot {
                from: [a, b],
                to: [c, d],
                width,
            } => vec![a, b, c, d, width],
            Self::RegularPolygon {
                center: [x, y],
                radius,
                sides,
                rotation,
            } => vec![x, y, radius, sides, rotation],
            Self::Loop(own) => own.formulas_mut(),
            Self::Boolean { left, right, .. } => {
                let mut formulas = left.formulas_mut();
                formulas.extend(right.formulas_mut());
                formulas
            }
            Self::Offset { base, distance, .. } => {
                let mut formulas = base.formulas_mut();
                formulas.push(distance);
                formulas
            }
        }
    }

    pub(super) fn drawn(
        &self,
        places: &BTreeMap<&Key, V2>,
        parameters: &Parameters,
    ) -> Result<Drawing, NoDrawing> {
        let length = |f: &Formula| parameters.as_kind(f, Dimension::LENGTH);
        let point =
            |[x, y]: &[Formula; 2]| -> Result<_, NoDrawing> { Ok(v2(length(x)?, length(y)?)) };
        let outline = match self {
            Self::Ellipse {
                center,
                radius_x,
                radius_y,
            } => {
                let at = point(center)?;
                Loop::ellipse(length(radius_x)?, length(radius_y)?)?
                    .moved(Affine2::shift(at.x, at.y))?
            }
            Self::Path {
                start, segments, ..
            } => {
                let mut path = Path::start(point(start)?)?;
                for segment in segments {
                    match segment {
                        PlannedSegment2d::LineTo { x, y } => {
                            path.line_to(v2(length(x)?, length(y)?))?
                        }
                        PlannedSegment2d::ArcTo { through, x, y } => {
                            path.arc_through(point(through)?, v2(length(x)?, length(y)?))?
                        }
                    };
                }
                path.close()?
            }
            Self::Slot { from, to, width } => {
                let (a, b, width) = (point(from)?, point(to)?, length(width)?);
                let axis = b - a;
                if width <= 0. || axis.len() == 0. {
                    return Err(NoDrawing::Shape(
                        "a slot needs positive width and distinct ends".into(),
                    ));
                }
                let end = axis * (width / 2. / axis.len());
                let side = end.left();
                let mut path = Path::start(a - side)?;
                path.line_to(b - side)?
                    .arc_through(b + end, b + side)?
                    .line_to(a + side)?
                    .arc_through(a - end, a - side)?;
                path.close()?
            }
            Self::RegularPolygon {
                center,
                radius,
                sides,
                rotation,
            } => {
                let n = parameters.as_kind(sides, Dimension::NONE)?;
                if n < 3. || n.fract() != 0. {
                    return Err(NoDrawing::Shape(
                        "the side count must be an integer of at least 3".into(),
                    ));
                }
                let turn = parameters.as_kind(rotation, Dimension::ANGLE)?;
                let at = point(center)?;
                Loop::polysides(length(radius)?, n as usize, 0.)?
                    .moved(Affine2::turn(turn).then(Affine2::shift(at.x, at.y)))?
            }
            Self::Loop(own) => return own.drawn(places, parameters)?.with_holes(vec![]),
            Self::Boolean { op, left, right } => {
                let a = left.drawn(places, parameters)?;
                let b = right.drawn(places, parameters)?;
                return Ok(match op {
                    ProfileBoolOp::Union => a.join(&b)?,
                    ProfileBoolOp::Difference => a.cut(&b)?,
                    ProfileBoolOp::Intersection => a.common(&b)?,
                });
            }
            Self::Offset {
                base,
                distance,
                join,
            } => {
                return Ok(base
                    .drawn(places, parameters)?
                    .offset(length(distance)?, *join)?);
            }
        };
        Ok(Profile::new(outline)?.into())
    }
}

impl From<ShapeError> for NoDrawing {
    fn from(why: ShapeError) -> Self {
        Self::Shape(why.to_string())
    }
}

// Keep plain loops intact until Profile::with_holes sets their winding.
// A computed boundary may already enclose several areas or holes.
pub(super) enum Boundary {
    Simple(Loop),
    Computed(Drawing),
}

impl Boundary {
    fn with_holes(self, holes: Vec<Loop>) -> Result<Drawing, NoDrawing> {
        Ok(match self {
            Self::Simple(outer) => Profile::with_holes(outer, holes)?.into(),
            Self::Computed(drawing) if holes.is_empty() => drawing,
            Self::Computed(drawing) => drawing.with_holes(&holes)?,
        })
    }
}

pub(super) fn drawing_with_holes(
    outline: &PlannedLoop,
    holes: &[PlannedLoop],
    places: &BTreeMap<&Key, V2>,
    parameters: &Parameters,
) -> Result<Drawing, NoDrawing> {
    let outer = outline.drawn(places, parameters)?;
    let mut outlines = Vec::new();
    for hole in holes {
        match hole.drawn(places, parameters)? {
            Boundary::Simple(own) => outlines.push(own),
            Boundary::Computed(drawing) => {
                // Match the SDK: each separate area makes a hole, but a ring
                // would leave a loose piece of material in its middle.
                for area in drawing.profiles() {
                    let [outline] = area.loops() else {
                        return Err(NoDrawing::Shape(
                            "a hole cannot have holes of its own".into(),
                        ));
                    };
                    outlines.push(outline.clone());
                }
            }
        }
    }
    outer.with_holes(outlines)
}
