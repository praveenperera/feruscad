//! Recipes for section sweeps, thread teeth and feature edits.
use std::sync::Arc;

use feruscad_files::parametric::{
    Formula, PlannedAdvancedOp as Op, PlannedAdvancedShape as Shape, PlannedEdgeFilter,
    PlannedPlane, PlannedSection, PlannedSketch,
};
use feruscad_units::{Angle, Length};

use super::design::direction;
use super::lower::Names;
use super::shapes::{centerline, section};
use super::sketch::{Dimensions, exact};
use super::{Dim, DimPoint3, DrawingRecipe, FaceOrigin, ParametricError as Error, ScopeTag};
use crate::{Direction, Plane, Wire};

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EdgeFilter {
    Concave,
    Convex,
    Straight,
    Curved,
    Along(Direction),
    At(Box<DimPoint3>),
}

impl EdgeFilter {
    pub(super) fn lower(&self) -> PlannedEdgeFilter {
        match self {
            Self::Concave => PlannedEdgeFilter::Concave,
            Self::Convex => PlannedEdgeFilter::Convex,
            Self::Straight => PlannedEdgeFilter::Straight,
            Self::Curved => PlannedEdgeFilter::Curved,
            Self::Along(way) => PlannedEdgeFilter::Along(direction(*way)),
            Self::At(p) => PlannedEdgeFilter::At([&p.x, &p.y, &p.z].map(exact)),
        }
    }
}

#[derive(Debug)]
pub(crate) enum AdvancedShape {
    Sweep {
        drawing: Arc<DrawingRecipe>,
        path: Wire,
        up: Direction,
    },
    SweepBetween {
        stops: Vec<(Dim<f64>, Arc<DrawingRecipe>)>,
        path: Wire,
        straight: bool,
        up: Direction,
    },
    BeveledExtrude {
        drawing: Arc<DrawingRecipe>,
        plane: Plane,
        height: Dim<Length>,
        bevel: Dim<Length>,
    },
    ThreadRidge {
        radius: Dim<Length>,
        pitch: Dim<Length>,
        height: Dim<Length>,
        depth: Option<Dim<Length>>,
        half_width: Option<Dim<Length>>,
        crest: Dim<Length>,
    },
}

// A sweep interprets a profile shift in the moving frame. Moving the datum
// instead would translate the whole path in world coordinates.
fn profile(drawing: &DrawingRecipe, sizes: &mut Dimensions) -> Result<PlannedSketch> {
    let (shift, drawing) = drawing.anchored()?;
    if shift.tag() != ScopeTag::Literal {
        return Err(Error::unsupported(
            "a solved sweep profile moves relative to its path",
        ));
    }
    drawing.sketch(sizes)
}

impl AdvancedShape {
    pub(crate) fn tag(&self) -> ScopeTag {
        match self {
            Self::Sweep { drawing, path, .. } => drawing.tag().with(path.1.tag()),
            Self::SweepBetween { stops, path, .. } => {
                ScopeTag::all(stops.iter().map(|(share, d)| share.tag().with(d.tag())))
                    .with(path.1.tag())
            }
            Self::BeveledExtrude {
                drawing,
                height,
                bevel,
                ..
            } => ScopeTag::all([drawing.tag(), height.tag(), bevel.tag()]),
            Self::ThreadRidge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
            } => ScopeTag::all(
                [radius, pitch, height, crest]
                    .into_iter()
                    .chain(depth)
                    .chain(half_width)
                    .map(Dim::tag),
            ),
        }
    }

    pub(super) fn lower(&self, sizes: &mut Dimensions) -> Result<Shape> {
        Ok(match self {
            Self::Sweep { drawing, path, up } => Shape::Sweep {
                on: PlannedPlane::xy(),
                sketch: profile(drawing, sizes)?,
                path: centerline(path, sizes)?,
                up: Some(direction(*up)),
            },
            Self::SweepBetween {
                stops,
                path,
                straight,
                up,
            } => Shape::SweepBetween {
                stops: stops
                    .iter()
                    .map(|(share, drawing)| {
                        let at = sizes.size(share, "share", share);
                        Ok((at, profile(drawing, sizes)?))
                    })
                    .collect::<Result<_>>()?,
                path: centerline(path, sizes)?,
                straight: *straight,
                up: Some(direction(*up)),
            },
            Self::BeveledExtrude {
                drawing,
                plane,
                height,
                bevel,
            } => {
                let (PlannedSection { on, sketch }, _) = section(drawing, &plane.0, sizes)?;
                Shape::BeveledExtrude {
                    on,
                    sketch,
                    height: sizes.size(self, "height", height),
                    bevel: sizes.size(self, "bevel", bevel),
                }
            }
            Self::ThreadRidge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
            } => {
                let pitch = sizes.size(self, "pitch", pitch);
                let depth = depth
                    .as_ref()
                    .map_or_else(|| pitch.clone() * 0.6, |d| sizes.size(self, "depth", d));
                let crest = sizes.size(self, "crest", crest);
                // The kernel defaults to 0.42 pitch at the foot, 0.3 mm
                // below the wall. The IR takes the half-width at the wall.
                let half_width = match half_width {
                    Some(w) => sizes.size(self, "half_width", w),
                    None => {
                        let root = Formula::mm(0.3);
                        crest.clone()
                            + (pitch.clone() * 0.42 - crest.clone())
                                * (depth.clone() / (depth.clone() + root))
                    }
                };
                Shape::ThreadRidge {
                    radius: sizes.size(self, "radius", radius),
                    pitch,
                    height: sizes.size(self, "height", height),
                    depth,
                    half_width,
                    crest,
                }
            }
        })
    }
}

