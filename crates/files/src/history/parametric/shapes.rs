//! Editable solid features. Only the numeric history handed to extrusion writers is fixed.
pub mod freeform_topo;
pub mod joinery;
pub mod sampling;
pub mod seams;
pub mod solid_op;
pub mod surface_detail;
pub mod terms;

#[path = "advanced.rs"]
pub(crate) mod advanced;
use super::formula::text_inputs::drawing::DrawFault;
use super::rebuild::{self, Growing, Step, first_pad};
use super::sketch::SolvedPlan;
use super::{
    ContentError, FirstWork, Formula, Key, ModelError, ModelParts, Operand, Parameters,
    PlannedBody, PlannedDrawing, PlannedPlane, PlannedSketch, RebuildError, Sized, SketchState,
    Work, formula_error,
};
use super::{Origin, PlannedRule, PlannedTransform};
use crate::history::{FixedReason, History, graph::FeatureKind};
use advanced::{PlannedAdvancedOp, PlannedAdvancedShape};
use feruscad_kernel::{
    self as k, Affine, Axis, Direction, FaceName, Plane, Solid, Tolerance, V3, Wire, v2, v3,
};
use feruscad_units::Dimension;
use std::sync::Arc;

/// One profile of a loft in its own local coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedSection {
    /// Section frame.
    pub on: PlannedPlane,
    /// Profile, including holes.
    pub sketch: PlannedSketch,
}

/// Centerline in part coordinates, in lengths.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedPath3D {
    /// Successive vertices, including both ends.
    Polyline(Vec<[Formula; 3]>),
    /// Three points on a circle, in travel order.
    Arc(Box<[[Formula; 3]; 3]>),
}

/// A free solid in part coordinates.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "dimensions are named for their geometry")]
pub enum PlannedShape {
    /// Additional editable geometry.
    Advanced(Box<PlannedAdvancedShape>),
    /// A frustum or a cone with either end pointed, rising along the plane normal.
    Cone {
        on: PlannedPlane,
        bottom_radius: Formula,
        top_radius: Formula,
        height: Formula,
    },
    /// A ball at the given center.
    Sphere {
        center: [Formula; 3],
        radius: Formula,
    },
    /// A ring around the plane normal.
    Torus {
        on: PlannedPlane,
        major_radius: Formula,
        minor_radius: Formula,
    },
    /// Turn a sketch around an in-plane axis given by a point and a dimensionless direction.
    Revolve {
        on: PlannedPlane,
        sketch: PlannedSketch,
        axis_origin: [Formula; 2],
        axis_dir: [Formula; 2],
        angle: Formula,
    },
    /// Join successive profiles in order.
    Loft { sections: Vec<PlannedSection> },
    /// Sweep a disk along a centerline.
    Pipe {
        path: PlannedPath3D,
        radius: Formula,
    },
    /// Convex envelope of independent solids.
    Hull(Vec<Operand>),
}

/// A change to the preceding solid.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "dimensions are named for their geometry")]
pub enum PlannedShapeOp {
    /// Additional editable geometry.
    Advanced(Box<PlannedAdvancedOp>),
    /// Reflect in a datum plane.
    Mirror(PlannedPlane),
    /// Scale along the part axes about a point (the origin by default).
    Resize {
        scale: [Formula; 3],
        about: Option<[Formula; 3]>,
    },
    /// Leave an inward wall except on the named faces.
    Shell {
        thickness: Formula,
        open_faces: Vec<FaceName>,
    },
    /// Leave a closed inward wall.
    Hollow { wall: Formula },
    /// Grow outward by a signed length, shrinking for negative values.
    Offset { distance: Formula },
}

fn numbers<'a>(label: &'static str, values: &'a [Formula]) -> impl Iterator<Item = Sized<'a>> {
    values.iter().map(move |formula| Sized {
        positive: false,
        label,
        formula,
        dimension: Dimension::NONE,
    })
}

