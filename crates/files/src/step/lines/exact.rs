//! The lines for a body with exact round faces

use std::collections::HashMap;
use std::f64::consts::TAU;

use feruscad_kernel::trig::sin_cos_degrees;
use feruscad_kernel::{
    Axis, Color, CornerNumber, EdgeCurve, EdgeNumber, EdgeSpline, EdgeUse, FaceNumber, Surface,
    SurfaceSpline, Table, TrimmedSurface, V3,
};

use super::{BodyLine, CornerLines, Facing, Line, Lines, List};
use crate::step::exact::{ConeTip, ExactBody, SphereTrim};
use crate::step::flat::{axes, decimals_for};
use crate::step::text::{Number, PLACE_DECIMALS, Quoted, TURN_DECIMALS};

/// Two half axes of an ellipse that are this close to each other, as a part of them, make a circle
const ROUND: f64 = 1e-11;

/// Digits of a knot, which goes from 0 to 1 along the whole curve
const KNOT_DECIMALS: usize = 15;

/// Digits of a rational B-spline weight
const WEIGHT_DECIMALS: usize = 15;

/// Formats repeated knots as `(multiplicities),(values)`
fn knot_lists(raw: &[f64]) -> (String, String) {
    let mut knots: Vec<(f64, usize)> = Vec::new();
    for &knot in raw {
        match knots.last_mut() {
            Some((last, count)) if *last == knot => *count += 1,
            _ => knots.push((knot, 1)),
        }
    }
    let counts = knots
        .iter()
        .map(|(_, count)| count.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let values = knots
        .iter()
        .map(|&(value, _)| {
            Number {
                value,
                decimals: KNOT_DECIMALS,
            }
            .to_string()
        })
        .collect::<Vec<_>>()
        .join(",");
    (counts, values)
}

/// A body with the lines for its corners and edges, once they are written
struct ExactLines<'a> {
    body: &'a ExactBody,
    corners: Table<CornerNumber, Option<CornerLines>>,
    edges: Table<EdgeNumber, Option<Line>>,
}

struct TipLines {
    surface: (Line, bool),
    rim: usize,
    seam: Line,
}

fn size(value: f64) -> Number {
    Number {
        value,
        decimals: PLACE_DECIMALS,
    }
}

impl Lines {
    pub(super) fn exact_body(
        &mut self,
        name: &Quoted,
        body: &ExactBody,
        whole: Option<Color>,
    ) -> BodyLine {
        let mut b = ExactLines {
            body,
            corners: Table::filled(body.body.corners.len(), None),
            edges: Table::filled(body.body.edges.len(), None),
        };
        // write the shared rim vertex before a neighboring cylinder can fix it
        let mut tips = HashMap::new();
        for (f, face) in body.body.faces.numbered() {
            if let TrimmedSurface::Plain(surface @ Surface::Cone { axis, .. }) = face.surface
                && let Some(tip) = ConeTip::fit(&body.body, face)
                && b.corners[tip.corner].is_none()
            {
                let place = self.point(tip.point);
                let corner = line!(self, "VERTEX_POINT('',{place})");
                b.corners[tip.corner] = Some(CornerLines { place, corner });
                let way = tip.point - axis.through;
                let z = axis.direction.vector();
                let x = z.cross(way).cross(z).unit();
                let surface = self.round_surface(surface, Some(tip.point), Some(x));
                let apex = self.point(axis.through);
                let pole = line!(self, "VERTEX_POINT('',{apex})");
                let along = self.direction(way.unit(), decimals_for(way.len()));
                let vector = self.vector(along);
                let generator = line!(self, "LINE('',{apex},{vector})");
                let curve = self.seam_curve(surface.0, generator);
                let seam = line!(self, "EDGE_CURVE('',{pole},{corner},{curve},.T.)");
                tips.insert(
                    f,
                    TipLines {
                        surface,
                        rim: tip.rim,
                        seam,
                    },
                );
            }
        }
        let mut looks = Vec::new();
        let mut shells = Vec::with_capacity(body.shells.len());
        for (i, faces) in body.shells.iter().enumerate() {
            let facing = if i == 0 {
                Facing::Outside
            } else {
                Facing::Hollow
            };
            let mut ids = Vec::with_capacity(faces.len());
            for &f in faces {
                let id = self.exact_face(&mut b, f, facing, tips.get(&f));
                let color = body.colors[f];
                if color != whole {
                    looks.extend(color.map(|c| (id, c)));
                }
                ids.push(id);
            }
            let shell = line!(self, "CLOSED_SHELL('',{})", List(&ids));
            shells.push(match facing {
                Facing::Outside => shell,
                Facing::Hollow => line!(self, "ORIENTED_CLOSED_SHELL('',*,{shell},.F.)"),
            });
        }
        let id = match &shells[..] {
            [outside] => line!(self, "MANIFOLD_SOLID_BREP({name},{outside})"),
            _ => line!(
                self,
                "BREP_WITH_VOIDS({name},{},{})",
                shells[0],
                List(&shells[1..])
            ),
        };
        BodyLine { id, looks }
    }

