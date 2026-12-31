//! Recipes for solid generators and operations that act on a finished solid.

use std::sync::Arc;

use feruscad_files::parametric::{
    Boolean, FirstWork, Formula, Operand, PlannedBody, PlannedPath3D, PlannedPlane, PlannedSection,
    PlannedShape, PlannedShapeOp,
};
use feruscad_kernel::{Axis, FaceName, Plane, SpaceCurve, V3};
use feruscad_units::{Angle, Length};

use super::advanced::{AdvancedOp, AdvancedShape};
use super::design::direction;
use super::lower::Names;
use super::sketch::{Dimensions, exact};
use super::{Dim, DimPoint3, DrawingRecipe, ParametricError as Error, RecordedSolid, ScopeTag};
use crate::wire::WireRecipe;
use crate::{Direction, PipeArm, Solid, Wire};

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub(crate) enum ShapeRecipe {
    Advanced(Box<AdvancedShape>),
    Cone {
        bottom: Dim<Length>,
        top: Dim<Length>,
        height: Dim<Length>,
        at: DimPoint3,
    },
    Sphere {
        radius: Dim<Length>,
        center: DimPoint3,
    },
    Torus {
        ring: Dim<Length>,
        tube: Dim<Length>,
        center: DimPoint3,
    },
    Revolve {
        drawing: Arc<DrawingRecipe>,
        plane: Plane,
        axis: Axis,
        angle: Dim<Angle>,
    },
    Loft(Vec<(Arc<DrawingRecipe>, crate::DimPlane)>),
    Tube {
        arm: Arc<PipeArm>,
        wall: Dim<Length>,
        passage: bool,
    },
    Pipe {
        path: Wire,
        radius: Dim<Length>,
    },
}

#[derive(Debug)]
pub(crate) enum ShapeOpRecipe {
    Advanced(Box<AdvancedOp>),
    Mirror {
        normal: Direction,
        offset: Dim<Length>,
    },
    Resize {
        scale: [Dim<f64>; 3],
        about: Option<Box<DimPoint3>>,
    },
    ToSize {
        sizes: [Option<Length>; 3],
        follow: Option<usize>,
    },
    Shell {
        thickness: Dim<Length>,
        open: Option<Vec<FaceName>>,
    },
    Hollow(Dim<Length>),
    Offset(Dim<Length>),
}

impl Solid {
    // A single straight arm is the difference of two disk sweeps. Both
    // sweeps depend on the same bore and wall, including the extra travel
    // through the ends. Branches need the kernel's junction construction.
    pub(crate) fn with_pipe(self, arms: &[PipeArm], wall: Dim<Length>) -> Self {
        let [arm] = arms else { return self };
        if !matches!(arm.path.0.curves(), [SpaceCurve::Line { .. }])
            || arm.path.1.tag() != ScopeTag::Literal
            || matches!(arm.path.1, WireRecipe::Unsupported)
        {
            return self;
        }
        let arm = Arc::new(arm.clone());
        let sweep = |passage| {
            Arc::new(RecordedSolid::Shape(ShapeRecipe::Tube {
                arm: arm.clone(),
                wall: wall.clone(),
                passage,
            }))
        };
        self.with_recipe(RecordedSolid::Boolean {
            base: sweep(false),
            op: Boolean::Cut,
            tools: vec![sweep(true)],
        })
    }

    pub(crate) fn with_shape(self, shape: ShapeRecipe) -> Self {
        self.with_recipe(RecordedSolid::Shape(shape))
    }

    pub(crate) fn with_shape_op(self, before: &Self, op: ShapeOpRecipe) -> Self {
        self.with_recipe(RecordedSolid::ShapeOp {
            base: before.recipe().clone(),
            op,
        })
    }
}

fn point(at: &DimPoint3) -> [Formula; 3] {
    [&at.x, &at.y, &at.z].map(exact)
}

fn upright(at: &DimPoint3) -> PlannedPlane {
    PlannedPlane::facing(point(at), direction(Direction::Z))
}

