//! Recover the missing carrier on an elliptical extrusion or ruled loft.
//! The kernel's two rims retain their axis extrema, but the wall may have
//! only chord samples. Never infer a conic from an arbitrary mesh.
use feruscad_files::parametric::{
    FirstWork, PlannedAdvancedShape, PlannedBody, PlannedLoop, PlannedPath3D, PlannedProfile2d,
    PlannedShape, PlannedShapeOp, PlannedSketch, PlannedTransform, Work,
};
use feruscad_kernel::{
    Bounds, Direction, EdgeCurve, EdgeSpline, EdgeUse, Solid, Surface, SurfaceSpline, Tolerance,
    TrimmedBody, TrimmedEdge, TrimmedFace, TrimmedSurface, v3,
};
use std::{f64::consts::FRAC_1_SQRT_2, sync::Arc};

fn elliptical(sketch: &PlannedSketch) -> bool {
    sketch.holes().is_empty()
        && matches!(sketch.outline(), PlannedLoop::Profile2d(p) if matches!(**p, PlannedProfile2d::Ellipse { .. }))
}

fn pair(a: &PlannedSketch, b: &PlannedSketch) -> bool {
    let circle = |s: &PlannedSketch| {
        s.holes().is_empty() && matches!(s.outline(), PlannedLoop::Circle { .. })
    };
    (elliptical(a) && (elliptical(b) || circle(b))) || (circle(a) && elliptical(b))
}

pub(crate) fn boundary(plan: &PlannedBody, source: &Arc<Solid>) -> Arc<Solid> {
    let eligible = match &plan.first.work {
        FirstWork::Pad { sketch, .. } => elliptical(sketch),
        FirstWork::Shape(PlannedShape::Advanced(shape)) => match &**shape {
            PlannedAdvancedShape::Sweep {
                sketch,
                path: PlannedPath3D::Polyline(points),
                ..
            } => points.len() == 2 && elliptical(sketch),
            PlannedAdvancedShape::SweepBetween {
                stops,
                path: PlannedPath3D::Polyline(points),
                straight: true,
                ..
            } => points.len() == 2 && stops.len() == 2 && pair(&stops[0].1, &stops[1].1),
            _ => false,
        },
        FirstWork::Shape(PlannedShape::Loft { sections }) => {
            sections.len() == 2 && pair(&sections[0].sketch, &sections[1].sketch)
        }
        _ => false,
    };
    let preserves_sections = |work: &Work| match work {
        Work::Move(PlannedTransform::ShapeOp(op)) => matches!(
            **op,
            PlannedShapeOp::Resize { .. } | PlannedShapeOp::Mirror(_)
        ),
        _ => false,
    };
    if eligible
        && plan.then.iter().all(|step| preserves_sections(&step.work))
        && let Some(solid) = recover(source)
    {
        return Arc::new(solid);
    }
    source.clone()
}

fn recover(source: &Solid) -> Option<Solid> {
    let bounds = source.bounds();
    let mut rims = [Bounds::NONE; 2];
    for &p in source.points().iter() {
        let i = if (p.z - bounds.low.z).abs() < 1e-7 {
            0
        } else if (p.z - bounds.high.z).abs() < 1e-7 {
            1
        } else {
            continue;
        };
        rims[i] = rims[i].join(Bounds { low: p, high: p });
    }
    // Five distinct points determine a conic. Require them on each rim
    // at numerical precision, independently of the chord check below.
    let mut exact = [0; 2];
    // Only axis-aligned sections, with matching generators. Loft sampling
    // may insert points on a chord between two original section vertices.
    for &p in source.points().iter() {
        let t = (p.z - bounds.low.z) / bounds.size().z;
        let rim = Bounds {
            low: rims[0].low * (1. - t) + rims[1].low * t,
            high: rims[0].high * (1. - t) + rims[1].high * t,
        };
        let d = p - rim.center();
        let r = rim.size() * 0.5;
        let norm = feruscad_kernel::v2(d.x / r.x, d.y / r.y).len();
        if (norm - 1.).abs() < 1e-9 {
            for (i, rim) in rims.iter().enumerate() {
                if (p.z - rim.center().z).abs() < 1e-7 {
                    exact[i] += 1;
                }
            }
        }
        if !norm.is_finite() || norm <= 0. || (1. - 1. / norm).abs() * d.len() > 0.01 {
            return None;
        }
    }
    if exact.into_iter().any(|n| n < 5) {
        return None;
    }
    let solid = ruled(rims)?.to_solid(Tolerance::STANDARD).ok()?;
    let saved = solid.bounds();
    (source.euler() == solid.euler()
        && (solid.volume() - source.volume()).abs() <= 0.02 * source.area()
        && saved.low.distance_to(bounds.low) < 0.02
        && saved.high.distance_to(bounds.high) < 0.02)
        .then_some(solid)
}

fn ruled(rims: [Bounds; 2]) -> Option<TrimmedBody> {
    const KNOTS: [f64; 6] = [0., 0., 0., 1., 1., 1.];
    const W: f64 = FRAC_1_SQRT_2;
    let mut body = TrimmedBody::default();
    let axes = rims.map(|r| {
        let x = v3(r.size().x / 2., 0., 0.);
        let y = v3(0., r.size().y / 2., 0.);
        [x, y, -x, -y]
    });
    let corners = [0, 1].map(|end| axes[end].map(|v| body.corners.push(rims[end].center() + v)));
    let mut edge = |from, to, curve| EdgeUse {
        edge: body.edges.push(TrimmedEdge {
            from,
            to,
            curve,
            reversed: false,
        }),
        forward: true,
    };
    let sides = [0, 1, 2, 3].map(|i| edge(corners[0][i], corners[1][i], EdgeCurve::Line));
    let mut caps = [vec![], vec![]];
    for i in 0..4 {
        let j = (i + 1) % 4;
        // A rational quadratic with the middle control at the tangent
        // intersection traces one exact quarter of the ellipse.
        let rows = [0, 1].map(|end| {
            let c = rims[end].center();
            let [a, b] = [axes[end][i], axes[end][j]];
            vec![c + a, c + a + b, c + b]
        });
        for end in 0..2 {
            let arc = EdgeSpline::weighted(2, rows[end].clone(), &KNOTS, &[1., W, 1.]).ok()?;
            caps[end].push(edge(
                corners[end][i],
                corners[end][j],
                EdgeCurve::Spline(arc),
            ));
        }
        let spline = SurfaceSpline::weighted(
            [1, 2],
            &rows,
            &[0., 0., 1., 1.],
            &KNOTS,
            &[1., W, 1., 1., W, 1.],
        )
        .ok()?;
        body.faces.push(TrimmedFace {
            surface: TrimmedSurface::Spline {
                spline,
                outward: false,
            },
            outlines: vec![vec![
                caps[0][i],
                sides[j],
                caps[1][i].turned(),
                sides[i].turned(),
            ]],
            is_open_side: false,
        });
    }
    let [bottom, top] = caps;
    let bottom = bottom.into_iter().rev().map(EdgeUse::turned).collect();
    for (end, outline) in [bottom, top].into_iter().enumerate() {
        let outward = if end == 0 {
            Direction::Z.reversed()
        } else {
            Direction::Z
        };
        body.faces.push(TrimmedFace {
            surface: TrimmedSurface::Plain(Surface::Flat {
                through: rims[end].center(),
                outward,
            }),
            outlines: vec![outline],
            is_open_side: false,
        });
    }
    Some(body)
}