fn lengths<'a>(label: &'static str, values: &'a [Formula]) -> impl Iterator<Item = Sized<'a>> {
    values.iter().map(move |f| Sized::length(label, f))
}

impl PlannedShape {
    pub(crate) fn kind(&self) -> FeatureKind {
        match self {
            Self::Advanced(a) => a.kind(),
            Self::Cone { .. } => FeatureKind::Cone,
            Self::Sphere { .. } => FeatureKind::Ball,
            Self::Torus { .. } => FeatureKind::Ring,
            Self::Revolve { .. } => FeatureKind::Turned,
            Self::Loft { .. } => FeatureKind::Loft,
            Self::Pipe { .. } => FeatureKind::Pipe,
            Self::Hull(_) => FeatureKind::Hull,
        }
    }

    pub(super) fn sketch(&self) -> Option<&PlannedSketch> {
        match self {
            Self::Advanced(a) => a.sketch(),
            Self::Revolve { sketch, .. } => Some(sketch),
            Self::Loft { sections } => sections.first().map(|s| &s.sketch),
            _ => None,
        }
    }

    // The primary sketch is visited by the ordinary feature traversal.
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = Vec::new();
        match self {
            Self::Advanced(a) => return a.sizes(),
            Self::Cone {
                on,
                bottom_radius,
                top_radius,
                height,
            } => {
                all.extend(on.sizes());
                all.extend([
                    Sized::length("bottom_radius", bottom_radius),
                    Sized::length("top_radius", top_radius),
                    Sized::length("height", height),
                ]);
            }
            Self::Sphere { center, radius } => {
                all.extend(lengths("center", center));
                all.push(Sized::length("radius", radius));
            }
            Self::Torus {
                on,
                major_radius,
                minor_radius,
            } => {
                all.extend(on.sizes());
                all.extend([
                    Sized::length("major_radius", major_radius),
                    Sized::length("minor_radius", minor_radius),
                ]);
            }
            Self::Revolve {
                on,
                axis_origin,
                axis_dir,
                angle,
                ..
            } => {
                all.extend(on.sizes());
                all.extend(lengths("axis_origin", axis_origin));
                all.extend(numbers("axis_dir", axis_dir));
                all.push(Sized::angle("angle", angle));
            }
            Self::Loft { sections } => {
                for (i, s) in sections.iter().enumerate() {
                    all.extend(s.on.sizes());
                    if i != 0 {
                        all.extend(s.sketch.sizes());
                    }
                }
            }
            Self::Pipe { path, radius } => {
                let points: &[_] = match path {
                    PlannedPath3D::Polyline(p) => p,
                    PlannedPath3D::Arc(p) => &p[..],
                };
                all.extend(lengths("path", points.as_flattened()));
                all.push(Sized::length("radius", radius));
            }
            Self::Hull(tools) => {
                for tool in tools {
                    match tool {
                        Operand::Shape(shape) => {
                            all.extend(shape.sizes());
                            all.extend(shape.sketch().into_iter().flat_map(PlannedSketch::sizes));
                        }
                        Operand::Prism { on, sketch, height } => {
                            all.extend(on.sizes());
                            all.extend(sketch.sizes());
                            all.push(Sized::length("height", height));
                        }
                        Operand::Mechanical(m) => all.extend(m.sizes()),
                        Operand::Construction(body) => body.hull_sizes(&mut all),
                    }
                }
            }
        }
        all
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = Vec::new();
        match self {
            Self::Advanced(a) => return a.formulas_mut(),
            Self::Cone {
                on,
                bottom_radius,
                top_radius,
                height,
            } => {
                all.extend(on.formulas_mut());
                all.extend([bottom_radius, top_radius, height]);
            }
            Self::Sphere { center, radius } => {
                all.extend(center);
                all.push(radius);
            }
            Self::Torus {
                on,
                major_radius,
                minor_radius,
            } => {
                all.extend(on.formulas_mut());
                all.extend([major_radius, minor_radius]);
            }
            Self::Revolve {
                on,
                sketch,
                axis_origin,
                axis_dir,
                angle,
            } => {
                all.extend(on.formulas_mut());
                all.extend(sketch.formulas_mut());
                all.extend(axis_origin);
                all.extend(axis_dir);
                all.push(angle);
            }
            Self::Loft { sections } => {
                for s in sections {
                    all.extend(s.on.formulas_mut());
                    all.extend(s.sketch.formulas_mut());
                }
            }
            Self::Pipe { path, radius } => {
                let points: &mut [_] = match path {
                    PlannedPath3D::Polyline(p) => p,
                    PlannedPath3D::Arc(p) => &mut p[..],
                };
                all.extend(points.as_flattened_mut());
                all.push(radius);
            }
            Self::Hull(tools) => {
                for tool in tools {
                    match tool {
                        Operand::Shape(shape) => all.extend(shape.formulas_mut()),
                        Operand::Prism { on, sketch, height } => {
                            all.extend(on.formulas_mut());
                            all.extend(sketch.formulas_mut());
                            all.push(height);
                        }
                        Operand::Mechanical(m) => all.extend(m.formulas_mut()),
                        Operand::Construction(body) => all.extend(body.formulas_mut()),
                    }
                }
            }
        }
        all
    }
}