// A solved outline can carry a translation on the frame. The axis of a
// revolution must be expressed relative to that same translated origin.
pub(super) fn section(
    drawing: &DrawingRecipe,
    plane: &Plane,
    sizes: &mut Dimensions,
) -> Result<(PlannedSection, [Formula; 2])> {
    section_at(drawing, plane, None, sizes)
}
fn section_at(
    drawing: &DrawingRecipe,
    plane: &Plane,
    height: Option<&Dim<Length>>,
    sizes: &mut Dimensions,
) -> Result<(PlannedSection, [Formula; 2])> {
    let (shift, drawing) = drawing.anchored()?;
    let [dx, dy] = [exact(&shift.x), exact(&shift.y)];
    let on = section_plane(plane, height, [dx.clone(), dy.clone()], sizes);
    Ok((
        PlannedSection {
            on,
            sketch: drawing.sketch(sizes)?,
        },
        [dx, dy],
    ))
}

pub(super) fn section_plane(
    plane: &Plane,
    height: Option<&Dim<Length>>,
    [dx, dy]: [Formula; 2],
    sizes: &mut Dimensions,
) -> PlannedPlane {
    let V3 { x, y, z } = plane.origin();
    let u = plane.x().vector();
    let v = plane.y().vector();
    let origin = [
        ("plane_x", x, u.x, v.x),
        ("plane_y", y, u.y, v.y),
        ("plane_z", z, u.z, v.z),
    ]
    .map(|(label, c, a, b)| {
        let at = if let ("plane_z", Some(h)) = (label, height) {
            sizes.size(plane, label, h)
        } else if c == 0. {
            Formula::mm(0.)
        } else {
            sizes.size(plane, label, &Dim::fixed(Length::mm(c)))
        };
        at + dx.clone() * a + dy.clone() * b
    });
    PlannedPlane::facing(origin, direction(Direction(plane.normal())))
        .with_x(direction(Direction(plane.x())))
}

pub(super) fn centerline(path: &Wire, sizes: &mut Dimensions) -> Result<PlannedPath3D> {
    let mut coordinate = |i: usize, p: &DimPoint3| {
        [("x", &p.x), ("y", &p.y), ("z", &p.z)]
            .map(|(axis, v)| sizes.size(path, &format!("path_{i}_{axis}"), v))
    };
    match &path.1 {
        WireRecipe::Arc(points) => {
            return Ok(PlannedPath3D::Arc(Box::new(
                [0, 1, 2].map(|i| coordinate(i, &points[i])),
            )));
        }
        WireRecipe::Lines(points) => {
            return Ok(PlannedPath3D::Polyline(
                points
                    .iter()
                    .enumerate()
                    .map(|(i, p)| coordinate(i, p))
                    .collect(),
            ));
        }
        WireRecipe::Curves(_) if path.1.tag() != ScopeTag::Literal => {
            return Err(Error::unsupported(
                "a pipe or sweep needs a polyline or three-point arc",
            ));
        }
        WireRecipe::Unsupported => return Err(Error::unsupported("the wire has no editable path")),
        WireRecipe::Literal | WireRecipe::Curves(_) => {}
    }
    let mut coordinate = |i, p: V3| coordinate(i, &crate::Point3::from(p).into());
    let mut points = vec![coordinate(0, path.0.first_place())];
    for curve in path.0.curves() {
        let SpaceCurve::Line { to, .. } = curve else {
            return Err(Error::unsupported(
                "a pipe or sweep needs a polyline or three-point arc",
            ));
        };
        points.push(coordinate(points.len(), *to));
    }
    Ok(PlannedPath3D::Polyline(points))
}

impl ShapeRecipe {
    pub(crate) fn advanced(recipe: AdvancedShape) -> Self {
        Self::Advanced(Box::new(recipe))
    }

    pub(super) fn tag(&self) -> ScopeTag {
        match self {
            Self::Advanced(a) => a.tag(),
            Self::Cone {
                bottom,
                top,
                height,
                at,
            } => ScopeTag::all([bottom.tag(), top.tag(), height.tag(), at.tag()]),
            Self::Sphere { radius, center } => radius.tag().with(center.tag()),
            Self::Torus { ring, tube, center } => {
                ScopeTag::all([ring.tag(), tube.tag(), center.tag()])
            }
            Self::Revolve { drawing, angle, .. } => drawing.tag().with(angle.tag()),
            Self::Loft(sections) => ScopeTag::all(sections.iter().map(|(d, p)| {
                d.tag()
                    .with(p.height.as_ref().map_or(ScopeTag::Literal, Dim::tag))
            })),
            Self::Tube { wall, .. } => wall.tag(),
            Self::Pipe { radius, path } => radius.tag().with(path.1.tag()),
        }
    }

