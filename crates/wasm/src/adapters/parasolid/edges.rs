//! Exact edges of a solid, read back from the text that the STEP writer makes of it
//!
//! The writer recovers which curve every edge of a solid lies on, and only its text gives them out.
//! This reads that text and nothing else, so it knows no line that the writer does not write

use std::collections::HashMap;

use feruscad_files::{
    PartName, RoundFaces, StepChild, StepForm, StepGroup, StepPart, StepSchema, StepWriteError,
    write_step,
};
use feruscad_kernel::{
    Axis, CornerNumber, Direction, EdgeCurve, EdgeNumber, EdgeSpline, EdgeUse, FaceNumber, Painted,
    Placement, Surface, SurfaceSpline, TrimmedBody, TrimmedEdge, TrimmedFace, TrimmedSurface, V3,
};
use thiserror::Error;

/// Where the poles and the seam of a ball lie
#[derive(Clone, Copy, Debug)]
pub(super) struct BallFrame {
    pub x: V3,
    pub z: V3,
}

/// A body with its exact edges, and the faces around the outside and around each hollow
#[derive(Debug, Default)]
pub(super) struct EdgedBody {
    pub shape: TrimmedBody,
    pub shells: Vec<Vec<FaceNumber>>,
    pub balls: HashMap<FaceNumber, BallFrame>,
}

/// Why the edges of a solid stay unknown
#[derive(Debug, Error)]
pub enum EdgesError {
    /// The faces cannot be told from each other
    #[error(transparent)]
    Faces(#[from] StepWriteError),
    /// Too many flat faces for a boundary with edges
    #[error("the solid has too many flat faces for exact edges")]
    TooMany,
    /// Curved surfaces with borders that are only known as flat facets
    #[error("{0} curved surfaces have no exact borders. GLB and STL can still show them")]
    Facets(usize),
    /// The text has a line that this module does not know
    #[error("unknown boundary line #{0}")]
    Line(usize),
}

type Result<T> = std::result::Result<T, EdgesError>;

/// Recovers the exact edges of every separate body in a solid
pub(super) fn edged(part: &Painted) -> Result<Vec<EdgedBody>> {
    let group = StepGroup {
        children: vec![StepChild::Part(StepPart {
            name: PartName::default(),
            shape: part,
            places: vec![Placement::STILL],
        })],
        ..StepGroup::default()
    };
    let file = write_step(&group, RoundFaces::Exact, StepSchema::Ap242)?;
    if file.form != StepForm::Edges {
        return Err(EdgesError::TooMany);
    }
    if file.curved.facets > 0 {
        return Err(EdgesError::Facets(file.curved.facets));
    }
    let book = Book::new(file.text());
    (1..=book.0.len())
        .filter_map(|id| match book.kind(id) {
            "MANIFOLD_SOLID_BREP" => Some(book.body(id, false)),
            "BREP_WITH_VOIDS" => Some(book.body(id, true)),
            _ => None,
        })
        .collect()
}

#[derive(Debug)]
enum Value<'a> {
    Line(usize),
    Number(f64),
    Word(&'a str),
    List(Vec<Self>),
    /// Texts and marks that no shape needs
    Other,
}

/// The arguments of one name, of which a rational spline has several
struct Entity<'a> {
    id: usize,
    name: &'a str,
    values: Vec<Value<'a>>,
}

impl<'a> Entity<'a> {
    fn bad(&self) -> EdgesError {
        EdgesError::Line(self.id)
    }