type Constraint<'a> = (&'a Key, Origin, &'a PlannedRule);

impl PlannedShape {
    // A feature may consume several profiles. Keep every rule, even though
    // the feature graph has space for only one primary sketch per step.
    fn constraints<'a>(&'a self, name: &'a Key, origin: Origin, out: &mut Vec<Constraint<'a>>) {
        let rules =
            |sketch: &'a PlannedSketch| sketch.rules().iter().map(move |rule| (name, origin, rule));
        match self {
            Self::Advanced(a) => out.extend(a.sketches().into_iter().flat_map(rules)),
            Self::Revolve { sketch, .. } => out.extend(rules(sketch)),
            Self::Loft { sections } => out.extend(sections.iter().flat_map(|s| rules(&s.sketch))),
            Self::Hull(tools) => {
                for tool in tools {
                    match tool {
                        Operand::Prism { sketch, .. } => out.extend(rules(sketch)),
                        Operand::Shape(shape) => shape.constraints(name, origin, out),
                        Operand::Mechanical(_) => {}
                        Operand::Construction(body) => body.collect_constraints(out),
                    }
                }
            }
            _ => {}
        }
    }
}

impl PlannedBody {
    pub(super) fn collect_constraints<'a>(&'a self, out: &mut Vec<Constraint<'a>>) {
        let first = &self.first;
        if let FirstWork::Shape(shape) = &first.work {
            shape.constraints(&first.name, first.origin(), out);
        } else if let Some(sketch) = first.sketch() {
            out.extend(
                sketch
                    .rules()
                    .iter()
                    .map(|r| (&first.name, first.origin(), r)),
            );
        }
        for step in &self.then {
            if let Some(body) = step.construction() {
                body.collect_constraints(out);
            } else if let Some(Operand::Shape(shape)) = step.tool() {
                shape.constraints(&step.name, step.origin.into(), out);
            } else if let Some(sketch) = step.sketch() {
                out.extend(
                    sketch
                        .rules()
                        .iter()
                        .map(|r| (&step.name, step.origin.into(), r)),
                );
            }
        }
    }

    // Hull inputs have local feature names. Their dimensions drive the enclosing hull.
    fn hull_sizes<'a>(&'a self, all: &mut Vec<Sized<'a>>) {
        all.extend(self.first.sizes());
        all.extend(
            self.first
                .sketch()
                .into_iter()
                .flat_map(PlannedSketch::sizes),
        );
        for step in &self.then {
            all.extend(step.sizes());
            all.extend(step.sketch().into_iter().flat_map(PlannedSketch::sizes));
            if let Some(tool) = step.construction() {
                tool.hull_sizes(all);
            }
        }
    }

    pub(super) fn non_extrusion(&self) -> Option<&Key> {
        if matches!(self.first.work, FirstWork::Shape(_)) {
            return Some(&self.first.name);
        }
        self.then.iter().find_map(|step| match &step.work {
            Work::Move(PlannedTransform::ShapeOp(_))
            | Work::Boolean {
                tool: Operand::Shape(_),
                ..
            } => Some(&step.name),
            _ => step.construction().and_then(Self::non_extrusion),
        })
    }
}