    fn exact_face(
        &mut self,
        b: &mut ExactLines,
        f: FaceNumber,
        facing: Facing,
        tip: Option<&TipLines>,
    ) -> Line {
        let body = b.body;
        let face = &body.body.faces[f];
        // a seam names its surface, so write that surface before the outline
        let trim = body.spheres.get(&f);
        let sphere = if let TrimmedSurface::Plain(Surface::Sphere {
            center,
            radius,
            hollow,
        }) = face.surface
        {
            let frame = match trim {
                Some(&SphereTrim::Cap(z)) => self.placed(center, z),
                Some(&SphereTrim::Seam { x, z, .. } | &SphereTrim::Openings { x, z }) => {
                    self.framed(center, x, z.cross(x))
                }
                None => self.placed(
                    center,
                    V3 {
                        z: 1.0,
                        ..V3::default()
                    },
                ),
            };
            let surface = line!(self, "SPHERICAL_SURFACE('',{frame},{})", size(radius));
            if let Some(&SphereTrim::Seam { edge, .. }) = trim {
                self.exact_edge(b, edge, Some(surface));
            }
            Some((surface, hollow))
        } else {
            None
        };
        let is_flat = matches!(face.surface, TrimmedSurface::Plain(Surface::Flat { .. }));
        let mut bounds = Vec::with_capacity(face.outlines.len().max(1));
        for (i, outline) in face.outlines.iter().enumerate() {
            let seam = tip.filter(|t| t.rim == i).map(|t| t.seam);
            let around = self.exact_loop(b, outline, facing, seam);
            // a tube has no outer one among its two rims
            let kind = if seam.is_some()
                || i == 0 && (is_flat || matches!(trim, Some(SphereTrim::Seam { .. })))
            {
                "FACE_OUTER_BOUND"
            } else {
                "FACE_BOUND"
            };
            bounds.push(line!(self, "{kind}('',{around},.T.)"));
        }
        let turned = facing == Facing::Hollow;
        match &face.surface {
            &TrimmedSurface::Plain(surface) => {
                if bounds.is_empty() {
                    bounds.push(self.bare_bound(surface));
                }
                let bounds = List(&bounds);
                if let Surface::Flat { through, outward } = surface {
                    let outward = outward.vector() * if turned { -1.0 } else { 1.0 };
                    let plane = self.placed(through, outward);
                    let plane = line!(self, "PLANE('',{plane})");
                    return line!(self, "ADVANCED_FACE('',{bounds},{plane},.T.)");
                }
                let corner = face.outlines.iter().flatten().next().map(|u| {
                    let edge = &body.body.edges[u.edge];
                    body.body.corners[edge.from]
                });
                let (id, hollow) = sphere
                    .or_else(|| tip.map(|t| t.surface))
                    .unwrap_or_else(|| self.round_surface(surface, corner, None));
                // the direction of these surfaces points away from their axis
                let same = if hollow == turned { ".T." } else { ".F." };
                line!(self, "ADVANCED_FACE('',{bounds},{id},{same})")
            }
            TrimmedSurface::Spline { spline, outward } => {
                let bounds = List(&bounds);
                let id = self.spline_surface(spline);
                let same = if *outward != turned { ".T." } else { ".F." };
                line!(self, "ADVANCED_FACE('',{bounds},{id},{same})")
            }
        }
    }