    fn at(&self, i: usize) -> Result<&Value<'a>> {
        self.values.get(i).ok_or(self.bad())
    }

    fn line(&self, i: usize) -> Result<usize> {
        let &Value::Line(id) = self.at(i)? else {
            return Err(self.bad());
        };
        Ok(id)
    }

    fn number(&self, i: usize) -> Result<f64> {
        let &Value::Number(n) = self.at(i)? else {
            return Err(self.bad());
        };
        Ok(n)
    }

    fn degree(&self, i: usize) -> Result<usize> {
        let n = self.number(i)?;
        if (1.0..=25.0).contains(&n) {
            Ok(n as usize)
        } else {
            Err(self.bad())
        }
    }

    fn is_true(&self, i: usize) -> Result<bool> {
        match self.at(i)? {
            Value::Word(".T.") => Ok(true),
            Value::Word(".F.") => Ok(false),
            _ => Err(self.bad()),
        }
    }

    fn list(&self, i: usize) -> Result<&[Value<'a>]> {
        let Value::List(all) = self.at(i)? else {
            return Err(self.bad());
        };
        Ok(all)
    }

    fn lines(&self, i: usize) -> Result<Vec<usize>> {
        self.each_line(self.list(i)?)
    }

    fn each_line(&self, all: &[Value]) -> Result<Vec<usize>> {
        let ids = all.iter().map(|v| match v {
            &Value::Line(id) => Ok(id),
            _ => Err(self.bad()),
        });
        ids.collect()
    }

    fn numbers(&self, all: &[Value]) -> Result<Vec<f64>> {
        let numbers = all.iter().map(|v| match v {
            &Value::Number(n) => Ok(n),
            _ => Err(self.bad()),
        });
        numbers.collect()
    }

    fn rows<T>(&self, i: usize, row: impl Fn(&[Value]) -> Result<T>) -> Result<Vec<T>> {
        let rows = self.list(i)?.iter().map(|v| match v {
            Value::List(all) => row(all),
            _ => Err(self.bad()),
        });
        rows.collect()
    }

    /// Every knot as often as it counts
    fn knots(&self, counts: usize, values: usize) -> Result<Vec<f64>> {
        let counts = self.numbers(self.list(counts)?)?;
        let values = self.numbers(self.list(values)?)?;
        // no knot of a spline that the kernel has repeats more often than this
        if counts.len() != values.len() || counts.iter().any(|n| !(1.0..=26.0).contains(n)) {
            return Err(self.bad());
        }
        let knots = values.into_iter().zip(counts);
        Ok(knots
            .flat_map(|(value, count)| std::iter::repeat_n(value, count as usize))
            .collect())
    }
}

struct Scanner<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Scanner<'a> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn while_in(&mut self, own: impl Fn(u8) -> bool) -> &'a str {
        let start = self.at;
        while self.peek().is_some_and(&own) {
            self.at += 1;
        }
        &self.text[start..self.at]
    }

    fn name(&mut self) -> &'a str {
        self.while_in(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    }

    /// The values up to the closing bracket, starting on the opening one
    fn list(&mut self) -> Option<Vec<Value<'a>>> {
        if self.peek()? != b'(' {
            return None;
        }
        self.at += 1;
        let mut all = Vec::new();
        loop {
            match self.peek()? {
                b')' => {
                    self.at += 1;
                    return Some(all);
                }
                b',' => self.at += 1,
                b'(' => all.push(Value::List(self.list()?)),
                b'#' => {
                    self.at += 1;
                    let digits = self.while_in(|b| b.is_ascii_digit());
                    all.push(Value::Line(digits.parse().ok()?));
                }
                b'\'' => {
                    // a quote inside a text is doubled, which reads as two texts here
                    self.at += 1;
                    self.while_in(|b| b != b'\'');
                    self.at += 1;
                    all.push(Value::Other);
                }
                b'.' => {
                    let start = self.at;
                    self.at += 1;
                    self.while_in(|b| b != b'.');
                    self.at += 1;
                    all.push(Value::Word(self.text.get(start..self.at)?));
                }
                b'0'..=b'9' | b'-' => {
                    let digits = self
                        .while_in(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'E'));
                    all.push(Value::Number(digits.parse().ok()?));
                }
                b'*' | b'$' => {
                    self.at += 1;
                    all.push(Value::Other);
                }
                _ => return None,
            }
        }
    }
}

/// The text behind the `=` of every line, by its number less one
struct Book<'a>(Vec<&'a str>);

