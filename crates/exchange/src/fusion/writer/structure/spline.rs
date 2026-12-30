//! Smooth faces the way that Fusion stores them
//!
//! Fusion opens a smooth surface only as a construction around its poles. Each use of an edge on such
//! a face also needs the curve that the edge follows over the surface, in the parameters of the
//! surface. All 637 uses in the reference files have one, and Fusion can neither measure nor draw a
//! body without them

use std::collections::HashMap;

use cadmpeg_ir::eval::admission::EvaluationAdmission::Standard;
use cadmpeg_ir::eval::decode::{curve_point_solved, nurbs_surface_point, pcurve_uv};
use cadmpeg_ir::eval::{
    curve_tangent_solved, nurbs_surface_parameter_and_point_near_point, nurbs_surface_partials,
};
use cadmpeg_ir::geometry::SolvedCurveGeometry;
use cadmpeg_ir::geometry::nurbs::{
    NurbsCurve, NurbsPoleGrid, NurbsPoles3, NurbsSurface, NurbsSurfaceAxis,
};
use cadmpeg_ir::geometry::pcurve::trace::{
    Trace, TraceLimits, TraceNode, parameter_rate, spline, trace,
};
use cadmpeg_ir::geometry::pcurve::{PcurveGeometry, PcurveNurbs};
use cadmpeg_ir::math::{Point2, Point3, Vector3};
use eyre::{OptionExt, Result, bail, ensure, eyre};
use feruscad_kernel::trig::sin_cos;

use super::super::unsupported;
use super::kernel::{Entity, Revision, Token};

/// How closely a curve over a surface follows its edge, in cm
const GAP: f64 = 1e-6;

/// How far an edge may be off a face beside it, in cm
const OFF: f64 = 1e-4;

/// How many places of each span of a finished curve are compared with its edge
const CHECKS: usize = 8;

/// How many parts of an edge are looked at first, in one try after another
const PARTS: [usize; 4] = [4, 16, 64, 256];

/// The curve of an edge in cm
enum Curve {
    Line {
        from: Vector3,
        way: Vector3,
    },
    Ellipse {
        center: Vector3,
        long: Vector3,
        short: Vector3,
    },
    Spline(SolvedCurveGeometry),
}

fn vector([x, y, z]: [f64; 3]) -> Vector3 {
    Vector3::new(x, y, z)
}

fn point(own: Vector3) -> Point3 {
    Point3::new(own.x, own.y, own.z)
}

impl Curve {
    fn of(entity: &[Token]) -> Result<Self> {
        let is = |wanted: &str| {
            matches!(entity, [Token::Base(sub), Token::Name(kind), ..]
                if sub == wanted && kind == "curve")
        };
        if is("intcurve") {
            ensure!(
                entity.get(5) == Some(&Token::Is(false)),
                "an edge runs against its spline"
            );
            let (own, _) = Spline::read(entity)?;
            let Spline {
                degrees,
                knots,
                poles,
                weights,
            } = own;
            let ([degree], [knots]) = (degrees.as_slice(), knots.as_slice()) else {
                bail!("a curve has {} directions", degrees.len());
            };
            let poles = poles.into_iter().map(|own| point(vector(own))).collect();
            let poles = NurbsPoles3::from_lanes(poles, weights)?;
            let curve = NurbsCurve::new(*degree, knots.clone(), poles, false)?;
            return Ok(Self::Spline(SolvedCurveGeometry::Nurbs(curve)));
        }
        Ok(match entity.get(5..) {
            Some([Token::Place(from), Token::Way(way), ..]) if is("straight") => Self::Line {
                from: vector(*from),
                way: vector(*way),
            },
            Some(
                [
                    Token::Place(center),
                    Token::Way(normal),
                    Token::Way(long),
                    Token::Real(ratio),
                    ..,
                ],
            ) if is("ellipse") => Self::Ellipse {
                center: vector(*center),
                long: vector(*long),
                short: vector(*normal).cross(vector(*long)).scale(*ratio),
            },
            _ => bail!("the curve of an edge has another form"),
        })
    }

    /// Where it is at a parameter, and how fast it goes on there
    fn at(&self, t: f64) -> Result<(Point3, Vector3)> {
        Ok(match self {
            Self::Line { from, way } => (point(*from + way.scale(t)), *way),
            Self::Ellipse {
                center,
                long,
                short,
            } => {
                let (sin, cos) = sin_cos(t);
                (
                    point(*center + long.scale(cos) + short.scale(sin)),
                    short.scale(cos) - long.scale(sin),
                )
            }
            Self::Spline(own) => {
                let at = curve_point_solved(Standard, own, t);
                let way = curve_tangent_solved(Standard, own, t);
                let at = at.map_err(|e| eyre!("a curve ends before {t}: {e:?}"))?;
                let way = way.map_err(|e| eyre!("a curve has no direction at {t}: {e:?}"))?;
                (at.get(), way.get())
            }
        })
    }
}

