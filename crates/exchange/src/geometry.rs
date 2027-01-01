//! Keep shared corners and edges while converting the current boundary representation

use cadmpeg_core::decode::DecodePolicy;
use cadmpeg_ir::{
    DecodeOptions,
    document::Topology,
    geometry::{
        CurveGeometry, SolvedCurveGeometry as Curve, SolvedSurfaceGeometry as Face, SurfaceGeometry,
    },
    ids::{BodyId, VertexId},
    index::{ModelIndex, StandardIndex},
    topology::Sense,
    units::{FinitePoint3, OrthonormalFrame3, UnitVector3},
};
use eyre::{OptionExt, Result, bail, ensure};
use feruscad_kernel::{Affine, Placement};
use feruscad_kernel::{
    Axis, Direction, EdgeCurve, EdgeSpline, EdgeUse, Surface, SurfaceSpline, TrimmedBody,
    TrimmedEdge, TrimmedFace, TrimmedSurface, V3, v3,
};
use std::collections::HashMap;

pub(super) fn decode_options() -> DecodeOptions {
    let mut policy = DecodePolicy::service();
    policy.limits.max_retained_bytes = 64 << 20;
    policy.limits.max_entities = 200_000;
    policy.limits.max_recursion_depth = 64;
    DecodeOptions {
        policy,
        ..DecodeOptions::default()
    }
}

fn point(p: FinitePoint3) -> V3 {
    let p = p.get();
    v3(p.x, p.y, p.z)
}

fn vector(d: &UnitVector3) -> V3 {
    let d = d.as_raw();
    v3(d.x, d.y, d.z)
}

fn axis(origin: FinitePoint3, frame: &OrthonormalFrame3) -> Result<Axis> {
    Ok(Axis {
        through: point(origin),
        direction: Direction::new(vector(frame.axis()))?,
    })
}

fn trimmed(surface: &SurfaceGeometry, hollow: bool) -> Result<TrimmedSurface> {
    let solved = match surface {
        SurfaceGeometry::Solved(s) => s,
        _ => surface
            .solved_cache()
            .ok_or_eyre("Missing solved surface")?,
    };
    Ok(TrimmedSurface::Plain(match solved {
        Face::Plane(s) => Surface::Flat {
            through: point(s.origin()),
            outward: Direction::new(vector(s.frame().axis()) * if hollow { -1. } else { 1. })?,
        },
        Face::Cylinder(s) => Surface::Cylinder {
            axis: axis(s.origin(), s.frame())?,
            radius: s.radius().get(),
            hollow,
        },
        Face::Cone(s) => {
            ensure!(s.ratio().get() == 1., "Elliptical cone");
            let mut a = axis(s.origin(), s.frame())?;
            let angle = s.half_angle().get();
            ensure!(angle != 0., "Zero cone angle");
            a.through =
                a.through - a.direction.vector() * (s.radius().get() / feruscad_trig::tan(angle));
            a.direction = Direction::new(a.direction.vector() * angle.signum())?;
            Surface::Cone {
                axis: a,
                degrees: angle.abs().to_degrees(),
                hollow,
            }
        }
        Face::Sphere(s) => Surface::Sphere {
            center: point(s.center()),
            radius: s.radius().get().abs(),
            hollow: hollow ^ (s.radius().get() < 0.),
        },
        Face::Torus(s) => Surface::Torus {
            axis: axis(s.center(), s.frame())?,
            ring_radius: s.major_radius().get(),
            // the decoder already folds the tube radius sign into face sense
            tube_radius: s.minor_radius().get().abs(),
            hollow: hollow ^ s.parameter_frame_reversed(),
        },
        Face::Nurbs(s) => {
            ensure!(
                !s.u_periodic() && !s.v_periodic(),
                "Periodic spline surface"
            );
            let rows: Vec<Vec<_>> = s
                .pole_grid()
                .points()
                .into_iter()
                .map(|row| row.into_iter().map(point).collect())
                .collect();
            let weights = s
                .pole_grid()
                .weights()
                .map(|w| w.concat())
                .unwrap_or_else(|| vec![1.; s.u_count() * s.v_count()]);
            return Ok(TrimmedSurface::Spline {
                spline: SurfaceSpline::weighted(
                    [s.u_degree() as usize, s.v_degree() as usize],
                    &rows,
                    s.u_knots().as_slice(),
                    s.v_knots().as_slice(),
                    &weights,
                )?,
                outward: hollow == s.normal_reversed(),
            });
        }
        _ => bail!("Unsupported surface"),
    }))
}

fn ellipse(center: FinitePoint3, frame: &OrthonormalFrame3, major: f64, minor: f64) -> EdgeCurve {
    let x = vector(frame.reference());
    EdgeCurve::Ellipse {
        center: point(center),
        x: x * major,
        y: vector(frame.axis()).cross(x) * minor,
    }
}