impl<'a> Book<'a> {
    fn new(text: &'a str) -> Self {
        // the writer numbers its lines from 1 without a gap, and gives each a line of its own
        let lines = text.lines().filter(|l| l.starts_with('#'));
        Self(
            lines
                .filter_map(|l| Some(l.split_once('=')?.1.trim_end_matches(';')))
                .collect(),
        )
    }

    fn text(&self, id: usize) -> Result<&'a str> {
        let row = id.checked_sub(1).ok_or(EdgesError::Line(id))?;
        self.0.get(row).copied().ok_or(EdgesError::Line(id))
    }

    fn kind(&self, id: usize) -> &'a str {
        let text = self.text(id).unwrap_or_default();
        text.split_once('(').map_or("", |(name, _)| name)
    }

    fn entity(&self, id: usize) -> Result<Entity<'a>> {
        let mut scan = Scanner {
            text: self.text(id)?,
            at: 0,
        };
        let name = scan.name();
        let values = scan.list().ok_or(EdgesError::Line(id))?;
        Ok(Entity { id, name, values })
    }

    /// A line with one of these names
    fn known(&self, id: usize, name: &str) -> Result<Entity<'a>> {
        let entity = self.entity(id)?;
        if entity.name == name {
            Ok(entity)
        } else {
            Err(entity.bad())
        }
    }

    /// The parts of a line that is in brackets as a whole
    fn several(&self, id: usize) -> Result<HashMap<&'a str, Entity<'a>>> {
        let text = self.text(id)?;
        let inner = text
            .strip_prefix('(')
            .and_then(|t| t.strip_suffix(')'))
            .ok_or(EdgesError::Line(id))?;
        let mut scan = Scanner { text: inner, at: 0 };
        let mut parts = HashMap::new();
        while scan.peek().is_some() {
            let name = scan.name();
            let values = scan.list().ok_or(EdgesError::Line(id))?;
            parts.insert(name, Entity { id, name, values });
        }
        Ok(parts)
    }

    fn triple(&self, id: usize, name: &str) -> Result<V3> {
        let entity = self.known(id, name)?;
        let numbers = entity.numbers(entity.list(1)?)?;
        let [x, y, z] = numbers[..] else {
            return Err(entity.bad());
        };
        Ok(V3 { x, y, z })
    }

    fn point(&self, id: usize) -> Result<V3> {
        self.triple(id, "CARTESIAN_POINT")
    }

    fn points(&self, ids: &[usize]) -> Result<Vec<V3>> {
        ids.iter().map(|&id| self.point(id)).collect()
    }

    fn frame(&self, id: usize) -> Result<Frame> {
        let entity = self.known(id, "AXIS2_PLACEMENT_3D")?;
        let z = self.triple(entity.line(2)?, "DIRECTION")?.unit();
        let x = self.triple(entity.line(3)?, "DIRECTION")?;
        Ok(Frame {
            at: self.point(entity.line(1)?)?,
            // the digits of the text leave the two a little off a right angle
            x: (x - z * x.dot(z)).unit(),
            z,
        })
    }

    fn body(&self, id: usize, has_hollows: bool) -> Result<EdgedBody> {
        let entity = self.entity(id)?;
        let mut made = Building {
            book: self,
            body: EdgedBody::default(),
            corners: HashMap::new(),
            edges: HashMap::new(),
        };
        made.shell(entity.line(1)?, false)?;
        if has_hollows {
            for turned in entity.lines(2)? {
                let turned = self.known(turned, "ORIENTED_CLOSED_SHELL")?;
                made.shell(turned.line(2)?, true)?;
            }
        }
        Ok(made.body)
    }

    fn curve(&self, id: usize) -> Result<EdgeCurve> {
        if self.kind(id).is_empty() {
            return self.rational_curve(id);
        }
        let entity = self.entity(id)?;
        let axes = |long: usize, short: usize| {
            let frame = self.frame(entity.line(1)?)?;
            let y = frame.z.cross(frame.x);
            Ok::<_, EdgesError>((
                frame.at,
                frame.x * entity.number(long)?,
                y * entity.number(short)?,
            ))
        };
        Ok(match entity.name {
            "LINE" => EdgeCurve::Line,
            "CIRCLE" => {
                let (center, x, y) = axes(2, 2)?;
                EdgeCurve::Ellipse { center, x, y }
            }
            "ELLIPSE" => {
                let (center, x, y) = axes(2, 3)?;
                EdgeCurve::Ellipse { center, x, y }
            }
            "HYPERBOLA" => {
                let (center, x, y) = axes(2, 3)?;
                EdgeCurve::Hyperbola { center, x, y }
            }
            "SEAM_CURVE" => return self.curve(entity.line(1)?),
            "B_SPLINE_CURVE_WITH_KNOTS" => {
                let controls = self.points(&entity.lines(2)?)?;
                let spline = EdgeSpline::new(entity.degree(1)?, controls, &entity.knots(6, 7)?);
                EdgeCurve::Spline(spline.map_err(|_| entity.bad())?)
            }
            _ => return Err(entity.bad()),
        })
    }

    fn rational_curve(&self, id: usize) -> Result<EdgeCurve> {
        let bad = || EdgesError::Line(id);
        let parts = self.several(id)?;
        let part = |name| parts.get(name).ok_or_else(bad);
        let (net, knots) = (
            part("B_SPLINE_CURVE")?,
            part("B_SPLINE_CURVE_WITH_KNOTS")?.knots(0, 1)?,
        );
        let weights = part("RATIONAL_B_SPLINE_CURVE")?;
        let weights = weights.numbers(weights.list(0)?)?;
        let controls = self.points(&net.lines(1)?)?;
        let spline = EdgeSpline::weighted(net.degree(0)?, controls, &knots, &weights);
        Ok(EdgeCurve::Spline(spline.map_err(|_| bad())?))
    }

    /// The surface with whether its own normal leads out of the material, and the frame of a ball
    fn surface(&self, id: usize, outward: bool) -> Result<(TrimmedSurface, Option<BallFrame>)> {
        if self.kind(id).is_empty() {
            let spline = self.rational_surface(id)?;
            return Ok((TrimmedSurface::Spline { spline, outward }, None));
        }
        let entity = self.entity(id)?;
        if entity.name == "B_SPLINE_SURFACE_WITH_KNOTS" {
            let rows = entity.rows(3, |row| self.points(&entity.each_line(row)?))?;
            let degrees = [entity.degree(1)?, entity.degree(2)?];
            let (u, v) = (entity.knots(8, 10)?, entity.knots(9, 11)?);
            let spline = SurfaceSpline::new(degrees, &rows, &u, &v).map_err(|_| entity.bad())?;
            return Ok((TrimmedSurface::Spline { spline, outward }, None));
        }
        let frame = self.frame(entity.line(1)?)?;
        let way = |v: V3| Direction::new(v).map_err(|_| entity.bad());
        let axis = Axis {
            through: frame.at,
            direction: way(frame.z)?,
        };
        let hollow = !outward;
        let mut ball = None;
        let plain = match entity.name {
            "PLANE" => Surface::Flat {
                through: frame.at,
                outward: way(if outward { frame.z } else { frame.z * -1.0 })?,
            },
            "CYLINDRICAL_SURFACE" => Surface::Cylinder {
                axis,
                radius: entity.number(2)?,
                hollow,
            },
            "CONICAL_SURFACE" => {
                let (radius, angle) = (entity.number(2)?, entity.number(3)?);
                Surface::Cone {
                    axis: Axis {
                        through: frame.at - frame.z * (radius / feruscad_kernel::trig::tan(angle)),
                        ..axis
                    },
                    degrees: angle.to_degrees(),
                    hollow,
                }
            }
            "SPHERICAL_SURFACE" => {
                ball = Some(BallFrame {
                    x: frame.x,
                    z: frame.z,
                });
                Surface::Sphere {
                    center: frame.at,
                    radius: entity.number(2)?,
                    hollow,
                }
            }
            "TOROIDAL_SURFACE" | "DEGENERATE_TOROIDAL_SURFACE" => Surface::Torus {
                axis,
                ring_radius: entity.number(2)?,
                tube_radius: entity.number(3)?,
                hollow,
            },
            _ => return Err(entity.bad()),
        };
        Ok((TrimmedSurface::Plain(plain), ball))
    }

    fn rational_surface(&self, id: usize) -> Result<SurfaceSpline> {
        let bad = || EdgesError::Line(id);
        let parts = self.several(id)?;
        let part = |name| parts.get(name).ok_or_else(bad);
        let net = part("B_SPLINE_SURFACE")?;
        let rows = net.rows(2, |row| self.points(&net.each_line(row)?))?;
        let knots = part("B_SPLINE_SURFACE_WITH_KNOTS")?;
        let (u, v) = (knots.knots(0, 2)?, knots.knots(1, 3)?);
        let weights = part("RATIONAL_B_SPLINE_SURFACE")?;
        let weights = weights.rows(0, |row| weights.numbers(row))?.concat();
        let degrees = [net.degree(0)?, net.degree(1)?];
        SurfaceSpline::weighted(degrees, &rows, &u, &v, &weights).map_err(|_| bad())
    }
}

