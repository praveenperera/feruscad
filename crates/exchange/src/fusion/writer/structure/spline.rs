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

use super::super::Unsupported;
use super::kernel::{Entity, Revision, Token};

/// How closely a curve over a surface follows its edge, in cm
const GAP: f64 = 1e-6;

/// How far an edge may be off a face beside it, in cm
const OFF: f64 = 1e-4;

/// How many places of each span of a finished curve are compared with its edge
const CHECKS: usize = 8;

/// How many parts of an edge are looked at first, in one try after another
const PARTS: [usize; 4] = [4, 16, 64, 256];

/// Each of the two directions gets half the distance budget, in cm.
const EVEN: f64 = super::super::tolerance::SPECK_CM / 2.0;

/// How many parts of a span with weights are tried, one after another
const SPLITS: [usize; 8] = [1, 2, 4, 8, 16, 32, 64, 128];

/// How closely weights are the product of one along each direction
const SAME: f64 = 64.0 * f64::EPSILON;

/// How closely a spline with weights goes on at the same speed after a knot
const BEND: f64 = 1e-7;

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
#[derive(Debug)]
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

    /// The same shape without weights, close enough for a file
    fn without_weights(self) -> Result<Self> {
        let Some(weights) = &self.weights else {
            return Ok(self);
        };
        let across = match self.degrees.as_slice() {
            [_] => self.poles.len(),
            [degree, _] => self.knots[0].len() - usize::try_from(*degree)? - 1,
            _ => bail!("a spline has {} directions", self.degrees.len()),
        };
        // the weights of each direction, which have to give all others
        ensure!(
            weights.iter().all(|w| w.is_finite() && *w > 0.),
            Unsupported("a rational surface needs positive weights".into())
        );
        let first: Vec<f64> = weights[..across].to_vec();
        let second: Vec<f64> = weights.iter().step_by(across).copied().collect();
        let is_split = weights.iter().enumerate().all(|(place, own)| {
            let product = first[place % across] * second[place / across] / first[0];
            (own - product).abs() <= SAME * own.abs()
        });
        ensure!(
            is_split,
            Unsupported("the weights of a free-form surface depend on both of its directions, use STEP for this part".into())
        );
        let rows = self.poles.chunks(across).map(<[_]>::to_vec).collect();
        let mut spline = Self {
            weights: None,
            ..self
        };
        let rows = spline.even(0, &first, rows)?;
        let rows = if let [_, _] = spline.degrees[..] {
            turned(&spline.even(1, &second, turned(&rows))?)
        } else {
            rows
        };
        spline.poles = rows.into_iter().flatten().collect();
        Ok(spline)
    }

    /// Takes the weights of one direction away from all rows of poles along it
    fn even(&mut self, way: usize, weights: &[f64], rows: Vec<Row>) -> Result<Vec<Row>> {
        let is_even = |own: &f64| (own - weights[0]).abs() <= SAME * weights[0].abs();
        if weights.iter().all(is_even) {
            return Ok(rows);
        }
        let own = Weighted {
            degree: usize::try_from(self.degrees[way])?,
            knots: &self.knots[way],
            weights,
            rows: &rows,
        };
        let (knots, rows) = own.even()?;
        self.degrees[way] = 3;
        self.knots[way] = knots;
        Ok(rows)
    }

    /// The values that state it, from its name to its last pole
    fn stored(&self) -> Result<Vec<Token>> {
        let name = if self.weights.is_some() {
            "nurbs"
        } else {
            "nubs"
        };
        let mut out = vec![Token::Name(name.to_owned())];
        out.extend(self.degrees.iter().map(|&own| Token::Int(own.into())));
        let choices = if self.degrees.len() == 1 { 1 } else { 4 };
        out.extend(std::iter::repeat_n(Token::Choice(0), choices));
        let knots: Vec<_> = self.knots.iter().map(|own| stored_knots(own)).collect();
        for own in &knots {
            out.push(Token::Int((own.len() / 2).try_into()?));
        }
        out.extend(knots.into_iter().flatten());
        for (place, pole) in self.poles.iter().enumerate() {
            out.extend(pole.map(Token::Real));
            out.extend(self.weights.iter().map(|own| Token::Real(own[place])));
        }
        Ok(out)
    }
}

