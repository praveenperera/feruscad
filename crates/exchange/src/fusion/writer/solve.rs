//! Moves the points of a sketch until its rules hold for the sizes of today

mod groups;

use std::collections::BTreeMap;

use eyre::{OptionExt, Result, bail, ensure, eyre};
use feruscad_kernel::{Pin, Sketch as Solver, SketchRule, V2, v2};

use super::recipe::{Along, Curve, CurveId, Part, PointId, Recipe, Rule, Size, Sketch};
use groups::groups;

/// Half a turn, in degrees
const HALF: f64 = 180.0;

/// A quarter of a turn
const SQUARE: f64 = 90.0;

/// The sketch with every point where its rules want it for the sizes of a recipe, starting from the
/// places now. Fails when the rules leave anything open, as a guess would then stand in for what a
/// person meant
pub fn solved(sketch: &Sketch, sizes: &Recipe) -> Result<Sketch> {
    let arcs = threaded(sketch);
    if arcs.is_empty() {
        return settled(sketch, sizes);
    }
    settled(&centered(sketch, &arcs, sizes)?, sizes)
}

/// An arc whose center follows from three places on it
struct Threaded {
    center: PointId,
    through: [PointId; 3],
}

fn threaded(sketch: &Sketch) -> Vec<Threaded> {
    let found = sketch.all_rules().iter().filter_map(|rule| {
        let Rule::Coincident(Part::Point(middle), Part::Curve(arc)) = *rule else {
            return None;
        };
        let Curve::Arc { center, start, end } = sketch.curve_of(arc) else {
            return None;
        };
        Some(Threaded {
            center,
            through: [start, middle, end],
        })
    });
    found.collect()
}

/// The sketch with better guesses for the centers of flat arcs, which are far away from the places
/// that they follow from. The rest of the sketch is solved for these places first
fn centered(sketch: &Sketch, arcs: &[Threaded], sizes: &Recipe) -> Result<Sketch> {
    let mut work = Work::new(sketch, sketch.points().map(|(point, _)| point));
    work.arcs(|center| arcs.iter().all(|arc| arc.center != center))?;
    for &rule in sketch.all_rules() {
        let is_of_arc = match rule {
            Rule::Coincident(_, Part::Curve(curve)) | Rule::Radius(curve, _) => {
                matches!(sketch.curve_of(curve), Curve::Arc { .. })
            }
            _ => false,
        };
        if !is_of_arc {
            work.require(rule, sizes, &mut Vec::new())?;
        }
    }
    let places = work
        .solver
        .solve()
        .map_err(|e| eyre!("the places of the sketch have no solution: {e}"))?;
    let place = |point: PointId| {
        let at = places.place(work.point(point)?.0)?;
        Ok::<_, eyre::Report>([at.x, at.y])
    };
    sketch.moved(
        |point| {
            let Some(arc) = arcs.iter().find(|arc| arc.center == point) else {
                return place(point);
            };
            let [a, b, c] = arc.through.map(place);
            let center = middle_of([a?, b?, c?]);
            ensure!(
                center.iter().all(|own| own.is_finite()),
                "three places of an arc lie on a line"
            );
            Ok(center)
        },
        |circle| match sketch.curve_of(circle) {
            Curve::Circle { radius, .. } => Ok(radius),
            _ => bail!("only a circle has a radius"),
        },
    )
}

/// The middle of the circle through three places
pub fn middle_of([[ax, ay], [bx, by], [cx, cy]]: [[f64; 2]; 3]) -> [f64; 2] {
    let (bx, by, cx, cy) = (bx - ax, by - ay, cx - ax, cy - ay);
    let twice = 2.0 * (bx * cy - by * cx);
    let (b, c) = (bx * bx + by * by, cx * cx + cy * cy);
    [
        ax + (cy * b - by * c) / twice,
        ay + (bx * c - cx * b) / twice,
    ]
}

fn settled(sketch: &Sketch, sizes: &Recipe) -> Result<Sketch> {
    let mut radii = Vec::new();
    let mut settled = BTreeMap::new();
    let mut freedom = 0;
    for group in groups(sketch) {
        let mut work = Work::new(sketch, group.points.iter().copied());
        work.arcs(|center| group.points.contains(&center))?;
        for rule in group.rules {
            work.require(rule, sizes, &mut radii)?;
        }
        let places = work
            .solver
            .solve()
            .map_err(|e| eyre!("the sketch has no solution: {e}"))?;
        freedom += places.freedom();
        for (point, pin) in work.pins {
            let place = places.place(pin)?;
            settled.insert(point, [place.x, place.y].map(tidy));
        }
    }
    ensure!(
        freedom == 0,
        "the rules of the sketch leave {freedom} ways to move"
    );
    sketch.moved(
        |point| {
            let place = settled.get(&point).copied();
            place.ok_or_eyre("a point has no place")
        },
        |circle| {
            let found = radii.iter().find(|(of, _)| *of == circle);
            Ok(found.ok_or_eyre("a circle has no rule for its size")?.1)
        },
    )
}