#[derive(Debug)]
pub(crate) enum AdvancedOp {
    ShellAround(FaceOrigin, Dim<Length>),
    Thicken(FaceOrigin, Dim<Length>),
    Draft(FaceOrigin, Plane, Dim<Angle>),
    Stretch(Direction, Dim<Length>, Dim<Length>),
    MoveFaces(FaceOrigin, Dim<Length>, Dim<Length>),
    PushFaces(FaceOrigin, Dim<Length>),
}

impl AdvancedOp {
    pub(crate) fn tag(&self) -> ScopeTag {
        match self {
            Self::ShellAround(_, d) | Self::Thicken(_, d) | Self::PushFaces(_, d) => d.tag(),
            Self::Draft(_, _, a) => a.tag(),
            Self::Stretch(_, a, b) | Self::MoveFaces(_, a, b) => a.tag().with(b.tag()),
        }
    }

    pub(super) fn lower(&self, sizes: &mut Dimensions, names: &Names) -> Result<Op> {
        let faces = |origin: &FaceOrigin| match origin {
            FaceOrigin::Named(face) => Ok(vec![names.face(face)?]),
            _ => Err(Error::unsupported(
                "face selection has no persistent FaceName",
            )),
        };
        Ok(match self {
            Self::ShellAround(open, wall) => {
                let open_flat = matches!(open, FaceOrigin::Flat);
                Op::ShellAround {
                    wall: sizes.size(self, "wall", wall),
                    open_flat,
                    open_faces: if open_flat { vec![] } else { faces(open)? },
                }
            }
            Self::Thicken(selected, thickness) => Op::Thicken {
                faces: faces(selected)?,
                thickness: sizes.size(self, "thickness", thickness),
            },
            Self::Draft(selected, plane, angle) => {
                let p = plane.0.origin();
                Op::Draft {
                    faces: faces(selected)?,
                    neutral: PlannedPlane::facing(
                        [p.x, p.y, p.z].map(Formula::mm),
                        direction(plane.normal()),
                    )
                    .with_x(direction(Direction(plane.0.x()))),
                    angle: sizes.size(self, "angle", angle),
                }
            }
            Self::Stretch(axis, at, delta) => Op::Stretch {
                axis: direction(*axis),
                at: sizes.size(self, "at", at),
                delta: sizes.size(self, "delta", delta),
            },
            Self::MoveFaces(selected, distance, others) => Op::MoveFaces {
                faces: faces(selected)?,
                distance: sizes.size(self, "distance", distance),
                others: sizes.size(self, "others", others),
            },
            Self::PushFaces(selected, distance) => Op::PushFaces {
                faces: faces(selected)?,
                distance: sizes.size(self, "distance", distance),
            },
        })
    }
}