/// Each knot with how often it is there. Those at the ends are stored once less
fn stored_knots(all: &[f64]) -> Vec<Token> {
    let mut knots: Vec<(f64, i64)> = Vec::new();
    for &knot in all {
        match knots.last_mut() {
            Some((last, times)) if *last == knot => *times += 1,
            _ => knots.push((knot, 1)),
        }
    }
    let count = knots.len();
    let stored = knots.into_iter().enumerate().flat_map(|(place, own)| {
        let is_end = place == 0 || place + 1 == count;
        [Token::Real(own.0), Token::Int(own.1 - i64::from(is_end))]
    });
    stored.collect()
}

/// The poles along one direction
type Row = Vec<[f64; 3]>;

/// The poles along the other direction
fn turned(rows: &[Row]) -> Vec<Row> {
    let across = rows.first().map_or(0, Vec::len);
    (0..across)
        .map(|place| rows.iter().map(|row| row[place]).collect())
        .collect()
}

/// Curves that share their knots and weights
///
/// Curves of degree 3 with the same parameters take their place. A surface is a mean of the curves
/// that its rows of poles make, so it stays as close as the worst of them
struct Weighted<'a> {
    degree: usize,
    knots: &'a [f64],
    weights: &'a [f64],
    rows: &'a [Row],
}

/// Where each curve is at a parameter, and how fast it goes on there
#[derive(Clone)]
struct Passed {
    t: f64,
    curves: Vec<[Vector3; 2]>,
}