impl PlannedShapeOp {
    pub(crate) fn kind(&self) -> FeatureKind {
        match self {
            Self::Advanced(a) => a.kind(),
            Self::Mirror(_) => FeatureKind::Mirror,
            Self::Resize { .. } => FeatureKind::Resize,
            Self::Shell { .. } => FeatureKind::Shell,
            Self::Hollow { .. } => FeatureKind::Hollow,
            Self::Offset { .. } => FeatureKind::Offset,
        }
    }
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Advanced(a) => a.sizes(),
            Self::Mirror(on) => on.sizes(),
            Self::Resize { scale, about } => numbers("scale", scale)
                .chain(about.iter().flat_map(|p| lengths("about", p)))
                .collect(),
            Self::Shell { thickness, .. } => vec![Sized::length("thickness", thickness)],
            Self::Hollow { wall } => vec![Sized::length("wall", wall)],
            Self::Offset { distance } => vec![Sized::length("distance", distance)],
        }
    }
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Advanced(a) => a.formulas_mut(),
            Self::Mirror(on) => on.formulas_mut(),
            Self::Resize { scale, about } => {
                scale.iter_mut().chain(about.iter_mut().flatten()).collect()
            }
            Self::Shell { thickness, .. } => vec![thickness],
            Self::Hollow { wall } => vec![wall],
            Self::Offset { distance } => vec![distance],
        }
    }
    pub(super) fn faces(&self) -> Vec<&FaceName> {
        match self {
            Self::Advanced(a) => a.faces(),
            Self::Shell { open_faces, .. } => open_faces.iter().collect(),
            _ => Vec::new(),
        }
    }
}