    pub(super) fn lower(&self, sizes: &mut Dimensions) -> Result<PlannedShape> {
        Ok(match self {
            Self::Advanced(a) => PlannedShape::Advanced(Box::new(a.lower(sizes)?)),
            Self::Cone {
                bottom,
                top,
                height,
                at,
            } => PlannedShape::Cone {
                on: upright(at),
                bottom_radius: sizes.size(self, "bottom_radius", bottom),
                top_radius: sizes.size(self, "top_radius", top),
                height: sizes.size(self, "height", height),
            },
            Self::Sphere { radius, center } => PlannedShape::Sphere {
                center: point(center),
                radius: sizes.size(self, "radius", radius),
            },
            Self::Torus { ring, tube, center } => PlannedShape::Torus {
                on: upright(center),
                major_radius: sizes.size(self, "major_radius", ring),
                minor_radius: sizes.size(self, "minor_radius", tube),
            },
            Self::Revolve {
                drawing,
                plane,
                axis,
                angle,
            } => {
                let (PlannedSection { on, sketch }, [dx, dy]) = section(drawing, plane, sizes)?;
                let at = plane.to_local(axis.through);
                let way = axis.direction.vector();
                PlannedShape::Revolve {
                    on,
                    sketch,
                    axis_origin: [Formula::mm(at.x) - dx, Formula::mm(at.y) - dy],
                    axis_dir: [plane.x(), plane.y()]
                        .map(|axis| Formula::number(axis.vector().dot(way))),
                    angle: sizes.size(self, "angle", angle),
                }
            }
            Self::Loft(sections) => PlannedShape::Loft {
                sections: sections
                    .iter()
                    .map(|(d, p)| {
                        section_at(d, &p.plane.0, p.height.as_ref(), sizes).map(|(s, _)| s)
                    })
                    .collect::<Result<_>>()?,
            },
            Self::Tube { arm, wall, passage } => {
                let radius = sizes
                    .size(&**arm, "bore", &Dim::fixed(arm.bore))
                    .positive_length()
                    / 2.;
                let wall = sizes.size(&**arm, "wall", wall).positive_length();
                let path = &arm.path.0;
                let a = path.first_place();
                let b = path.last_place();
                let fixed = |p: V3| [p.x, p.y, p.z].map(Formula::mm);
                let (points, radius) = if *passage {
                    let by = wall.min(Formula::mm(1.));
                    let unit = (b - a).unit();
                    let beyond = |p: V3, sign: f64| {
                        [(p.x, unit.x), (p.y, unit.y), (p.z, unit.z)]
                            .map(|(v, d)| Formula::mm(v) + by.clone() * (sign * d))
                    };
                    (
                        vec![beyond(a, -1.), fixed(a), fixed(b), beyond(b, 1.)],
                        radius,
                    )
                } else {
                    (vec![fixed(a), fixed(b)], radius + wall)
                };
                PlannedShape::Pipe {
                    path: PlannedPath3D::Polyline(points),
                    radius,
                }
            }
            Self::Pipe { path, radius } => PlannedShape::Pipe {
                path: centerline(path, sizes)?,
                radius: sizes.size(self, "radius", radius),
            },
        })
    }
}

pub(super) fn operand(work: FirstWork) -> Result<Operand> {
    Ok(match work {
        FirstWork::Pad {
            on, sketch, height, ..
        } => Operand::Prism { on, sketch, height },
        FirstWork::Shape(shape) => Operand::Shape(shape),
        FirstWork::Mechanical(m) => Operand::Mechanical(m),
        FirstWork::Imported(_) => return Err(Error::unsupported("imported tool")),
    })
}

pub(super) fn hull(
    tools: &[Arc<RecordedSolid>],
    mut build: impl FnMut(&RecordedSolid) -> Result<PlannedBody>,
) -> Result<FirstWork> {
    if tools.len() < 2 {
        return Err(Error::unsupported("hull needs at least two operands"));
    }
    let tools = tools
        .iter()
        .map(|tool| {
            let body = build(tool)?;
            if body.then.is_empty() && !matches!(**tool, RecordedSolid::Named { .. }) {
                operand(body.first.work)
            } else {
                Ok(Operand::Construction(Box::new(body)))
            }
        })
        .collect::<Result<_>>()?;
    Ok(FirstWork::Shape(PlannedShape::Hull(tools)))
}