/// Takes the noise of the solver off, which is far below any size that counts
fn tidy(mm: f64) -> f64 {
    let round = (mm * 1e6).round() / 1e6;
    if (round - mm).abs() < 1e-10 {
        round
    } else {
        mm
    }
}

struct Work<'a> {
    sketch: &'a Sketch,
    solver: Solver,
    /// The points that it moves
    pins: BTreeMap<PointId, Pin>,
    origin: Option<Pin>,
}

impl<'a> Work<'a> {
    fn new(sketch: &'a Sketch, points: impl Iterator<Item = PointId>) -> Self {
        let mut solver = Solver::new();
        let pins = points.map(|point| {
            let [x, y] = sketch.place(point);
            (point, solver.pin(v2(x, y)))
        });
        let pins = pins.collect();
        Self {
            sketch,
            solver,
            pins,
            origin: None,
        }
    }

    /// Both ends of an arc are as far from its center, for the centers that count
    fn arcs(&mut self, counts: impl Fn(PointId) -> bool) -> Result<()> {
        for (_, curve) in self.sketch.curves() {
            if let Curve::Arc { center, start, end } = curve
                && counts(center)
            {
                let (center, _) = self.point(center)?;
                let [(a, _), (b, _)] = [self.point(start)?, self.point(end)?];
                self.as_far([center, a], [center, b]);
            }
        }
        Ok(())
    }

    fn origin(&mut self) -> Pin {
        let solver = &mut self.solver;
        *self.origin.get_or_insert_with(|| {
            let place = v2(0.0, 0.0);
            let pin = solver.pin(place);
            solver.require(SketchRule::At { pin, place });
            pin
        })
    }

    fn ends(&self, line: CurveId) -> Result<[(Pin, V2); 2]> {
        match self.sketch.curve_of(line) {
            Curve::Line { start, end } => Ok([self.point(start)?, self.point(end)?]),
            other => bail!("{other:?} is no line"),
        }
    }

    fn point(&self, point: PointId) -> Result<(Pin, V2)> {
        let [x, y] = self.sketch.place(point);
        let pin = self.pins.get(&point);
        let pin = pin.ok_or_eyre("a rule is about a point of another group")?;
        Ok((*pin, v2(x, y)))
    }

    fn part(&mut self, part: Part) -> Result<(Pin, V2)> {
        match part {
            Part::Origin => Ok((self.origin(), v2(0.0, 0.0))),
            Part::Point(point) => self.point(point),
            // a line stands for one of its points where the other side of the rule is parallel
            Part::Curve(line) => Ok(self.ends(line)?[0]),
        }
    }

    /// Two points in one place
    fn meet(&mut self, a: Pin, b: Pin) {
        self.solver.require(SketchRule::Horizontal { a, b });
        self.solver.require(SketchRule::Vertical { a, b });
    }

    /// Two pairs of points with one distance
    fn as_far(&mut self, [a, b]: [Pin; 2], [c, d]: [Pin; 2]) {
        self.solver.require(SketchRule::EqualLength { a, b, c, d });
    }

    /// The pins of a line from its start to its end
    fn line(&self, line: CurveId) -> Result<[Pin; 2]> {
        Ok(self.ends(line)?.map(|(pin, _)| pin))
    }

    /// The angle from one line to another, counterclockwise
    fn turn(&mut self, from: CurveId, to: CurveId, degrees: f64) -> Result<()> {
        let ([a, b], [c, d]) = (self.line(from)?, self.line(to)?);
        let rule = SketchRule::Angle {
            a,
            b,
            c,
            d,
            degrees,
        };
        self.solver.require(rule);
        Ok(())
    }

    /// Whether two lines run the same way now, and the sine of the angle between them
    fn sense(&self, from: CurveId, to: CurveId) -> Result<[f64; 2]> {
        let [a, b] = [from, to].map(|line| self.ends(line));
        let [a, b] = [a?, b?].map(|ends| ends[1].1 - ends[0].1);
        Ok([a.dot(b), a.cross(b)])
    }