impl Weighted<'_> {
    /// The knots and poles without weights
    fn even(&self) -> Result<(Vec<f64>, Vec<Row>)> {
        let mut passed: Vec<Passed> = Vec::new();
        for span in self.degree..self.weights.len() {
            let ends = [self.knots[span], self.knots[span + 1]];
            if ends[0] >= ends[1] {
                continue;
            }
            let mut own = self.followed(span, ends, passed.last())?;
            if !passed.is_empty() {
                own.remove(0);
            }
            passed.append(&mut own);
        }
        let (Some(first), Some(last)) = (passed.first(), passed.last()) else {
            bail!("a spline has no span");
        };
        let places = passed.iter().flat_map(|own| [own.t; 2]);
        let knots = [first.t; 2].into_iter().chain(places).chain([last.t; 2]);
        let row = |place: usize| {
            let pole = |own: Vector3| [own.x, own.y, own.z];
            let [from, _] = first.curves[place];
            let [to, _] = last.curves[place];
            let between = passed.windows(2).flat_map(|ends| {
                let third = (ends[1].t - ends[0].t) / 3.0;
                let ([a, da], [b, db]) = (ends[0].curves[place], ends[1].curves[place]);
                [a + da.scale(third), b - db.scale(third)]
            });
            let all = std::iter::once(from).chain(between).chain([to]);
            all.map(pole).collect()
        };
        Ok((knots.collect(), (0..self.rows.len()).map(row).collect()))
    }

    /// Places on a span that are close enough together for curves of degree 3 between them
    fn followed(
        &self,
        span: usize,
        [from, to]: [f64; 2],
        previous: Option<&Passed>,
    ) -> Result<Vec<Passed>> {
        let mut start = self.at(span, from);
        if let Some(before) = previous {
            let mut rates = before.curves.iter().zip(&start.curves);
            ensure!(
                rates.all(|([_, a], [_, b])| (*a - *b).norm() <= BEND * a.norm().max(b.norm())),
                Unsupported(
                    "a free-form surface with weights bends sharply, use STEP for this part".into()
                )
            );
            // The shared knot emits the preceding endpoint and derivative.
            // Certify that same cubic, including the first interval of this span.
            start.clone_from(before);
        }
        for parts in SPLITS {
            let share = |part: usize| (to - from).mul_add(part as f64 / parts as f64, from);
            let passed = (0..=parts).map(|part| match part {
                0 => start.clone(),
                _ if part == parts => self.at(span, to),
                _ => self.at(span, share(part)),
            });
            let passed: Vec<Passed> = passed.collect();
            if passed.windows(2).all(|ends| self.off(span, ends) <= EVEN) {
                return Ok(passed);
            }
        }
        bail!(Unsupported(
            "no surface without weights is close enough to one with them, use STEP for this part"
                .into()
        ))
    }

    /// Bound the entire interval. For a rational curve N/W and a cubic C,
    /// the difference is (N - W C)/W. In Bernstein form it is a convex
    /// combination of the residual poles divided by their positive weights.
    fn off(&self, span: usize, ends: &[Passed]) -> f64 {
        let n = self.degree;
        let first = span - n;
        let third = (ends[1].t - ends[0].t) / 3.;
        let mut worst = 0.0_f64;
        for (row, ([a, da], [b, db])) in self
            .rows
            .iter()
            .zip(ends[0].curves.iter().zip(&ends[1].curves))
        {
            let cubic = [*a, *a + da.scale(third), *b - db.scale(third), *b];
            let mut residual = vec![(vector([0.; 3]), 0.); n + 4];
            // Evaluate the blossom with i copies of the right endpoint
            // to extract control i of the restricted homogeneous Bezier.
            for i in 0..=n {
                let mut work: Vec<_> = (first..=span)
                    .map(|j| {
                        let w = self.weights[j];
                        (vector(row[j]).scale(w), w)
                    })
                    .collect();
                for r in 1..=n {
                    let t = ends[usize::from(r > n - i)].t;
                    for j in (r..=n).rev() {
                        let lo = self.knots[first + j];
                        let hi = self.knots[span + 1 + j - r];
                        let u = (t - lo) / (hi - lo);
                        let (p, w) = work[j - 1];
                        let (q, v) = work[j];
                        work[j] = (p.scale(1. - u) + q.scale(u), w * (1. - u) + v * u);
                    }
                }
                let (pole, w) = work[n];
                // The common binomial divisor cancels between the two lanes.
                let choose = (1..=i).fold(1., |c, k| c * (n + 1 - k) as f64 / k as f64);
                for (j, coefficient) in [1., 3., 3., 1.].into_iter().enumerate() {
                    let factor = choose * coefficient;
                    let (delta, weight) = &mut residual[i + j];
                    *delta = *delta + (pole - cubic[j].scale(w)).scale(factor);
                    *weight += w * factor;
                }
            }
            for (delta, w) in residual {
                let error = delta.norm() / w;
                if !error.is_finite() {
                    return f64::INFINITY;
                }
                worst = worst.max(error);
            }
        }
        worst
    }

    fn at(&self, span: usize, t: f64) -> Passed {
        let first = span - self.degree;
        let shares = shares(self.degree, self.knots, span, t);
        let weights = &self.weights[first..=span];
        let (mut whole, mut rising) = (0.0, 0.0);
        for (&[share, rate], weight) in shares.iter().zip(weights) {
            whole += share * weight;
            rising += rate * weight;
        }
        let curves = self.rows.iter().map(|row| {
            let (mut at, mut along) = (vector([0.0; 3]), vector([0.0; 3]));
            for ((&[share, rate], weight), pole) in shares.iter().zip(weights).zip(&row[first..]) {
                let pole = vector(*pole).scale(*weight);
                at = at + pole.scale(share);
                along = along + pole.scale(rate);
            }
            let at = at.scale(1.0 / whole);
            [at, (along - at.scale(rising)).scale(1.0 / whole)]
        });
        Passed {
            t,
            curves: curves.collect(),
        }
    }
}