/// The knots and poles of a curve or a surface
struct Spline {
    degrees: Vec<u32>,
    /// All knots of each direction, with those at the ends once more than they are stored
    knots: Vec<Vec<f64>>,
    poles: Vec<[f64; 3]>,
    weights: Option<Vec<f64>>,
}

impl Spline {
    /// Reads the first spline in an entity, and gives its values too
    fn read(entity: &[Token]) -> Result<(Self, &[Token])> {
        let is_spline = |own: &Token| matches!(own, Token::Name(n) if n == "nubs" || n == "nurbs");
        let start = entity.iter().position(is_spline);
        let start = start.ok_or_eyre("a spline has no poles")?;
        let has_weights = entity[start] == Token::Name("nurbs".to_owned());
        let mut left = entity[start + 1..].iter();
        let mut degrees = Vec::new();
        let mut next = left.next();
        while let Some(Token::Int(degree)) = next {
            degrees.push(u32::try_from(*degree)?);
            next = left.next();
        }
        let ways = degrees.len();
        ensure!((1..=2).contains(&ways), "a spline has {ways} directions");
        // whether each direction is open, and for a surface whether one end of it is a point
        for _ in 0..if ways == 1 { 1 } else { 4 } {
            ensure!(
                next == Some(&Token::Choice(0)),
                "a closed spline is unsupported"
            );
            next = left.next();
        }
        let mut counts = Vec::new();
        while let Some(Token::Int(count)) = next {
            counts.push(usize::try_from(*count)?);
            if counts.len() == ways {
                break;
            }
            next = left.next();
        }
        ensure!(counts.len() == ways, "a spline has no knots");
        let mut knots = Vec::with_capacity(ways);
        let mut wanted = 1;
        for (&count, &degree) in counts.iter().zip(&degrees) {
            let mut own: Vec<f64> = Vec::new();
            for _ in 0..count {
                let (Some(Token::Real(knot)), Some(Token::Int(times))) = (left.next(), left.next())
                else {
                    bail!("a spline has another form");
                };
                own.extend(std::iter::repeat_n(*knot, usize::try_from(*times)?));
            }
            let ends = own.first().copied().zip(own.last().copied());
            let (first, last) = ends.ok_or_eyre("a direction has no knots")?;
            own.insert(0, first);
            own.push(last);
            let poles = own.len().checked_sub(usize::try_from(degree)? + 1);
            wanted *= poles.ok_or_eyre("a direction has too few knots")?;
            knots.push(own);
        }
        let (mut poles, mut weights) = (Vec::with_capacity(wanted), Vec::new());
        for _ in 0..wanted {
            let mut real = || match left.next() {
                Some(Token::Real(own)) => Ok(*own),
                other => bail!("a pole has {other:?}"),
            };
            poles.push([real()?, real()?, real()?]);
            if has_weights {
                weights.push(real()?);
            }
        }
        let own = Self {
            degrees,
            knots,
            poles,
            weights: has_weights.then_some(weights),
        };
        let end = entity.len() - left.len();
        Ok((own, &entity[start..end]))
    }
}

/// A smooth surface in cm
pub struct Smooth {
    surface: NurbsSurface,
    /// What it is stored as, from its sense to its last value
    stored: Vec<Token>,
}