    fn require(
        &mut self,
        rule: Rule,
        sizes: &Recipe,
        radii: &mut Vec<(CurveId, Size)>,
    ) -> Result<()> {
        match rule {
            Rule::Coincident(a, Part::Curve(curve)) => {
                let (pin, _) = self.part(a)?;
                if let Curve::Arc { center, start, .. } = self.sketch.curve_of(curve) {
                    let [(center, _), (start, _)] = [self.point(center)?, self.point(start)?];
                    self.as_far([center, start], [center, pin]);
                } else {
                    let [(a, _), (b, _)] = self.ends(curve)?;
                    self.solver.require(SketchRule::OnLine { pin, a, b });
                }
            }
            Rule::Coincident(a, b) => {
                let [(a, _), (b, _)] = [self.part(a)?, self.part(b)?];
                self.meet(a, b);
            }
            Rule::Level(a, b) => {
                let [(a, _), (b, _)] = [self.part(a)?, self.part(b)?];
                self.solver.require(SketchRule::Horizontal { a, b });
            }
            Rule::Plumb(a, b) => {
                let [(a, _), (b, _)] = [self.part(a)?, self.part(b)?];
                self.solver.require(SketchRule::Vertical { a, b });
            }
            Rule::Parallel(a, b) => {
                let [along, _] = self.sense(a, b)?;
                self.turn(a, b, if along < 0.0 { HALF } else { 0.0 })?;
            }
            Rule::Perpendicular(a, b) => {
                let [_, side] = self.sense(a, b)?;
                self.turn(a, b, SQUARE.copysign(side))?;
            }
            Rule::SameLength(a, b) => {
                let (a, b) = (self.line(a)?, self.line(b)?);
                self.as_far(a, b);
            }
            Rule::Angle(from, to, id) => self.turn(from, to, sizes.angle(id)?)?,
            Rule::Horizontal(line) => {
                let [(a, _), (b, _)] = self.ends(line)?;
                self.solver.require(SketchRule::Horizontal { a, b });
            }
            Rule::Vertical(line) => {
                let [(a, _), (b, _)] = self.ends(line)?;
                self.solver.require(SketchRule::Vertical { a, b });
            }
            Rule::Radius(round, id) => {
                let radius = sizes.length(id)?;
                if let Curve::Arc { center, start, .. } = self.sketch.curve_of(round) {
                    let [(a, _), (b, _)] = [self.point(center)?, self.point(start)?];
                    let length = radius.mm();
                    self.solver.require(SketchRule::Distance { a, b, length });
                } else {
                    radii.push((round, radius));
                }
            }
            Rule::Distance(a, b, along, id) => {
                let (from, to) = (self.part(a)?, self.part(b)?);
                let length = sizes.length(id)?.mm();
                let (a, b) = match (a, along) {
                    (Part::Curve(line), Along::Shortest) => {
                        let ends = self.ends(line)?;
                        let way = ends[1].1 - ends[0].1;
                        let along = (to.1 - from.1).dot(way) / way.dot(way);
                        let foot = from.1 + way * along;
                        let pin = self.solver.pin(foot);
                        let [(a, _), (b, _)] = ends;
                        self.solver.require(SketchRule::OnLine { pin, a, b });
                        self.square(ends, (pin, foot), to);
                        (pin, to.0)
                    }
                    (_, Along::Shortest) => (from.0, to.0),
                    (_, Along::X) => {
                        let guess = v2(to.1.x, from.1.y);
                        (from.0, self.corner(guess, from.0, to.0))
                    }
                    (_, Along::Y) => {
                        let guess = v2(from.1.x, to.1.y);
                        (from.0, self.corner(guess, to.0, from.0))
                    }
                };
                self.solver.require(SketchRule::Distance { a, b, length });
            }
        }
        Ok(())
    }

    /// A point level with one and straight above or below another
    fn corner(&mut self, guess: V2, level: Pin, above: Pin) -> Pin {
        let pin = self.solver.pin(guess);
        self.solver
            .require(SketchRule::Horizontal { a: pin, b: level });
        self.solver
            .require(SketchRule::Vertical { a: pin, b: above });
        pin
    }

    /// The way from `foot` to `to` is square to the line, on the side where it is now
    fn square(&mut self, line: [(Pin, V2); 2], foot: (Pin, V2), to: (Pin, V2)) {
        let side = (line[1].1 - line[0].1).cross(to.1 - foot.1);
        self.solver.require(SketchRule::Angle {
            a: line[0].0,
            b: line[1].0,
            c: foot.0,
            d: to.0,
            degrees: SQUARE.copysign(side),
        });
    }
}