fn curve(c: &Curve) -> Result<EdgeCurve> {
    Ok(match c {
        Curve::Line(_) => EdgeCurve::Line,
        Curve::Ellipse(e) => ellipse(
            e.center(),
            e.frame(),
            e.major_radius().get(),
            e.minor_radius().get(),
        ),
        Curve::Circle(e) => ellipse(e.center(), e.frame(), e.radius().get(), e.radius().get()),
        Curve::Nurbs(s) => {
            let (controls, weights): (Vec<_>, Vec<_>) = s
                .weighted_poles()
                .map(|(p, w)| (v3(p.x, p.y, p.z), w))
                .unzip();
            let spline = EdgeSpline::weighted(
                s.degree() as usize,
                controls,
                s.knots().as_slice(),
                &weights,
            )?;
            // the kernel can cross the seam when the supplied poles
            // and knots describe a complete closed period
            if s.periodic() {
                let (start, end) = spline.domain();
                ensure!(
                    spline.evaluate(start).distance_to(spline.evaluate(end)) < 1e-6,
                    "periodic spline without a complete closed period"
                );
            }
            EdgeCurve::Spline(spline)
        }
        _ => bail!("Unsupported edge"),
    })
}

pub(super) fn build(
    g: &Topology,
    index: &ModelIndex<'_>,
    body: &BodyId,
    tolerance: feruscad_kernel::Tolerance,
) -> Result<crate::ExactBody> {
    let mut b = TrimmedBody::default();
    let mut corners = HashMap::new();
    let mut edges = HashMap::new();
    let mut regions = g.regions.iter().filter(|r| r.body == *body);
    let region = regions.next().ok_or_eyre("Missing solid region")?;
    ensure!(
        regions.next().is_none() && region.unstated.is_none(),
        "multiple or incomplete regions"
    );
    // A hollow solid has an outer shell and one or more cavity shells.
    // Keep their orientations together in the same trimmed body.
    let mut shells = HashMap::new();
    for owner in region.stated_shells() {
        let shell = index
            .shells(owner.as_str(), StandardIndex)
            .ok_or_eyre("Missing shell")?;
        ensure!(
            region.id == shell.region && shell.unstated.is_none() && shell.members.is_empty(),
            "incomplete shell or unsupported shell members"
        );
        ensure!(shells.insert(owner, false).is_none(), "duplicate shell");
    }
    ensure!(!shells.is_empty(), "Missing shell");
    let mut tips = HashMap::new();
    let vertex = |id: &VertexId| -> Result<V3> {
        let v = index
            .vertices(id.as_str(), StandardIndex)
            .ok_or_eyre("Missing vertex")?;
        let p = index
            .points(v.point.as_str(), StandardIndex)
            .ok_or_eyre("Missing point")?;
        Ok(point(p.position()))
    };
    for face in &g.faces {
        let Some(seen) = shells.get_mut(&face.shell) else {
            continue;
        };
        *seen = true;
        let carrier = index
            .surfaces(face.surface.as_str(), StandardIndex)
            .ok_or_eyre("Missing surface")?;
        let surface = trimmed(&carrier.geometry, face.sense == Sense::Reversed)?;
        let mut is_whole_ring = false;
        let mut pole = |id: &VertexId| -> Result<()> {
            let at = vertex(id)?;
            match &surface {
                TrimmedSurface::Plain(Surface::Cone { .. }) => {
                    ensure!(
                        tips.insert(b.faces.len(), at).is_none(),
                        "duplicate cone point loop"
                    );
                }
                // the kernel recovers these poles from the surface
                TrimmedSurface::Plain(Surface::Sphere { center, radius, .. }) => {
                    ensure!(
                        (at.distance_to(*center) - radius).abs() < 1e-6,
                        "invalid sphere pole"
                    );
                }
                TrimmedSurface::Plain(Surface::Torus {
                    axis,
                    ring_radius,
                    tube_radius,
                    ..
                }) => {
                    ensure!(ring_radius > tube_radius, "ring without a hole");
                    let along = (at - axis.through).dot(axis.direction.vector());
                    let across = (at - axis.through - axis.direction.vector() * along).len();
                    ensure!(
                        (v3(across - ring_radius, along, 0.).len() - tube_radius).abs() < 1e-6,
                        "invalid ring point"
                    );
                    is_whole_ring = true;
                }
                TrimmedSurface::Spline { .. } => {}
                _ => bail!("point loop on unsupported surface"),
            }
            Ok(())
        };
        let mut outlines = Vec::new();
        for id in face
            .loops
            .boundary()
            .ok_or_eyre("Incomplete face boundary")?
            .iter()
        {
            let boundary = index
                .loops(id.as_str(), StandardIndex)
                .ok_or_eyre("Missing loop")?;
            if let Some((id, _)) = boundary.singular_vertex() {
                pole(id)?;
                continue;
            }
            let mut ring = Vec::new();
            for id in boundary.coedges() {
                let co = index
                    .coedges(id.as_str(), StandardIndex)
                    .ok_or_eyre("Missing coedge")?;
                let e = index
                    .edges(co.edge.as_str(), StandardIndex)
                    .ok_or_eyre("Missing edge")?;
                let edge = if let Some(&key) = edges.get(&e.id) {
                    key
                } else {
                    let ends = e.ends.as_ref().ok_or_eyre("Missing edge ends")?;
                    let id = e.curve().ok_or_eyre("Missing carrier")?;
                    let c = index
                        .curves(id.as_str(), StandardIndex)
                        .ok_or_eyre("Missing curve")?;
                    let solved = match &c.geometry {
                        CurveGeometry::Solved(s) => s,
                        other => other.solved_cache().ok_or_eyre("Missing solved curve")?,
                    };
                    if matches!(solved, Curve::Degenerate(_)) {
                        ensure!(
                            ends.start == ends.end,
                            "Degenerate edge between distinct corners"
                        );
                        ensure!(boundary.coedges().len() == 1, "invalid point loop");
                        pole(&ends.start)?;
                        continue;
                    }
                    let mut corner = |id: &VertexId| -> Result<_> {
                        if let Some(&corner) = corners.get(id) {
                            return Ok(corner);
                        }
                        let corner = b.corners.push(vertex(id)?);
                        corners.insert(id.clone(), corner);
                        Ok(corner)
                    };
                    let key = b.edges.push(TrimmedEdge {
                        from: corner(&ends.start)?,
                        to: corner(&ends.end)?,
                        curve: curve(solved)?,
                        // the carrier follows the ordered endpoints. The coedge
                        // below selects its traversal even without an interval
                        reversed: false,
                    });
                    edges.insert(&e.id, key);
                    key
                };
                ring.push(EdgeUse {
                    edge,
                    forward: co.sense == Sense::Forward,
                });
            }
            if !ring.is_empty() {
                outlines.push(ring)
            }
        }
        ensure!(
            !is_whole_ring || outlines.is_empty(),
            "ring with both edges and a point loop"
        );
        // STEP can delimit a cone with its base ellipse split into arcs.
        // The missing second loop collapses to the analytic apex
        if let TrimmedSurface::Plain(Surface::Cone { axis, .. }) = &surface
            && let [ring] = outlines.as_slice()
            && let Some(first) = ring.first()
            && let EdgeCurve::Ellipse { center, .. } = b.edges[first.edge].curve
            && ring.iter().all(|arc| {
                matches!(b.edges[arc.edge].curve,
                EdgeCurve::Ellipse { center: other, .. } if center.distance_to(other) < 1e-7)
            })
        {
            tips.entry(b.faces.len()).or_insert(axis.through);
        }
        b.faces.push(TrimmedFace {
            surface,
            outlines,
            is_open_side: false,
        });
    }
    ensure!(shells.values().all(|seen| *seen), "No shell faces");
    crate::ExactBody::with_point_loops(b, tips, tolerance)
}