impl Smooth {
    /// Reads a surface that has only its poles, if it is one, for a kernel with a save format
    pub fn read(entity: &[Token], revision: Revision) -> Result<Option<Self>> {
        let [Token::Base(sub), Token::Name(kind), head @ ..] = entity else {
            return Ok(None);
        };
        if sub != "spline" || kind != "surface" || entity.contains(&Token::Open) {
            return Ok(None);
        }
        let sense = head.get(3).ok_or_eyre("a surface has no sense")?;
        let (own, values) = Spline::read(entity)?;
        // no reference file shows how Fusion stores the weights, and it refused the likely form
        if own.weights.is_some() {
            return Err(unsupported(
                "Fusion cannot open the stored form of a free-form surface with weights, use STEP for this part",
            ));
        }
        let ([u, v], [us, vs]) = (own.degrees.as_slice(), own.knots.as_slice()) else {
            bail!("a surface has {} directions", own.degrees.len());
        };
        let across = us.len() - usize::try_from(*u)? - 1;
        let along = own.poles.len() / across;
        let grid = (0..across).map(|i| {
            let row = (0..along).map(|j| point(vector(own.poles[j * across + i])));
            row.collect()
        });
        let grid = NurbsPoleGrid::from_lanes(grid.collect(), None)?;
        let surface = NurbsSurface::new(
            NurbsSurfaceAxis::new(*u, us.clone(), false),
            NurbsSurfaceAxis::new(*v, vs.clone(), false),
            grid,
            false,
        )?;
        let name = |text: &str| Token::Name(text.to_owned());
        let mut stored = vec![
            sense.clone(),
            Token::Open,
            name("exact_spl_sur"),
            Token::Int(revision.number()),
            Token::Choice(0),
        ];
        stored.extend_from_slice(values);
        // exact, without places where it bends sharply
        stored.push(Token::Real(0.0));
        stored.extend([const { Token::Int(0) }; 6]);
        stored.push(Token::Is(false));
        // a range that goes down means that none was recorded
        for _ in 0..2 {
            stored.extend([
                Token::Is(true),
                Token::Real(1.0),
                Token::Is(true),
                Token::Real(0.0),
            ]);
        }
        stored.extend([Token::Choice(0), Token::Close]);
        stored.extend([const { Token::Is(false) }; 4]);
        Ok(Some(Self { surface, stored }))
    }

    /// The surface as Fusion stores it, behind the head that it had
    pub fn entity(&self, bare: &[Token]) -> Entity {
        let mut entity = bare[..5].to_vec();
        entity.extend_from_slice(&self.stored);
        entity
    }

    /// The curve over the surface below a use of an edge, from the curve of the edge and its range
    pub fn pcurve(&self, curve: &[Token], range: [f64; 2], is_reversed: bool) -> Result<Entity> {
        let own = self.fitted(&Curve::of(curve)?, range, is_reversed)?;
        let name = |text: &str| Token::Name(text.to_owned());
        let mut entity = vec![
            name("pcurve"),
            Token::Ref(-1),
            Token::Int(-1),
            Token::Ref(-1),
            Token::Int(0),
            Token::Is(false),
            Token::Open,
            name("exp_par_cur"),
            name("nubs"),
            Token::Int(own.degree().into()),
            Token::Choice(0),
        ];
        let mut knots: Vec<(f64, i64)> = Vec::new();
        for &knot in own.knots().as_slice() {
            match knots.last_mut() {
                Some((last, times)) if *last == knot => *times += 1,
                _ => knots.push((knot, 1)),
            }
        }
        // those at the ends are stored once less
        let count = knots.len();
        entity.push(Token::Int(count.try_into()?));
        for (place, (knot, times)) in knots.into_iter().enumerate() {
            let is_end = place == 0 || place + 1 == count;
            entity.extend([Token::Real(knot), Token::Int(times - i64::from(is_end))]);
        }
        for pole in own.pole_rows().raw_points() {
            entity.extend([Token::Real(pole.u), Token::Real(pole.v)]);
        }
        entity.extend([Token::Real(0.0), name("spline")]);
        entity.extend_from_slice(&self.stored);
        entity.extend([Token::Close, Token::Real(0.0), Token::Real(0.0)]);
        Ok(entity)
    }

    /// A spline over the surface that stays below a curve all the way
    ///
    /// The trace looks at a few places of each span only, so the finished spline is measured, and
    /// drawn again from more parts if it strays between them
    fn fitted(&self, curve: &Curve, range: [f64; 2], is_reversed: bool) -> Result<PcurveNurbs> {
        let mut least = f64::INFINITY;
        for parts in PARTS {
            let Trace { mut nodes, off } = self.nodes(curve, range, parts)?;
            if is_reversed {
                nodes.reverse();
                for node in &mut nodes {
                    node.t = -node.t;
                    node.tangent = node.tangent.map(|own| Point2::new(-own.u, -own.v));
                }
            }
            let nurbs = spline(&nodes).ok_or_eyre("an edge has no curve over a face")?;
            let own = PcurveGeometry::Nurbs {
                nurbs: nurbs.clone(),
            };
            let apart = self.apart(curve, &own, &nodes, is_reversed)?;
            if apart <= 2.0 * GAP + off {
                return Ok(nurbs);
            }
            least = least.min(apart);
        }
        bail!("a curve over a face stays {least} cm off its edge");
    }