impl ModelParts {
    pub(super) fn check_shapes(&self, body: &PlannedBody) -> Result<(), ModelError> {
        if let FirstWork::Shape(shape) = &body.first.work {
            self.check_shape(&body.first.name, shape)?;
        }
        for step in &body.then {
            let value = |f| {
                self.parameters
                    .value_of(f)
                    .map(|v| v.value)
                    .map_err(|why| formula_error(step.name.as_str(), why))
            };
            let invalid = |why| ModelError::InvalidShape {
                feature: step.name.clone(),
                why,
            };
            if let Some(Operand::Shape(shape)) = step.tool() {
                self.check_shape(&step.name, shape)?;
            }
            match &step.work {
                Work::Move(PlannedTransform::ShapeOp(op)) => match op.as_ref() {
                    PlannedShapeOp::Advanced(op) => op.check(&step.name, &self.parameters)?,
                    PlannedShapeOp::Resize { scale, .. } => {
                        for factor in scale {
                            if value(factor)? <= 0. {
                                return Err(invalid("scale factors must be positive"));
                            }
                        }
                    }
                    PlannedShapeOp::Shell {
                        thickness,
                        open_faces,
                    } => {
                        if open_faces
                            .iter()
                            .any(|face| matches!(face.selection(),k::FacePart::Side{n,of} if n>=of))
                        {
                            return Err(invalid("shell side index is out of range"));
                        }
                        if open_faces.is_empty() || value(thickness)? <= 0. {
                            return Err(invalid("shell needs an open face and positive thickness"));
                        }
                    }
                    PlannedShapeOp::Hollow { wall } if value(wall)? <= 0. => {
                        return Err(invalid("wall must be positive"));
                    }
                    _ => {}
                },
                Work::Move(motion) => motion.check_rigid(&step.name)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn check_shape(&self, name: &Key, shape: &PlannedShape) -> Result<(), ModelError> {
        let value = |f| {
            self.parameters
                .value_of(f)
                .map(|v| v.value)
                .map_err(|why| formula_error(name.as_str(), why))
        };
        let invalid = |why| ModelError::InvalidShape {
            feature: name.clone(),
            why,
        };
        match shape {
            PlannedShape::Cone {
                bottom_radius,
                top_radius,
                height,
                ..
            } => {
                let (a, b) = (value(bottom_radius)?, value(top_radius)?);
                if a < 0. || b < 0. || a.max(b) == 0. || value(height)? <= 0. {
                    return Err(invalid(
                        "cone needs positive height and nonnegative radii, at least one positive",
                    ));
                }
            }
            PlannedShape::Sphere { radius, .. } | PlannedShape::Pipe { radius, .. }
                if value(radius)? <= 0. =>
            {
                return Err(invalid("radius must be positive"));
            }
            PlannedShape::Pipe {
                path: PlannedPath3D::Polyline(points),
                ..
            } if points.len() < 2 => return Err(invalid("pipe needs at least two points")),
            PlannedShape::Torus {
                major_radius,
                minor_radius,
                ..
            } => {
                let minor = value(minor_radius)?;
                if minor <= 0. || value(major_radius)? <= minor {
                    return Err(invalid("torus requires major radius > minor radius > 0"));
                }
            }
            PlannedShape::Revolve {
                axis_dir: [x, y],
                angle,
                ..
            } => {
                let angle = value(angle)?;
                if angle <= 0. || angle > 360. || (value(x)? == 0. && value(y)? == 0.) {
                    return Err(invalid(
                        "revolve needs a nonzero axis and an angle in (0, 360] degrees",
                    ));
                }
            }
            PlannedShape::Advanced(a) => a.check(name, &self.parameters)?,
            PlannedShape::Loft { sections } if sections.len() < 2 => {
                return Err(invalid("loft needs at least two sections"));
            }
            PlannedShape::Hull(tools) => {
                if tools.len() < 2 {
                    return Err(invalid("hull needs at least two operands"));
                }
                for tool in tools {
                    match tool {
                        Operand::Shape(s) => self.check_shape(name, s)?,
                        Operand::Construction(body) => {
                            if matches!(body.first.work, FirstWork::Imported(_)) {
                                return Err(ModelError::ImportedTool(name.clone()));
                            }
                            self.check_body(body.name.as_str(), body)?;
                        }
                        Operand::Mechanical(m) => m.check(name.as_str(), &self.parameters)?,
                        Operand::Prism { .. } => {}
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

// All sizes have been dimension-checked by ModelParts, including nested operands.
struct Build<'a> {
    step: &'a Step<'a>,
    parameters: &'a Parameters,
}

impl Build<'_> {
    fn value(&self, f: &Formula) -> Result<f64, RebuildError> {
        self.parameters
            .value_of(f)
            .map(|q| q.value)
            .map_err(|why| RebuildError::Formula {
                of: self.step.to_string(),
                why,
            })
    }

    fn point(&self, [x, y, z]: &[Formula; 3]) -> Result<V3, RebuildError> {
        Ok(v3(self.value(x)?, self.value(y)?, self.value(z)?))
    }

    fn plane(&self, on: &PlannedPlane) -> Result<Plane, RebuildError> {
        on.resolve(self.parameters).map_err(|e| self.step.frame(e))
    }

    fn wire(&self, path: &PlannedPath3D) -> Result<Wire, RebuildError> {
        match path {
            PlannedPath3D::Polyline(points) => Wire::lines(
                &points
                    .iter()
                    .map(|p| self.point(p))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            PlannedPath3D::Arc(points) => {
                let [a, b, c] = points.as_ref();
                Wire::arc_through(self.point(a)?, self.point(b)?, self.point(c)?)
            }
        }
        .map_err(self.step.shape())
    }
    fn sheet(
        &self,
        on: &PlannedPlane,
        sketch: &PlannedSketch,
        states: &mut Vec<SketchState>,
    ) -> Result<k::Sheet, RebuildError> {
        let plane = self.plane(on)?;
        let solved = self.step.solved(self.parameters, sketch)?;
        states.push(SketchState {
            feature: self.step.name.clone(),
            plane,
            places: solved.places,
            freedom: solved.freedom,
        });
        Ok(solved.drawing.on(plane))
    }

    fn failure(&self, why: impl ToString) -> RebuildError {
        RebuildError::Operation {
            of: self.step.to_string(),
            why: why.to_string(),
        }
    }

    fn solid(
        &self,
        shape: &PlannedShape,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        let bad = self.step.shape();
        let tolerance = Tolerance::STANDARD;
        match shape {
            PlannedShape::Advanced(a) => self.advanced_shape(a, states),
            PlannedShape::Cone {
                on,
                bottom_radius,
                top_radius,
                height,
            } => {
                let plane = self.plane(on)?;
                k::cone(
                    self.value(bottom_radius)?,
                    self.value(top_radius)?,
                    self.value(height)?,
                    k::RoundOptions {
                        at: plane.origin(),
                        axis: plane.normal(),
                        ..Default::default()
                    },
                )
                .map_err(bad)
            }
            PlannedShape::Sphere { center, radius } => k::sphere(
                self.value(radius)?,
                k::RingOptions {
                    at: self.point(center)?,
                    ..Default::default()
                },
            )
            .map_err(bad),
            PlannedShape::Torus {
                on,
                major_radius,
                minor_radius,
            } => {
                let plane = self.plane(on)?;
                k::torus(
                    self.value(major_radius)?,
                    self.value(minor_radius)?,
                    k::RingOptions {
                        at: plane.origin(),
                        axis: plane.normal(),
                        tolerance,
                    },
                )
                .map_err(bad)
            }
            PlannedShape::Revolve {
                on,
                sketch,
                axis_origin: [x, y],
                axis_dir: [dx, dy],
                angle,
            } => {
                let sheet = self.sheet(on, sketch, states)?;
                let plane = sheet.plane();
                let axis = Axis {
                    through: plane.to_world(v2(self.value(x)?, self.value(y)?)),
                    direction: Direction::new(
                        plane.x().vector() * self.value(dx)?
                            + plane.y().vector() * self.value(dy)?,
                    )
                    .map_err(&bad)?,
                };
                sheet
                    .revolve(axis, self.value(angle)?, tolerance)
                    .map_err(bad)
            }
            PlannedShape::Loft { sections } => {
                let sheets = sections
                    .iter()
                    .map(|s| self.sheet(&s.on, &s.sketch, states))
                    .collect::<Result<Vec<_>, _>>()?;
                let (first, others) = sheets
                    .split_first()
                    .ok_or_else(|| self.failure("empty loft"))?;
                first
                    .loft(others, &Default::default())
                    .map_err(|e| self.failure(e))
            }
            PlannedShape::Pipe { path, radius } => {
                let wire = self.wire(path)?;
                let disk = k::Loop::circle(self.value(radius)?)
                    .and_then(k::Profile::new)
                    .map_err(bad)?;
                k::sweep(&disk, &wire, &Default::default()).map_err(|e| self.failure(e))
            }
            PlannedShape::Hull(tools) => {
                let mut solids = Vec::with_capacity(tools.len());
                for tool in tools {
                    solids.push(match tool {
                        Operand::Prism { on, sketch, height } => {
                            let prism = first_pad(self.step, on, sketch, height, self.parameters)?;
                            states.extend(prism.sketches);
                            prism.solid
                        }
                        Operand::Shape(s) => Arc::new(self.solid(s, states)?),
                        Operand::Mechanical(m) => Arc::new(m.solid(self.step, self.parameters)?),
                        Operand::Construction(body) => {
                            let built = body.built(body.name.as_str(), self.parameters)?;
                            states.extend(built.sketches);
                            built.solid
                        }
                    });
                }
                Solid::hull_of(solids.iter().map(Arc::as_ref)).map_err(|e| self.failure(e))
            }
        }
    }

    fn apply(&self, op: &PlannedShapeOp, stock: &mut Growing) -> Result<Solid, RebuildError> {
        let tolerance = Tolerance::STANDARD;
        let bad = self.step.shape();
        let before = &stock.solid;
        let made = match op {
            PlannedShapeOp::Advanced(a) => return self.advanced_op(a, stock),
            PlannedShapeOp::Mirror(on) => {
                return before.moved(Affine::mirror(self.plane(on)?)).map_err(bad);
            }
            PlannedShapeOp::Resize {
                scale: [x, y, z],
                about,
            } => {
                let center = about
                    .as_ref()
                    .map(|p| self.point(p))
                    .transpose()?
                    .unwrap_or(k::ORIGIN);
                return before
                    .moved(Affine::scale(
                        self.value(x)?,
                        self.value(y)?,
                        self.value(z)?,
                        center,
                    ))
                    .map_err(bad);
            }
            PlannedShapeOp::Shell {
                thickness,
                open_faces,
            } => {
                let mut triangles = Vec::new();
                for face in open_faces {
                    let chosen = before.choose_named(face).map_err(self.step.lost())?;
                    triangles.extend_from_slice(chosen.triangles_on(before).map_err(&bad)?);
                }
                let open = before.choose_faces(&triangles).map_err(bad)?;
                before.shell(&open, self.value(thickness)?, tolerance)
            }
            PlannedShapeOp::Hollow { wall } => before.hollow(self.value(wall)?, tolerance),
            PlannedShapeOp::Offset { distance } => before.offset(self.value(distance)?, tolerance),
        }
        .map_err(|why| self.failure(why))?;
        made.named(self.step.name.as_str())
            .map_err(self.step.lost())
    }
}

impl PlannedShape {
    pub(super) fn build(
        &self,
        step: &Step<'_>,
        parameters: &Parameters,
    ) -> Result<Growing, RebuildError> {
        let mut sketches = Vec::new();
        let made = Build { step, parameters }.solid(self, &mut sketches)?;
        let solid = Arc::new(made.named(step.name.as_str()).map_err(step.lost())?);
        Ok(Growing {
            history: History::fixed(solid.clone(), FixedReason::Step("solid shape")),
            solid,
            sketches,
            tools: Default::default(),
        })
    }
}

impl PlannedShapeOp {
    pub(super) fn apply(
        &self,
        step: &Step<'_>,
        parameters: &Parameters,
        stock: &mut Growing,
    ) -> Result<(), RebuildError> {
        let solid = Build { step, parameters }.apply(self, stock)?;
        stock.solid = Arc::new(solid);
        stock.history = History::fixed(stock.solid.clone(), FixedReason::Step("solid operation"));
        Ok(())
    }
}

impl Work {
    /// Construct a shape operation. The shared transform arm keeps exhaustive
    /// extrusion adapters compatible. The project stores a distinct shape_op.
    #[allow(non_snake_case)]
    pub fn ShapeOp(op: PlannedShapeOp) -> Self {
        Self::Move(PlannedTransform::ShapeOp(Box::new(op)))
    }

    /// Borrow the solid operation, if any.
    pub fn shape_op(&self) -> Option<&PlannedShapeOp> {
        match self {
            Self::Move(PlannedTransform::ShapeOp(op)) => Some(op),
            _ => None,
        }
    }
}

impl PlannedTransform {
    pub(super) fn check_rigid(&self, name: &Key) -> Result<(), ModelError> {
        match self {
            Self::ShapeOp(_) => Err(ModelError::InvalidShape {
                feature: name.clone(),
                why: "shape operations cannot be used as rigid motions",
            }),
            Self::Compose(parts) => parts.iter().try_for_each(|p| p.check_rigid(name)),
            _ => Ok(()),
        }
    }
}
