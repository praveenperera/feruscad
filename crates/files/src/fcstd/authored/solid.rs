//! Standalone Part features and their source sketches.
use super::{Bindings, Profile, Reason, bind, bind_plane, expression, sketch};
use crate::fcstd::object::{Id, Kind, Objects};
use crate::history::{Origin, PrimitiveKind};
use crate::parametric::{
    Formula, Parameters, PlannedAdvancedShape, PlannedDirection, PlannedLoop, PlannedMechanical,
    PlannedPlane, PlannedShape, PlannedSketch, RebuiltBody, SketchState,
};
use feruscad_kernel::{Affine2, Direction, Loop, Placement, RectanglePosition, V3, v2, v3};

pub(super) fn mechanical(m: &PlannedMechanical) -> Reason {
    match m {
        PlannedMechanical::ThreadedRod { .. } | PlannedMechanical::ThreadCutter { .. } => {
            "mechanical thread fixed because thread form and pitch cannot be bound"
        }
        PlannedMechanical::ExternalGear { .. } | PlannedMechanical::InternalGear { .. } => {
            "mechanical gear fixed because tooth generation cannot be bound"
        }
        PlannedMechanical::Spring { .. } => {
            "mechanical spring fixed because coil and end geometry cannot be bound"
        }
    }
}

fn value(p: &Parameters, f: &Formula) -> Result<f64, Reason> {
    p.value_of(f)
        .map(|v| v.value)
        .map_err(|_| "invalid feature dimension")
}

pub(super) enum Native {
    Primitive(PrimitiveKind, Placement, Bindings),
    Revolution {
        profile: Profile,
        through: V3,
        along: V3,
        degrees: f64,
        bindings: Bindings,
    },
    Loft(Vec<Profile>),
}

impl Profile {
    pub(super) fn emit(&self, objects: &mut Objects) -> Id {
        let id = objects.add_placed(
            Kind::Sketch {
                drawn: self.sketch.clone(),
                rides: None,
            },
            self.place,
        );
        objects.bind(id, self.bindings.clone());
        id
    }
}

impl Native {
    pub(super) fn emit(&self, objects: &mut Objects) -> Id {
        let (kind, place, bindings) = match self {
            Self::Primitive(kind, place, bindings) => {
                (Kind::Primitive(*kind), *place, bindings.clone())
            }
            Self::Revolution {
                profile,
                through,
                along,
                degrees,
                bindings,
            } => {
                let sketch = profile.emit(objects);
                (
                    Kind::Turned {
                        sketch,
                        through: *through,
                        along: *along,
                        degrees: *degrees,
                    },
                    Placement::STILL,
                    bindings.clone(),
                )
            }
            Self::Loft(profiles) => (
                Kind::Loft(profiles.iter().map(|p| p.emit(objects)).collect()),
                Placement::STILL,
                vec![],
            ),
        };
        let id = objects.add_placed(kind, place);
        objects.bind(id, bindings);
        id
    }
}

// Free shapes retain solved points, but unlike prisms have no drawing in numeric history.
fn section(
    on: &PlannedPlane,
    plan: &PlannedSketch,
    state: &SketchState,
    p: &Parameters,
) -> Result<Profile, Reason> {
    let bad = "loft or revolution profile cannot be mapped to one Sketcher wire";
    if !plan.holes().is_empty() {
        return Err(bad);
    }
    let point = |key| {
        state
            .places
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| *v)
            .ok_or(bad)
    };
    let outline = match plan.outline() {
        PlannedLoop::Circle { center, radius } => {
            let c = point(center)?;
            Loop::circle(value(p, radius)?).and_then(|l| l.moved(Affine2::shift(c.x, c.y)))
        }
        PlannedLoop::Polygon(keys) | PlannedLoop::UnorientedPolygon(keys) => {
            Loop::polygon(&keys.iter().map(point).collect::<Result<Vec<_>, _>>()?)
        }
        PlannedLoop::RoundedRectangle {
            center,
            width,
            height,
            radius,
        } => Loop::rounded_rectangle(
            value(p, width)?,
            value(p, height)?,
            value(p, radius)?,
            RectanglePosition::Center(point(center)?),
        ),
        PlannedLoop::Profile2d(profile) => Ok(sketch::wire(profile, p).ok_or(bad)?),
    }
    .map_err(|_| bad)?;
    let drawing = feruscad_kernel::Profile::new(outline)
        .map_err(|_| bad)?
        .into();
    let (sketch, mut bindings) =
        sketch::translate(plan, state, &drawing, Origin::Authored, p).ok_or(bad)?;
    bind_plane(on, state.plane, &mut bindings)?;
    Ok(Profile {
        place: Placement::onto(state.plane),
        sketch,
        bindings,
    })
}

