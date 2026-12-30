//! Moves the points of a sketch until its rules hold for the sizes of today

use eyre::{OptionExt, Result, bail, ensure, eyre};
use feruscad_kernel::{Pin, Sketch as Solver, SketchRule, V2, v2};

use super::recipe::{Along, Curve, CurveId, Part, PointId, Recipe, Rule, Size, Sketch};

/// Half a turn, in degrees
const HALF: f64 = 180.0;

/// A quarter of a turn
const SQUARE: f64 = 90.0;

/// The sketch with every point where its rules want it for the sizes of a recipe, starting from the
/// places now. Fails when the rules leave anything open, as a guess would then stand in for what a
/// person meant
pub fn solved(sketch: &Sketch, sizes: &Recipe) -> Result<Sketch> {
    let mut work = Work {
        sketch,
        solver: Solver::new(),
        pins: Vec::new(),
        origin: None,
    };
    for (_, [x, y]) in sketch.points() {
        let pin = work.solver.pin(v2(x, y));
        work.pins.push(pin);
    }
    for (_, curve) in sketch.curves() {
        if let Curve::Arc { center, start, end } = curve {
            let [center, a, b] = [center, start, end].map(|point| work.point(point).0);
            work.as_far([center, a], [center, b]);
        }
    }
    let mut radii = Vec::new();
    for &rule in sketch.all_rules() {
        work.require(rule, sizes, &mut radii)?;
    }
    let places = work
        .solver
        .solve()
        .map_err(|e| eyre!("the sketch has no solution: {e}"))?;
    ensure!(
        places.freedom() == 0,
        "the rules of the sketch leave {} ways to move",
        places.freedom()
    );
    sketch.moved(
        |point| {
            let place = places.place(work.pins[point.index()])?;
            Ok([place.x, place.y].map(tidy))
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
    pins: Vec<Pin>,
    origin: Option<Pin>,
}

impl Work<'_> {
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
            Curve::Line { start, end } => Ok([start, end].map(|p| self.point(p))),
            other => bail!("{other:?} is no line"),
        }
    }

    fn point(&self, point: PointId) -> (Pin, V2) {
        let [x, y] = self.sketch.place(point);
        (self.pins[point.index()], v2(x, y))
    }

    fn part(&mut self, part: Part) -> Result<(Pin, V2)> {
        match part {
            Part::Origin => Ok((self.origin(), v2(0.0, 0.0))),
            Part::Point(point) => Ok(self.point(point)),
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
                    let [center, start] = [center, start].map(|point| self.point(point).0);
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
                    let [a, b] = [center, start].map(|point| self.point(point).0);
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