    /// Both longitudes of the same meridian on a sphere or cone
    fn seam_curve(&mut self, surface: Line, curve: Line) -> Line {
        let space = line!(
            self,
            "(GEOMETRIC_REPRESENTATION_CONTEXT(2)PARAMETRIC_REPRESENTATION_CONTEXT()REPRESENTATION_CONTEXT('',''))"
        );
        let up = line!(self, "DIRECTION('',(0.,1.))");
        let vector = line!(self, "VECTOR('',{up},1.)");
        let [east, west] = [TAU, 0.0].map(|u| {
            let point = line!(
                self,
                "CARTESIAN_POINT('',({},0.))",
                Number {
                    value: u,
                    decimals: TURN_DECIMALS
                }
            );
            let line = line!(self, "LINE('',{point},{vector})");
            let def = line!(self, "DEFINITIONAL_REPRESENTATION('',({line}),{space})");
            line!(self, "PCURVE('',{surface},{def})")
        });
        line!(self, "SEAM_CURVE('',{curve},({east},{west}),.CURVE_3D.)")
    }

    /// Writes a B-spline surface (or complex rational B-spline surface when weights vary)
    fn spline_surface(&mut self, spline: &SurfaceSpline) -> Line {
        let rows = spline.control_rows();
        let grid: String = rows
            .iter()
            .map(|row| {
                let ids: Vec<Line> = row.iter().map(|&p| self.point(p)).collect();
                List(&ids).to_string()
            })
            .collect::<Vec<_>>()
            .join(",");
        let (u_counts, u_values) = knot_lists(spline.u_knots());
        let (v_counts, v_values) = knot_lists(spline.v_knots());
        let (u_deg, v_deg) = (spline.u_degree(), spline.v_degree());
        if !spline.is_rational() {
            return line!(
                self,
                "B_SPLINE_SURFACE_WITH_KNOTS('',{u_deg},{v_deg},({grid}),.UNSPECIFIED.,.F.,.F.,.F.,({u_counts}),({v_counts}),({u_values}),({v_values}),.UNSPECIFIED.)"
            );
        }
        let cols = rows[0].len();
        let weights: String = spline
            .weights()
            .chunks_exact(cols)
            .map(|row| {
                let vals = row
                    .iter()
                    .map(|&value| {
                        Number {
                            value,
                            decimals: WEIGHT_DECIMALS,
                        }
                        .to_string()
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                format!("({vals})")
            })
            .collect::<Vec<_>>()
            .join(",");
        line!(
            self,
            "(BOUNDED_SURFACE()B_SPLINE_SURFACE({u_deg},{v_deg},({grid}),.UNSPECIFIED.,.F.,.F.,.F.)B_SPLINE_SURFACE_WITH_KNOTS(({u_counts}),({v_counts}),({u_values}),({v_values}),.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_SURFACE(({weights}))REPRESENTATION_ITEM('')SURFACE())"
        )
    }

    /// The bound of a whole ball or ring, which has no edge: a point on it
    fn bare_bound(&mut self, surface: Surface) -> Line {
        let at = match surface {
            Surface::Sphere { center, radius, .. } => {
                center
                    + V3 {
                        z: radius,
                        ..V3::default()
                    }
            }
            Surface::Torus {
                axis,
                ring_radius,
                tube_radius,
                ..
            } => {
                let (x, _) = axes(axis.direction.vector());
                axis.through + x * (ring_radius + tube_radius)
            }
            _ => unreachable!("only a ball or a ring closes without an edge"),
        };
        let at = self.point(at);
        let vertex = line!(self, "VERTEX_POINT('',{at})");
        let around = line!(self, "VERTEX_LOOP('',{vertex})");
        line!(self, "FACE_BOUND('',{around},.T.)")
    }

    /// A place with a direction, and any other one across it
    fn placed(&mut self, at: V3, z: V3) -> Line {
        let at = self.point(at);
        let (x, _) = axes(z);
        let z = self.direction(z, TURN_DECIMALS);
        let x = self.direction(x, TURN_DECIMALS);
        line!(self, "AXIS2_PLACEMENT_3D('',{at},{z},{x})")
    }

    /// The surface, and whether its material lies around it. `corner` is any corner on it
    fn round_surface(
        &mut self,
        surface: Surface,
        corner: Option<V3>,
        seam: Option<V3>,
    ) -> (Line, bool) {
        let mut around = |axis: Axis| self.placed(axis.through, axis.direction.vector());
        match surface {
            Surface::Cylinder {
                axis,
                radius,
                hollow,
            } => {
                let axes = around(axis);
                let id = line!(self, "CYLINDRICAL_SURFACE('',{axes},{})", size(radius));
                (id, hollow)
            }
            Surface::Cone {
                axis,
                degrees,
                hollow,
            } => {
                // some programs refuse a cone that is told by its tip, so it starts at a corner
                let way = axis.direction.vector();
                let up = corner.map_or(0.0, |p| (p - axis.through).dot(way));
                let up = if up > 0.01 { up } else { 1.0 };
                let origin = axis.through + way * up;
                let axes = match seam {
                    Some(x) => self.framed(origin, x, way.cross(x)),
                    None => self.placed(origin, way),
                };
                let (sin, cos) = sin_cos_degrees(degrees);
                let angle = degrees.to_radians();
                let id = line!(
                    self,
                    "CONICAL_SURFACE('',{axes},{},{})",
                    size(up * sin / cos),
                    Number {
                        value: angle,
                        decimals: TURN_DECIMALS,
                    }
                );
                (id, hollow)
            }
            Surface::Sphere { .. } => unreachable!("a sphere precedes its bounds"),
            Surface::Torus {
                axis,
                ring_radius,
                tube_radius,
                hollow,
            } => {
                let axes = around(axis);
                let (ring, tube) = (size(ring_radius), size(tube_radius));
                // the format has a record of its own for a ring that goes through its axis, with a word
                // for the outside of it. The round of a rim that is narrower than the round is one
                let id = if ring_radius < tube_radius {
                    line!(
                        self,
                        "DEGENERATE_TOROIDAL_SURFACE('',{axes},{ring},{tube},.T.)"
                    )
                } else {
                    line!(self, "TOROIDAL_SURFACE('',{axes},{ring},{tube})")
                };
                (id, hollow)
            }
            Surface::Flat { .. }
            | Surface::Turned { .. }
            | Surface::Free
            | Surface::Unknown { .. } => unreachable!("only round faces get here"),
        }
    }

    fn exact_loop(
        &mut self,
        b: &mut ExactLines,
        outline: &[EdgeUse],
        facing: Facing,
        seam: Option<Line>,
    ) -> Line {
        let mut own = outline.to_vec();
        if facing == Facing::Hollow {
            own = own.into_iter().rev().map(EdgeUse::turned).collect();
        }
        let mut ids = Vec::with_capacity(own.len());
        if let Some(edge) = seam {
            ids.push(line!(self, "ORIENTED_EDGE('',*,*,{edge},.T.)"));
        }
        for u in own {
            let edge = self.exact_edge(b, u.edge, None);
            let way = if u.forward { ".T." } else { ".F." };
            ids.push(line!(self, "ORIENTED_EDGE('',*,*,{edge},{way})"));
        }
        if let Some(edge) = seam {
            ids.push(line!(self, "ORIENTED_EDGE('',*,*,{edge},.F.)"));
        }
        line!(self, "EDGE_LOOP('',{})", List(&ids))
    }

    fn exact_corner(&mut self, b: &mut ExactLines, c: CornerNumber) -> CornerLines {
        if let Some(known) = b.corners[c] {
            return known;
        }
        let place = self.point(b.body.body.corners[c]);
        let corner = line!(self, "VERTEX_POINT('',{place})");
        let made = CornerLines { place, corner };
        b.corners[c] = Some(made);
        made
    }

    fn exact_edge(&mut self, b: &mut ExactLines, e: EdgeNumber, seam: Option<Line>) -> Line {
        if let Some(known) = b.edges[e] {
            return known;
        }
        let body = &b.body.body;
        let edge = &body.edges[e];
        let start = self.exact_corner(b, edge.from);
        let end = self.exact_corner(b, edge.to);
        let curve = match &edge.curve {
            EdgeCurve::Line => {
                let way = body.corners[edge.to] - body.corners[edge.from];
                let along = self.direction(way.unit(), decimals_for(way.len()));
                let vector = self.vector(along);
                line!(self, "LINE('',{},{vector})", start.place)
            }
            &EdgeCurve::Ellipse { center, x, y } => {
                let (a, c) = (x.len(), y.len());
                // the longer half axis comes first
                let (x, y) = if c > a { (y, x * -1.0) } else { (x, y) };
                let axes = self.framed(center, x, y);
                if (a - c).abs() <= ROUND * a {
                    line!(self, "CIRCLE('',{axes},{})", size(a))
                } else {
                    line!(
                        self,
                        "ELLIPSE('',{axes},{},{})",
                        size(a.max(c)),
                        size(a.min(c))
                    )
                }
            }
            &EdgeCurve::Hyperbola { center, x, y } => {
                let axes = self.framed(center, x, y);
                line!(
                    self,
                    "HYPERBOLA('',{axes},{},{})",
                    size(x.len()),
                    size(y.len())
                )
            }
            EdgeCurve::Spline(spline) => self.spline(spline),
            EdgeCurve::Parabola { .. } => unreachable!("such a border gets a spline"),
        };
        let curve = seam.map_or(curve, |surface| self.seam_curve(surface, curve));
        let (from, to) = (start.corner, end.corner);
        let made = line!(self, "EDGE_CURVE('',{from},{to},{curve},.T.)");
        b.edges[e] = Some(made);
        made
    }

    /// Writes a B-spline curve (or complex rational B-spline curve when weights vary)
    fn spline(&mut self, spline: &EdgeSpline) -> Line {
        let controls: Vec<Line> = spline.controls().iter().map(|&p| self.point(p)).collect();
        let is_closed = spline.controls().first() == spline.controls().last();
        let closed = if is_closed { ".T." } else { ".F." };
        let (counts, values) = knot_lists(spline.knot_row());
        let deg = spline.degree();
        if !spline.is_rational() {
            return line!(
                self,
                "B_SPLINE_CURVE_WITH_KNOTS('',{deg},{},.UNSPECIFIED.,{closed},.F.,({counts}),({values}),.UNSPECIFIED.)",
                List(&controls),
            );
        }
        let weights = spline
            .weights()
            .iter()
            .map(|&value| {
                Number {
                    value,
                    decimals: WEIGHT_DECIMALS,
                }
                .to_string()
            })
            .collect::<Vec<_>>()
            .join(",");
        line!(
            self,
            "(BOUNDED_CURVE()B_SPLINE_CURVE({deg},{},.UNSPECIFIED.,{closed},.F.)B_SPLINE_CURVE_WITH_KNOTS(({counts}),({values}),.UNSPECIFIED.)CURVE()GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_CURVE(({weights}))REPRESENTATION_ITEM(''))",
            List(&controls),
        )
    }

    /// A place with the directions of two half axes
    fn framed(&mut self, at: V3, x: V3, y: V3) -> Line {
        let at = self.point(at);
        let z = self.direction(x.cross(y).unit(), TURN_DECIMALS);
        let x = self.direction(x.unit(), TURN_DECIMALS);
        line!(self, "AXIS2_PLACEMENT_3D('',{at},{z},{x})")
    }
}