pub(super) fn shape(
    shape: &PlannedShape,
    body: &RebuiltBody,
    p: &Parameters,
) -> Result<Native, Reason> {
    let mut bindings = vec![];
    let v = |f| value(p, f);
    let plane = |on: &PlannedPlane, bindings: &mut Bindings| {
        let resolved = on.resolve(p).map_err(|_| "invalid primitive plane")?;
        bind_plane(on, resolved, bindings)?;
        Ok::<_, Reason>(Placement::onto(resolved))
    };
    let (kind, place) = match shape {
        PlannedShape::Cone {
            on,
            bottom_radius,
            top_radius,
            height,
        } => {
            if v(bottom_radius)? == v(top_radius)? {
                return Err("equal-radius cone fixed because FreeCAD requires unequal radii");
            }
            bind(&mut bindings, "Radius1".into(), bottom_radius)?;
            bind(&mut bindings, "Radius2".into(), top_radius)?;
            bind(&mut bindings, "Height".into(), height)?;
            (
                PrimitiveKind::Cone {
                    bottom: v(bottom_radius)?,
                    top: v(top_radius)?,
                    height: v(height)?,
                },
                plane(on, &mut bindings)?,
            )
        }
        PlannedShape::Sphere { center, radius } => {
            for (axis, f) in ["x", "y", "z"].into_iter().zip(center) {
                bind(&mut bindings, format!("Placement.Base.{axis}"), f)?;
            }
            bind(&mut bindings, "Radius".into(), radius)?;
            let [x, y, z] = center;
            (
                PrimitiveKind::Ball { radius: v(radius)? },
                Placement::shift(v3(v(x)?, v(y)?, v(z)?)).map_err(|_| "invalid sphere center")?,
            )
        }
        PlannedShape::Torus {
            on,
            major_radius,
            minor_radius,
        } => {
            bind(&mut bindings, "Radius1".into(), major_radius)?;
            bind(&mut bindings, "Radius2".into(), minor_radius)?;
            (
                PrimitiveKind::Ring {
                    ring: v(major_radius)?,
                    tube: v(minor_radius)?,
                },
                plane(on, &mut bindings)?,
            )
        }
        PlannedShape::Revolve {
            on,
            sketch,
            axis_origin,
            axis_dir,
            angle,
        } => {
            let state = body.sketches.first().ok_or("missing revolution sketch")?;
            let profile = section(on, sketch, state, p)?;
            let plane = state.plane;
            let [x, y] = axis_origin;
            let [dx, dy] = axis_dir;
            let through = plane.to_world(v2(v(x)?, v(y)?));
            let u = plane.x().vector();
            let w = plane.y().vector();
            let along = Direction::new(u * v(dx)? + w * v(dy)?)
                .map_err(|_| "invalid revolution axis")?
                .vector();
            // Part::Revolution uses world vectors and a unitless angle in degrees.
            let n = plane.normal().vector();
            for (i, (axis, a, b, c)) in [
                ("x", u.x, w.x, n.x),
                ("y", u.y, w.y, n.y),
                ("z", u.z, w.z, n.z),
            ]
            .into_iter()
            .enumerate()
            {
                let origin = match on {
                    PlannedPlane::Canonical { offset, .. } => {
                        offset
                            .as_deref()
                            .cloned()
                            .unwrap_or_else(|| Formula::mm(0.))
                            * c
                    }
                    PlannedPlane::Facing(f) => f.origin[i].clone(),
                    PlannedPlane::Axial { .. } => {
                        return Err("axial revolution plane cannot be bound");
                    }
                };
                let base = origin + x.clone() * a + y.clone() * b;
                if !base.is_fixed() {
                    bindings.push((
                        format!("Base.{axis}"),
                        expression(base.view(), "Parameters.")?,
                    ));
                }
                if !dx.is_fixed() || !dy.is_fixed() {
                    bindings.push((
                        format!("Axis.{axis}"),
                        expression((dx.clone() * a + dy.clone() * b).view(), "Parameters.")?,
                    ));
                }
            }
            if !angle.is_fixed() {
                bindings.push(("Angle".into(), expression(angle.view(), "Parameters.")?));
            }
            return Ok(Native::Revolution {
                profile,
                through,
                along,
                degrees: v(angle)?,
                bindings,
            });
        }
        PlannedShape::Loft { sections } => {
            let profiles = sections
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    section(
                        &s.on,
                        &s.sketch,
                        body.sketches.get(i).ok_or("missing loft section")?,
                        p,
                    )
                })
                .collect::<Result<_, _>>()?;
            return Ok(Native::Loft(profiles));
        }
        PlannedShape::Pipe { .. } => {
            return Err("pipe fixed because sweep path and transition rules cannot be bound");
        }
        PlannedShape::Hull(_) => {
            return Err("convex hull fixed because FreeCAD has no equivalent Part feature");
        }
        PlannedShape::Advanced(adv) => {
            return Err(match adv.as_ref() {
                PlannedAdvancedShape::Sweep { .. } => {
                    "sweep fixed because sweep path and orientation cannot be bound"
                }
                PlannedAdvancedShape::SweepBetween { .. } => {
                    "section sweep fixed because multi-profile paths cannot be bound"
                }
                PlannedAdvancedShape::BeveledExtrude { .. } => {
                    "beveled extrusion fixed because end bevels cannot be bound"
                }
                PlannedAdvancedShape::ThreadRidge { .. } => {
                    "thread ridge fixed because helical tooth geometry cannot be bound"
                }
            });
        }
    };
    Ok(Native::Primitive(kind, place, bindings))
}