impl ShapeOpRecipe {
    pub(crate) fn advanced(recipe: AdvancedOp) -> Self {
        Self::Advanced(Box::new(recipe))
    }

    pub(crate) fn mirror(plane: crate::Plane) -> Self {
        let offset = plane.0.origin().dot(plane.0.normal().vector());
        Self::Mirror {
            normal: plane.normal(),
            offset: Length::mm(offset).into(),
        }
    }

    pub(super) fn is_transform(&self) -> bool {
        matches!(
            self,
            Self::Mirror { .. } | Self::Resize { .. } | Self::ToSize { .. }
        )
    }

    pub(crate) fn tag(&self) -> ScopeTag {
        match self {
            Self::Advanced(a) => a.tag(),
            Self::Mirror { offset, .. }
            | Self::Shell {
                thickness: offset, ..
            }
            | Self::Hollow(offset)
            | Self::Offset(offset) => offset.tag(),
            Self::Resize { scale, about } => ScopeTag::all(
                scale
                    .iter()
                    .map(Dim::tag)
                    .chain(about.as_deref().map(DimPoint3::tag)),
            ),
            Self::ToSize { .. } => ScopeTag::Literal,
        }
    }

    pub(super) fn lower(
        &self,
        base: &RecordedSolid,
        sizes: &mut Dimensions,
        names: &Names,
    ) -> Result<PlannedShapeOp> {
        Ok(match self {
            Self::Advanced(a) => PlannedShapeOp::Advanced(Box::new(a.lower(sizes, names)?)),
            Self::Mirror { normal, offset } => {
                let distance = sizes.size(self, "mirror_offset", offset);
                let origin = [normal.x(), normal.y(), normal.z()].map(|v| distance.clone() * v);
                PlannedShapeOp::Mirror(PlannedPlane::facing(origin, direction(*normal)))
            }
            Self::Resize {
                scale: [x, y, z],
                about,
            } => PlannedShapeOp::Resize {
                scale: [("scale_x", x), ("scale_y", y), ("scale_z", z)]
                    .map(|(label, factor)| sizes.size(self, label, factor)),
                about: about.as_deref().map(point),
            },
            Self::ToSize {
                sizes: target,
                follow,
            } => {
                // The existing resized API specifies final bounds. Dividing by
                // measured bounds would freeze the scale after a stock edit.
                let mut stock = base;
                while let RecordedSolid::Named { base, .. } | RecordedSolid::Shift { base, .. } =
                    stock
                {
                    stock = base;
                }
                let RecordedSolid::Block { size, .. } = stock else {
                    return Err(Error::unsupported(
                        "resize to bounds needs live stock dimensions",
                    ));
                };
                let sides = [("width", &size.x), ("depth", &size.y), ("height", &size.z)];
                let scale = [0, 1, 2].map(|i| {
                    let Some(i) = target[i].map(|_| i).or(*follow) else {
                        return Formula::number(1.);
                    };
                    let (label, side) = sides[i];
                    let want = Dim::fixed(target[i].expect("a requested size"));
                    sizes
                        .size(self, &format!("target_{label}"), &want)
                        .positive_length()
                        / sizes.size(stock, label, side)
                });
                PlannedShapeOp::Resize { scale, about: None }
            }
            Self::Shell { thickness, open } => {
                let Some(open) = open else {
                    return Err(Error::unsupported(
                        "shell opening has no persistent FaceName",
                    ));
                };
                PlannedShapeOp::Shell {
                    thickness: sizes.size(self, "thickness", thickness),
                    open_faces: open
                        .iter()
                        .map(|face| names.face(face))
                        .collect::<Result<_>>()?,
                }
            }
            Self::Hollow(wall) => PlannedShapeOp::Hollow {
                wall: sizes.size(self, "wall", wall),
            },
            Self::Offset(distance) => PlannedShapeOp::Offset {
                distance: sizes.size(self, "distance", distance),
            },
        })
    }
}