    /// The widest gap in space between an edge and the finished curve below it
    fn apart(
        &self,
        curve: &Curve,
        fitted: &PcurveGeometry,
        nodes: &[TraceNode],
        is_reversed: bool,
    ) -> Result<f64> {
        let mut widest: f64 = 0.0;
        for ends in nodes.windows(2) {
            for part in 0..=CHECKS {
                let part = part as f64 / CHECKS as f64;
                let t = (ends[1].t - ends[0].t).mul_add(part, ends[0].t);
                let uv = pcurve_uv(Standard, fitted, t);
                let uv = uv.map_err(|e| eyre!("a curve over a face ends before {t}: {e:?}"))?;
                let t = if is_reversed { -t } else { t };
                widest = widest.max(self.gap(curve, t, uv.get())?);
            }
        }
        Ok(widest)
    }

    /// How far a place of the surface is from a place of a curve
    fn gap(&self, curve: &Curve, t: f64, uv: Point2) -> Result<f64> {
        let on = nurbs_surface_point(Standard, &self.surface, uv.u, uv.v);
        let on = on.map_err(|e| eyre!("a curve leaves its face at {uv:?}: {e:?}"))?;
        Ok(on.get().distance(curve.at(t)?.0))
    }

    /// The places of the surface below a curve, close enough together for a spline through them
    fn nodes(&self, curve: &Curve, [from, to]: [f64; 2], parts: usize) -> Result<Trace> {
        ensure!(from < to, "an edge has no length");
        let mut nodes: Vec<TraceNode> = Vec::with_capacity(parts + 1);
        let mut widest: f64 = 0.0;
        for part in 0..=parts {
            let t = if part == parts {
                to
            } else {
                (to - from).mul_add(part as f64 / parts as f64, from)
            };
            let (node, off) = self.node(curve, t, nodes.last().map(|own| own.uv))?;
            nodes.push(node);
            widest = widest.max(off);
        }
        let limits = TraceLimits {
            gap: GAP,
            depth: 10,
            nodes: 1000,
        };
        let found = trace::<eyre::Report>(
            &nodes,
            limits,
            |span, part| self.gap(curve, span.parameter(part), span.point(part)),
            |span| {
                Ok(Some(self.node(
                    curve,
                    span.parameter(0.5),
                    Some(span.point(0.5)),
                )?))
            },
        )?;
        Ok(Trace {
            off: widest.max(found.off),
            ..found
        })
    }

    /// The place of the surface below a place of a curve, and how far apart both are
    fn node(&self, curve: &Curve, t: f64, near: Option<Point2>) -> Result<(TraceNode, f64)> {
        let (at, along) = curve.at(t)?;
        let found = nurbs_surface_parameter_and_point_near_point(Standard, &self.surface, at, near)
            .map_err(|e| eyre!("a place on a face was not found: {e:?}"))?;
        let (uv, on) = found.ok_or_eyre("an edge is not on the face beside it")?;
        let off = on.get().distance(at);
        ensure!(off < OFF, "an edge is {off} cm off the face beside it");
        let uv = uv.get();
        let ways = nurbs_surface_partials(Standard, &self.surface, uv.u, uv.v);
        let ways = ways.map_err(|e| eyre!("a face has no direction at {uv:?}: {e:?}"))?;
        let tangent = parameter_rate([ways.du.get(), ways.dv.get()], along);
        Ok((TraceNode { t, uv, tangent }, off))
    }
}

/// Stores each nested surface once, and names it by the number of its construction everywhere else
pub fn share(entities: &mut [Entity]) {
    let mut seen: HashMap<String, i64> = HashMap::new();
    let mut count = 0;
    for entity in entities {
        let mut out = Vec::with_capacity(entity.len());
        let mut at = 0;
        while at < entity.len() {
            let opened = match &entity[at..] {
                [Token::Open, Token::Name(kind), ..] if kind != "ref" => Some(kind),
                _ => None,
            };
            if let Some(kind) = opened {
                if kind == "exact_spl_sur"
                    && let Some(long) = entity[at..].iter().position(|own| *own == Token::Close)
                {
                    let whole = &entity[at..=at + long];
                    let key = format!("{whole:?}");
                    if let Some(&number) = seen.get(&key) {
                        out.extend([
                            Token::Open,
                            Token::Name("ref".to_owned()),
                            Token::Int(number),
                            Token::Close,
                        ]);
                        at += whole.len();
                        continue;
                    }
                    seen.insert(key, count);
                }
                count += 1;
            }
            out.push(entity[at].clone());
            at += 1;
        }
        *entity = out;
    }
}