/// How much each pole of a span counts at a parameter, and how fast that changes
fn shares(degree: usize, knots: &[f64], span: usize, t: f64) -> Vec<[f64; 2]> {
    let mut all = vec![1.0];
    let mut below = Vec::new();
    for own in 1..=degree {
        below = all;
        all = vec![0.0; own + 1];
        for (place, share) in below.iter().enumerate() {
            let from = knots[span + 1 + place - own];
            let to = knots[span + 1 + place];
            let part = share / (to - from);
            all[place] += (to - t) * part;
            all[place + 1] += (t - from) * part;
        }
    }
    let rate = |place: usize| {
        let part = |place: usize| {
            let long = knots[span + 1 + place] - knots[span + 1 + place - degree];
            below[place] * degree as f64 / long
        };
        let gained = place.checked_sub(1).map_or(0.0, part);
        let lost = if place < degree { part(place) } else { 0.0 };
        gained - lost
    };
    let shares = all.iter().enumerate();
    shares.map(|(place, own)| [*own, rate(place)]).collect()
}

/// A smooth surface in cm
pub struct Smooth {
    surface: NurbsSurface,
    /// What it is stored as, from its sense to its last value
    stored: Vec<Token>,
}

impl Smooth {
    /// Reads a surface that has only its poles, if it is one
    pub fn read(entity: &[Token], revision: Revision) -> Result<Option<Self>> {
        let [Token::Base(sub), Token::Name(kind), head @ ..] = entity else {
            return Ok(None);
        };
        if sub != "spline" || kind != "surface" || entity.contains(&Token::Open) {
            return Ok(None);
        }
        let sense = head.get(3).ok_or_eyre("a surface has no sense")?;
        // no reference file shows how Fusion stores the weights, and it refused the likely form
        let own = Spline::read(entity)?.0.without_weights()?;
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
            revision.token(),
            Token::Choice(0),
        ];
        stored.extend(own.stored()?);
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
        let knots = stored_knots(own.knots().as_slice());
        entity.push(Token::Int((knots.len() / 2).try_into()?));
        entity.extend(knots);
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_small_tangent_jump_requires_refining_the_next_span() -> Result<()> {
        let curve = Weighted {
            degree: 1,
            knots: &[0., 0., 1., 2., 2.],
            weights: &[1.; 3],
            rows: &[vec![[0.; 3], [10., 0., 0.], [20., 9e-7, 0.]]],
        };
        let before = curve.at(1, 1.);
        assert!(curve.off(2, &[before.clone(), curve.at(2, 2.)]) > EVEN);
        let (knots, rows) = curve.even()?;
        let end = knots[6];
        assert!(end > 1. && end < 2.);
        assert_eq!(rows[0][3][1], 0.);
        assert!(curve.off(2, &[before, curve.at(2, end)]) <= EVEN);
        Ok(())
    }

    #[test]
    fn a_weighted_quarter_cylinder_is_unweighted_within_one_millionth_mm() -> Result<()> {
        let weight = std::f64::consts::FRAC_1_SQRT_2;
        let radius = 1.7;
        let s = Spline {
            degrees: vec![2, 1],
            knots: vec![vec![0., 0., 0., 1., 1., 1.], vec![0., 0., 1., 1.]],
            weights: Some(vec![1., weight, 1., 1., weight, 1.]),
            poles: [0., 2.3]
                .into_iter()
                .flat_map(|z| [[radius, 0., z], [radius, radius, z], [0., radius, z]])
                .collect(),
        };
        let mut entity = vec![
            Token::Base("spline".into()),
            Token::Name("surface".into()),
            Token::Ref(-1),
            Token::Int(0),
            Token::Ref(-1),
            Token::Is(true),
        ];
        entity.extend(s.stored()?);
        let smooth = Smooth::read(&entity, Revision::from(1))?.unwrap();
        assert!(smooth.stored.contains(&Token::Name("exact_spl_sur".into())));
        assert!(Spline::read(&smooth.stored)?.0.weights.is_none());
        for i in 0..=1024 {
            let t = f64::from(i) / 1024.;
            let a = (1. - t) * (1. - t);
            let b = 2. * weight * t * (1. - t);
            let c = t * t;
            let scale = radius / (a + b + c);
            let at = Point3::new(scale * (a + b), scale * (b + c), 2.3 * t);
            let got = nurbs_surface_point(Standard, &smooth.surface, t, t)
                .unwrap()
                .get();
            assert!(got.distance(at) <= super::super::super::tolerance::SPECK_CM);
        }
        Ok(())
    }
}