pub(super) struct Mirror {
    base: V3,
    normal: V3,
    bindings: Bindings,
}
impl Mirror {
    pub(super) fn emit(&self, source: Id, objects: &mut Objects) -> Id {
        let id = objects.add_hidden(Kind::Mirror {
            source,
            base: self.base,
            normal: self.normal,
        });
        objects.bind(id, self.bindings.clone());
        id
    }
}
pub(super) fn mirror(on: &PlannedPlane, p: &Parameters) -> Result<Mirror, Reason> {
    let plane = on.resolve(p).map_err(|_| "mirror plane unavailable")?;
    let mut bindings = vec![];
    let normal = plane.normal().vector();
    match on {
        PlannedPlane::Facing(f) => {
            for (axis, coord) in ["x", "y", "z"].into_iter().zip(&f.origin) {
                if !coord.is_fixed() {
                    bindings.push((
                        format!("Base.{axis}"),
                        expression(coord.view(), "Parameters.")?,
                    ));
                }
            }
            if let PlannedDirection::Vector(coords) = &f.normal
                && !f.normal.is_fixed()
            {
                for (axis, coord) in ["x", "y", "z"].into_iter().zip(coords) {
                    bindings.push((
                        format!("Normal.{axis}"),
                        expression(coord.view(), "Parameters.")?,
                    ));
                }
            }
        }
        PlannedPlane::Canonical { offset, .. } => {
            if let Some(distance) = offset
                && !distance.is_fixed()
            {
                for (axis, n) in [("x", normal.x), ("y", normal.y), ("z", normal.z)] {
                    if n != 0. {
                        bindings.push((
                            format!("Base.{axis}"),
                            expression((distance.as_ref().clone() * n).view(), "Parameters.")?,
                        ));
                    }
                }
            }
        }
        PlannedPlane::Axial { .. } => {
            return Err("mirror fixed because the axial plane cannot be bound");
        }
    }
    Ok(Mirror {
        base: plane.origin(),
        normal,
        bindings,
    })
}