pub(super) fn placement(a: [[f64; 4]; 3]) -> Result<Placement> {
    let col = |i: usize| v3(a[0][i], a[1][i], a[2][i]);
    Ok(Placement::new(Affine::from_columns(
        col(0),
        col(1),
        col(2),
        col(3),
    )?)?)
}

#[cfg(test)]
mod tests {
    use super::{Face, Surface, SurfaceGeometry, TrimmedSurface, trimmed};
    use cadmpeg_ir::{
        geometry::analytic::{SphereSurface, TorusSurface},
        math::{Point3, Vector3},
    };

    #[test]
    fn inward_carriers_have_positive_kernel_radii() {
        let origin = Point3::new(0., 0., 0.);
        let axis = Vector3::new(0., 0., 1.);
        let reference = Vector3::new(1., 0., 0.);
        let sphere = SphereSurface::try_new(origin, axis, reference, -3.).unwrap();
        let torus = TorusSurface::try_new(origin, axis, reference, 6., -2.).unwrap();
        assert!(matches!(
            trimmed(&SurfaceGeometry::Solved(Face::Sphere(sphere)), false).unwrap(),
            TrimmedSurface::Plain(Surface::Sphere {
                radius: 3.,
                hollow: true,
                ..
            })
        ));
        assert!(matches!(
            trimmed(&SurfaceGeometry::Solved(Face::Torus(torus)), true).unwrap(),
            TrimmedSurface::Plain(Surface::Torus {
                tube_radius: 2.,
                hollow: true,
                ..
            })
        ));
    }
}
