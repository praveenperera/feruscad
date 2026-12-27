//! Output is unverified by a licensed Parasolid kernel
//!
//! From the body that the STEP writer uses to the one that the XT writer takes

use feruscad_kernel::trig::{atan2, cosh, hypot, ln, sinh, tan};
use std::collections::{HashMap, HashSet, hash_map::Entry};
use std::f64::consts::PI;
use std::ptr::from_ref;

use super::{
    Basis, Color, Curve, Draft, DraftEdge, DraftFace, EdgeId, Ends, FaceId, Fault, Instance, Name,
    Part, Refusal, Solid, Spline, Surface, Transform, Unit, Use, VertexId,
};
use crate::{
    IgesWriteError,
    iges::{Body as EdgedBody, Frame as BallFrame},
    step::recover,
};
use feruscad_kernel::{
    Axis, CornerNumber, EdgeCurve, EdgeNumber, EdgeSpline, EdgeUse, Id, Painted, Surface as Shape,
    SurfaceSpline, Tolerance, TrimmedBody, TrimmedEdge, TrimmedSurface, V3,
};
use thiserror::Error;

use super::intent::{Changed, Intent, Kept, Lost};

/// Why a solid has no XT form yet
#[derive(Debug, Error)]
pub enum BridgeError {
    /// No part to transmit or too many records
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// FerusCAD cannot tell its faces
    #[error(transparent)]
    Faces(#[from] IgesWriteError),
    /// The format can do it, but this writer does not write it
    #[error("the writer does not write {0} yet")]
    Later(&'static str),
    /// The faces do not make a closed solid
    #[error(transparent)]
    Fault(#[from] Fault),
}

/// What goes into a file, with the account of what it keeps and what it does not
#[derive(Clone, Debug)]
pub struct Exported {
    /// The part, its groups and its copies
    pub part: Part,
    /// What became of the design
    pub intent: Intent,
}

/// Every separate body, with one account for all
fn bodies(part: &Painted) -> Result<(Vec<Solid>, Intent), BridgeError> {
    let mut all = Intent::default();
    let made = recover::bodies(part)?
        .iter()
        .map(|from| {
            let (solid, own) = solid(from)?;
            all.merge(own);
            Ok::<_, BridgeError>(solid)
        })
        .collect::<Result<Vec<_>, _>>()?;
    all.lose(Lost::FaceNames, part.solid().face_names().len());
    Ok((made, all))
}

/// Millimeters as meters
fn meters(v: V3) -> [f64; 3] {
    // a division rounds once, but a product with 0.001 does twice
    [v.x, v.y, v.z].map(|c| c / 1000.0)
}

fn unit(v: V3) -> Result<Unit, Fault> {
    Unit::of([v.x, v.y, v.z])
}

/// Any direction square to another one
fn square_to(v: V3) -> Result<Unit, Fault> {
    let a = [v.x.abs(), v.y.abs(), v.z.abs()];
    let least = if a[0] <= a[1] && a[0] <= a[2] {
        V3 {
            x: 1.0,
            y: 0.0,
            z: 0.0,
        }
    } else if a[1] <= a[2] {
        V3 {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        }
    } else {
        V3 {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        }
    };
    unit(least - v * (least.dot(v) / v.dot(v)))
}

/// Converts a FerusCAD body with its shell membership and exact trims
pub(crate) fn solid(from: &EdgedBody) -> Result<(Solid, Intent), BridgeError> {
    let body = &from.shape;
    let loops: Vec<Vec<Vec<EdgeUse>>> = body
        .faces
        .iter()
        .map(|f| without_seams(&f.outlines))
        .collect::<Result<_, _>>()?;
    let used: HashSet<EdgeNumber> = loops.iter().flatten().flatten().map(|u| u.edge).collect();
    let mut edges_at: HashMap<CornerNumber, usize> = HashMap::new();
    for (_, e) in body.edges.numbered().filter(|(n, _)| used.contains(n)) {
        for corner in [e.from, e.to] {
            *edges_at.entry(corner).or_default() += 1;
        }
    }
    let mut draft = Draft::default();
    let mut vertex_of: HashMap<CornerNumber, VertexId> = HashMap::new();
    let mut edge_of: HashMap<EdgeNumber, EdgeId> = HashMap::new();
    for (n, e) in body.edges.numbered().filter(|(n, _)| used.contains(n)) {
        // the corner of a circle that no other edge touches is only where FerusCAD starts to count
        let is_ring = e.from == e.to && edges_at[&e.from] == 2;
        let ends = if is_ring {
            Ends::Ring
        } else {
            let [a, b] = [e.from, e.to].map(|c| {
                *vertex_of.entry(c).or_insert_with(|| {
                    draft.vertices.push(meters(body.corners[c]));
                    VertexId(draft.vertices.len() - 1)
                })
            });
            Ends::Between(a, b)
        };
        edge_of.insert(n, EdgeId(draft.edges.len()));
        draft.edges.push(DraftEdge {
            curve: curve(e, |c| body.corners[c])?,
            // a line is made from its corners here, whatever way the edge says
            with_curve: matches!(e.curve, EdgeCurve::Line) || !e.reversed,
            ends,
        });
    }
    for ((number, face), loops) in body.faces.numbered().zip(loops) {
        let mut tips = Vec::new();
        // the format wants a loop with only a corner where a cone comes to its tip
        if let TrimmedSurface::Plain(Shape::Cone { axis, .. }) = face.surface
            && has_tip(body, axis, &face.outlines)?
        {
            draft.vertices.push(meters(axis.through));
            tips.push(VertexId(draft.vertices.len() - 1));
        }
        // the highest corner of a cone, as one at the tip has no radius
        let height = |c: &V3| match face.surface {
            TrimmedSurface::Plain(Shape::Cone { axis, .. }) => {
                (*c - axis.through).dot(axis.direction.vector())
            }
            _ => 0.0,
        };
        let corners = face.outlines.iter().flatten();
        let corner = corners
            .map(|u| body.corners[body.edges[u.edge].from])
            .max_by(|a, b| height(a).total_cmp(&height(b)));
        let (surface, outward) = match &face.surface {
            TrimmedSurface::Plain(shape) => {
                surface(*shape, corner, from.frames.get(&number).copied())?
            }
            TrimmedSurface::Spline { spline, outward } => {
                (Surface::Spline(patch_spline(spline)?), *outward)
            }
        };
        let loops = loops.into_iter().map(|around| {
            let uses = around.into_iter().map(|u| Use {
                edge: edge_of[&u.edge],
                forward: u.forward,
            });
            uses.collect()
        });
        draft.faces.push(DraftFace {
            surface,
            outward,
            loops: loops.collect(),
            tips,
            color: from.colors[number].map(color).transpose()?,
        });
    }
    let mut shells = from
        .shells
        .iter()
        .map(|s| s.iter().map(|f| FaceId(f.row())).collect());
    draft.outside = shells.next().unwrap_or_default();
    draft.hollows = shells.collect();
    let mut intent = Intent::default();
    let has_color = draft.faces.iter().filter(|f| f.color.is_some());
    intent.keep(Kept::FaceColors, has_color.count());
    intent.keep(Kept::Bodies, 1);
    intent.keep(Kept::Faces, draft.faces.len());
    let conics = body.edges.numbered().filter(|(n, e)| {
        let is_conic = matches!(
            e.curve,
            EdgeCurve::Hyperbola { .. } | EdgeCurve::Parabola { .. }
        );
        is_conic && used.contains(n)
    });
    intent.change(Changed::ConicsAsSplines, conics.count());
    let before = [draft.faces.len(), draft.edges.len()];
    let smooth = draft.smoothed()?;
    let [faces, edges] = [smooth.faces.len(), smooth.edges.len()];
    intent.change(Changed::FacesFromCuts, faces - before[0]);
    intent.change(Changed::EdgesFromCuts, edges - before[1]);
    Ok((Solid::new(smooth)?, intent))
}

fn color(c: feruscad_kernel::Color) -> Result<Color, Fault> {
    Color::new([c.red, c.green, c.blue].map(|share| f64::from(share) / 255.0))
}

/// A spline surface in meters
pub(crate) fn patch_spline(s: &SurfaceSpline) -> Result<Spline<2>, Fault> {
    let axes = [
        Basis::new(s.u_degree(), s.u_knots())?,
        Basis::new(s.v_degree(), s.v_knots())?,
    ];
    let points = s.control_rows().into_iter().flatten().copied();
    Spline::new(axes, points.map(meters).collect(), s.weights())
}

/// A spline curve in meters
pub(crate) fn edge_spline(s: &EdgeSpline) -> Result<Spline<1>, Fault> {
    let points = s.controls().iter().copied();
    Spline::new(
        [Basis::new(s.degree(), s.knot_row())?],
        points.map(meters).collect(),
        s.weights(),
    )
}

/// Whether the tip of a cone is inside a face, and not cut off, beside it or on its border
///
/// The outlines of a face with the tip go around the axis once in all, and those of any other cancel
/// each other
fn has_tip(body: &TrimmedBody, axis: Axis, outlines: &[Vec<EdgeUse>]) -> Result<bool, BridgeError> {
    let fine = Tolerance::new(1e-3, 5.0).map_err(|_| BridgeError::Later("this tolerance"))?;
    let z = axis.direction.vector();
    let mut turn = 0.0;
    // the way along a seam and back adds nothing
    for u in outlines.iter().flatten() {
        let edge = &body.edges[u.edge];
        let places = edge
            .places(&body.corners, fine)
            .map_err(|_| BridgeError::Later("an edge that misses its corners"))?;
        let across: Vec<V3> = places.iter().map(|&p| z.cross(p - axis.through)).collect();
        // a tip on the border is a corner like any other
        let is_seam = outlines.iter().flatten().any(|v| *v == u.turned());
        if !is_seam && across.iter().any(|a| a.len() < 1e-6) {
            return Ok(false);
        }
        for pair in across.windows(2) {
            let own = atan2(z.dot(pair[0].cross(pair[1])), pair[0].dot(pair[1]));
            turn += if u.forward { own } else { -own };
        }
    }
    Ok(turn.abs() > PI)
}

/// The outlines of a face without the edges that it runs along and back, which the format does not
/// need. What such a seam joined comes apart into loops of its own
fn without_seams(outlines: &[Vec<EdgeUse>]) -> Result<Vec<Vec<EdgeUse>>, BridgeError> {
    let mut open: Vec<Vec<EdgeUse>> = outlines.to_vec();
    let mut done = Vec::new();
    while let Some(outline) = open.pop() {
        let seam = outline.iter().enumerate().find_map(|(i, u)| {
            let back = outline.iter().skip(i + 1).position(|v| *v == u.turned())?;
            Some((i, i + 1 + back))
        });
        let Some((i, j)) = seam else {
            done.push(outline);
            continue;
        };
        let between = outline[i + 1..j].to_vec();
        let around = [&outline[j + 1..], &outline[..i]].concat();
        // nothing on one side of a seam is a point, as the tip of a cone or the pole of a ball
        open.extend([between, around].into_iter().filter(|o| !o.is_empty()));
    }
    let mut seen = HashSet::new();
    if done.iter().flatten().any(|u| !seen.insert(u.edge)) {
        return Err(BridgeError::Later(
            "a face with a seam between two of its outlines",
        ));
    }
    done.reverse();
    Ok(done)
}

fn curve(e: &TrimmedEdge, at: impl Fn(CornerNumber) -> V3) -> Result<Curve, BridgeError> {
    Ok(match e.curve {
        EdgeCurve::Line => {
            let (from, to) = (at(e.from), at(e.to));
            Curve::Line {
                through: meters(from),
                along: unit(to - from)?,
            }
        }
        EdgeCurve::Ellipse { center, x, y } => {
            let (a, b) = (x.len(), y.len());
            let (centre, normal) = (meters(center), unit(x.cross(y))?);
            if (a - b).abs() <= 1e-9 * a {
                Curve::Circle {
                    centre,
                    normal,
                    x: unit(x)?,
                    radius: a / 1000.0,
                }
            } else {
                // the format wants the longer axis first, and a quarter turn keeps the way around
                let (long, major, minor) = if a > b { (x, a, b) } else { (y, b, a) };
                Curve::Ellipse {
                    centre,
                    normal,
                    x: unit(long)?,
                    major: major / 1000.0,
                    minor: minor / 1000.0,
                }
            }
        }
        EdgeCurve::Hyperbola { .. } | EdgeCurve::Parabola { .. } => {
            let (from, to) = (at(e.from), at(e.to));
            let ends = if e.reversed { [to, from] } else { [from, to] };
            Curve::Spline(conic(&e.curve, ends)?)
        }
        EdgeCurve::Spline(ref s) => Curve::Spline(edge_spline(s)?),
    })
}

/// The exact arc of a hyperbola or a parabola between two of its places, as one rational piece
///
/// Its middle control is where the tangents at both ends meet. With `m` and `d` for the middle and
/// half of the way between two numbers, `cosh(m ± d)` and `sinh(m ± d)` are sums that this control
/// gives with a weight of `cosh d`
fn conic(shape: &EdgeCurve, ends: [V3; 2]) -> Result<Spline<1>, BridgeError> {
    let share = |p: V3, way: V3| p.dot(way) / way.dot(way);
    let (middle, weight) = match *shape {
        EdgeCurve::Hyperbola { center, x, y } => {
            let [a, b] = ends.map(|p| {
                let s = share(p - center, y);
                ln(s.abs() + hypot(s, 1.)).copysign(s)
            });
            let (m, d) = (0.5 * (a + b), 0.5 * (b - a));
            let way = x * cosh(m) + y * sinh(m);
            (center + way * (1.0 / cosh(d)), cosh(d))
        }
        EdgeCurve::Parabola { tip, x, y } => {
            let [a, b] = ends.map(|p| share(p - tip, y));
            (tip + x * (a * b) + y * (0.5 * (a + b)), 1.0)
        }
        _ => return Err(BridgeError::Later("this conic")),
    };
    Ok(Spline::new(
        [Basis::new(2, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0])?],
        [ends[0], middle, ends[1]].map(meters).to_vec(),
        &[1.0, weight, 1.0],
    )?)
}

/// The surface, and whether its own normal leads out of the material. A cone starts at the height of
/// `corner`, where it has a radius, and not at its tip. A ball has its poles where `ball` puts them
fn surface(
    shape: Shape,
    corner: Option<V3>,
    ball: Option<BallFrame>,
) -> Result<(Surface, bool), BridgeError> {
    let turned = |axis: Axis| {
        let way = axis.direction.vector();
        Ok::<_, Fault>((unit(way)?, square_to(way)?))
    };
    Ok(match shape {
        Shape::Flat { through, outward } => {
            let way = outward.vector();
            let plane = Surface::Plane {
                through: meters(through),
                normal: unit(way)?,
                x: square_to(way)?,
            };
            (plane, true)
        }
        Shape::Cylinder {
            axis,
            radius,
            hollow,
        } => {
            let (way, x) = turned(axis)?;
            let round = Surface::Cylinder {
                through: meters(axis.through),
                axis: way,
                x,
                radius: radius / 1000.0,
            };
            (round, !hollow)
        }
        // both start at the tip and widen along the axis
        Shape::Cone {
            axis,
            degrees,
            hollow,
        } => {
            let (way, x) = turned(axis)?;
            let along = axis.direction.vector();
            let high = corner.map_or(0.0, |c| (c - axis.through).dot(along));
            let round = Surface::Cone {
                through: meters(axis.through + along * high),
                axis: way,
                x,
                radius: high * tan(degrees.to_radians()) / 1000.0,
                half_angle: degrees.to_radians(),
            };
            (round, !hollow)
        }
        Shape::Sphere {
            center,
            radius,
            hollow,
        } => {
            let (axis, x) = match ball {
                Some(BallFrame { x: seam, z: pole }) => {
                    (unit(pole)?, unit(seam - pole * seam.dot(pole))?)
                }
                None => (Unit::of([0.0, 0.0, 1.0])?, Unit::of([1.0, 0.0, 0.0])?),
            };
            let round = Surface::Sphere {
                centre: meters(center),
                axis,
                x,
                radius: radius / 1000.0,
            };
            (round, !hollow)
        }
        Shape::Torus {
            axis,
            ring_radius,
            tube_radius,
            hollow,
        } => {
            let (way, x) = turned(axis)?;
            let round = Surface::Torus {
                centre: meters(axis.through),
                axis: way,
                x,
                major: ring_radius / 1000.0,
                minor: tube_radius / 1000.0,
            };
            (round, !hollow)
        }
        Shape::Turned { .. } | Shape::Free | Shape::Unknown { .. } => {
            return Err(BridgeError::Later("a surface without a formula"));
        }
    })
}

/// A named part. One of several bodies is a group of them
pub fn part(shape: &Painted, name: &Name) -> Result<Exported, BridgeError> {
    let (mut bodies, mut intent) = bodies(shape)?;
    let made = if bodies.len() == 1 {
        Part::body(bodies.remove(0))
    } else {
        intent.change(Changed::PartsAsGroups, 1);
        intent.keep(Kept::Instances, bodies.len());
        let children = bodies.into_iter().map(|body| Instance {
            part: Part::body(body),
            transform: Transform::IDENTITY,
            name: None,
        });
        Part::assembly(children.collect())?
    };
    intent.keep(Kept::PartNames, 1);
    Ok(Exported {
        part: made.named(name.clone()),
        intent,
    })
}

use super::ParasolidAssembly;

pub(super) fn export(input: &ParasolidAssembly<'_>) -> Result<Exported, BridgeError> {
    let mut intent = Intent::default();
    let (part, _) =
        definition(input, &mut HashMap::new(), &mut intent, 0)?.ok_or(Refusal::Empty)?;
    Ok(Exported { part, intent })
}

// a repeated shape keeps the first name, and a copy with another name has it as its own
fn definition(
    input: &ParasolidAssembly<'_>,
    seen: &mut HashMap<*const Painted, (Part, Name)>,
    intent: &mut Intent,
    depth: usize,
) -> Result<Option<(Part, Option<Name>)>, BridgeError> {
    if depth > super::MAX_DEPTH {
        return Err(Refusal::TooLarge.into());
    }
    match input {
        ParasolidAssembly::Part(p) => {
            let (made, first) = match seen.entry(from_ref(p.shape)) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(slot) => {
                    let made = part(p.shape, &p.name)?;
                    intent.merge(made.intent);
                    slot.insert((made.part, p.name.clone()))
                }
            };
            // a shared part can fit at one placement and exceed the limit at another
            if depth == super::MAX_DEPTH && made.is_assembly() {
                return Err(Refusal::TooLarge.into());
            }
            let own = (p.name != *first).then(|| p.name.clone());
            intent.keep(Kept::InstanceNames, usize::from(own.is_some()));
            Ok(Some((made.clone(), own)))
        }
        ParasolidAssembly::Group { name, children } => {
            let mut instances = Vec::new();
            for (place, child) in children {
                let Some((part, name)) = definition(child, seen, intent, depth + 1)? else {
                    intent.lose(Lost::EmptyGroups, 1);
                    continue;
                };
                let m = place.map();
                let (x, y, z) = (m.x, m.y, m.z);
                let rows = [[x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z]];
                instances.push(Instance {
                    part,
                    transform: Transform::new(rows, meters(m.origin))?,
                    name,
                });
            }
            if instances.is_empty() {
                return Ok(None);
            }
            intent.keep(Kept::Instances, instances.len());
            intent.keep(Kept::PartNames, 1);
            Ok(Some((Part::assembly(instances)?.named(name.clone()), None)))
        }
    }
}