struct Frame {
    at: V3,
    x: V3,
    z: V3,
}

struct Building<'a> {
    book: &'a Book<'a>,
    body: EdgedBody,
    corners: HashMap<usize, CornerNumber>,
    edges: HashMap<usize, EdgeNumber>,
}

impl Building<'_> {
    /// The faces of a hollow point out of it in the text, and out of the material here
    fn shell(&mut self, id: usize, is_hollow: bool) -> Result<()> {
        let shell = self.book.known(id, "CLOSED_SHELL")?;
        let mut own = Vec::new();
        for face in shell.lines(1)? {
            own.push(self.face(face, is_hollow)?);
        }
        self.body.shells.push(own);
        Ok(())
    }

    fn face(&mut self, id: usize, is_hollow: bool) -> Result<FaceNumber> {
        let face = self.book.known(id, "ADVANCED_FACE")?;
        let mut outlines = Vec::new();
        for bound in face.lines(1)? {
            let bound = self.book.entity(bound)?;
            let around = self.book.entity(bound.line(1)?)?;
            match around.name {
                // a point on a whole ball or ring, which needs no outline
                "VERTEX_LOOP" => {}
                "EDGE_LOOP" => {
                    let mut uses = Vec::new();
                    for used in around.lines(1)? {
                        let used = self.book.known(used, "ORIENTED_EDGE")?;
                        uses.push(EdgeUse {
                            edge: self.edge(used.line(3)?)?,
                            forward: used.is_true(4)?,
                        });
                    }
                    if is_hollow {
                        uses = uses.into_iter().rev().map(EdgeUse::turned).collect();
                    }
                    outlines.push(uses);
                }
                _ => return Err(around.bad()),
            }
        }
        let outward = face.is_true(3)? != is_hollow;
        let (surface, ball) = self.book.surface(face.line(2)?, outward)?;
        let number = self.body.shape.faces.push(TrimmedFace {
            surface,
            outlines,
            is_open_side: false,
        });
        self.body.balls.extend(ball.map(|frame| (number, frame)));
        Ok(number)
    }

    fn edge(&mut self, id: usize) -> Result<EdgeNumber> {
        if let Some(&known) = self.edges.get(&id) {
            return Ok(known);
        }
        let edge = self.book.known(id, "EDGE_CURVE")?;
        let made = TrimmedEdge {
            from: self.corner(edge.line(1)?)?,
            to: self.corner(edge.line(2)?)?,
            curve: self.book.curve(edge.line(3)?)?,
            reversed: !edge.is_true(4)?,
        };
        let number = self.body.shape.edges.push(made);
        self.edges.insert(id, number);
        Ok(number)
    }

    fn corner(&mut self, id: usize) -> Result<CornerNumber> {
        if let Some(&known) = self.corners.get(&id) {
            return Ok(known);
        }
        let place = self
            .book
            .point(self.book.known(id, "VERTEX_POINT")?.line(1)?)?;
        let number = self.body.shape.corners.push(place);
        self.corners.insert(id, number);
        Ok(number)
    }
}
