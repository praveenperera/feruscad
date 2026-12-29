//! A curved cable channel in pieces that a bed can hold

use feruscad::{
    Angle, Design, Dim, Direction, Dovetails, Joint, Length, Move, ParamScope, Part, Path, Pins,
    Plane, Point3, Printer, Result, Seam, Solid, degrees, mm, polar,
};

use crate::{Inputs, Model};

/// A cable channel that follows a round table, longer than any common print bed
#[derive(Clone, Copy, Debug)]
pub struct Channel {
    /// Of the middle line
    pub radius: Length,
    /// How far the channel goes around
    pub turn: Angle,
    /// Outside
    pub width: Length,
    /// Outside
    pub height: Length,
    /// Of the floor
    pub floor: Length,
    /// Of both walls
    pub wall: Length,
    /// Dovetails in place of pins
    pub tails: bool,
}

/// Dim has no trigonometric operators. Up to 46 degrees, the first omitted
/// terms of the sine and cosine series are below 4e-18.
fn sin_cos(angle: Dim<Angle>) -> (Dim<f64>, Dim<f64>) {
    let x = angle / degrees(180.0) * std::f64::consts::PI;
    let square = &x * &x;
    let series = |offset| {
        (1..=8).rev().fold(Dim::fixed(1.0), |sum, i| {
            let n = f64::from(2 * i + offset);
            Dim::fixed(1.0) - sum * &square / (n * (n - 1.0))
        })
    };
    (x * series(1), series(0))
}

/// How many screws hold the channel
const SCREWS: usize = 7;

impl Channel {
    /// A part of a ring between two heights
    ///
    /// One that starts above the floor cuts, so it sticks out at the ends and the top
    fn sector(&self, inner: Length, outer: Length, from: Length) -> Result<Solid> {
        let over = if from > Length::ZERO { 1.0 } else { 0.0 };
        let half = self.turn / 2.0 + degrees(over);
        Path::start(polar(inner, -half))?
            .line(polar(outer, -half))?
            .arc((outer, Length::ZERO), polar(outer, half))?
            .line(polar(inner, half))?
            .arc((inner, Length::ZERO), polar(inner, -half))?
            .close()?
            .drawing()
            .extrude(self.height - from + mm(over))?
            .moved((Length::ZERO, Length::ZERO, from))
    }

    /// The channel in one piece
    pub fn whole(&self) -> Result<Solid> {
        let (inner, outer) = (
            self.radius - self.width / 2.0,
            self.radius + self.width / 2.0,
        );
        let room = self.sector(inner + self.wall, outer - self.wall, self.floor)?;
        let mut whole = self.sector(inner, outer, Length::ZERO)?.cut(&room)?;
        // screw holes in the floor, wherever they come to lie beside a cut
        for i in 0..SCREWS {
            let along = (i as f64 + 0.5) / SCREWS as f64 - 0.5;
            let at = polar(self.radius, self.turn * along);
            let hole = Solid::cylinder(
                mm(2.5),
                3.0 * self.floor,
                Point3::new(at.x, at.y, -self.floor),
            )?;
            whole = whole.cut(&hole)?;
        }
        Ok(whole)
    }
}

impl Model for Channel {
    const NAME: &str = "channel";

    fn read(inputs: &mut Inputs) -> Result<Self> {
        Ok(Self {
            radius: inputs.length("radius", mm(550.0), mm(200.0)..=mm(900.0))?,
            turn: inputs.angle("turn", degrees(64.0), degrees(20.0)..=degrees(90.0))?,
            width: inputs.length("width", mm(60.0), mm(40.0)..=mm(120.0))?,
            height: inputs.length("height", mm(35.0), mm(15.0)..=mm(80.0))?,
            floor: inputs.length("floor", mm(10.0), mm(2.0)..=mm(20.0))?,
            wall: inputs.length("wall", mm(4.0), mm(2.0)..=mm(10.0))?,
            tails: inputs.switch("tails")?,
        })
    }

    fn build(&self, printer: &Printer) -> Result<Design> {
        self.design_for(printer, &self.whole()?)
    }
}

impl Channel {
    /// The whole channel remains editable. Print seams are chosen for the current bed.
    pub fn parametric(&self, printer: &Printer) -> Result<Design> {
        let mut scope = ParamScope::new();
        let radius = scope.declare("radius", self.radius, mm(200.0)..=mm(900.0))?;
        let turn = scope.declare("turn", self.turn, degrees(20.0)..=degrees(90.0))?;
        let width = scope.declare("width", self.width, mm(40.0)..=mm(120.0))?;
        let height = scope.declare("height", self.height, mm(15.0)..=mm(80.0))?;
        let floor = scope.declare("floor", self.floor, mm(2.0)..=mm(20.0))?;
        let wall = scope.declare("wall", self.wall, mm(2.0)..=mm(10.0))?;

        let sector = |span: Dim<Length>, from: Dim<Length>, over: f64| {
            let inner = &radius - &span / 2.0;
            let outer = &radius + span / 2.0;
            let (sin, cos) = sin_cos(&turn / 2.0 + degrees(over));
            let start = (&inner * &cos, -&inner * &sin);
            Path::start_dim(start.clone())?
                .line_dim((&outer * &cos, -&outer * &sin))?
                .arc_dim((&outer, Length::ZERO), (&outer * &cos, &outer * &sin))?
                .line_dim((&inner * &cos, &inner * &sin))?
                .arc_dim((&inner, Length::ZERO), start)?
                .close()?
                .extrude_dim(&height - &from + mm(over))?
                .moved_dim((Length::ZERO, Length::ZERO, from))
        };
        let room = sector(&width - 2.0 * wall, floor.dim(), 1.0)?;
        let mut whole = sector(width.dim(), Length::ZERO.into(), 0.0)?.cut(&room)?;
        for i in 0..SCREWS {
            let along = (i as f64 + 0.5) / SCREWS as f64 - 0.5;
            let (sin, cos) = sin_cos(&turn * along);
            let hole = Solid::cylinder_dim(
                mm(2.5),
                3.0 * &floor,
                (&radius * cos, &radius * sin, -&floor),
            )?;
            whole = whole.cut(&hole)?;
        }
        self.design_for(printer, &whole)?
            .with_name(Self::NAME)?
            .with_parameters(&scope)
    }

    fn design_for(&self, printer: &Printer, whole: &Solid) -> Result<Design> {
        let joint = if self.tails {
            // a tail slides down from above, and its slot is closed at the table
            Joint::Dovetails(Dovetails {
                width: mm(14.0),
                depth: mm(4.0),
                count: 2,
                ..Dovetails::along(-Direction::Z)
            })
        } else {
            Joint::Pins(Pins {
                diameter: mm(5.0),
                depth: mm(12.0),
                count: 2,
                ..Pins::default()
            })
        };
        // along the outside, which is the longest way
        let outer = self.radius + self.width / 2.0;
        let pieces = printer.pieces_for(outer * self.turn.radians(), &joint)?;
        // each cut stands straight across the channel
        let start = Plane::facing((self.radius, Length::ZERO, Length::ZERO), Direction::Y)?
            .with_x(Direction::Z)?;
        let seams = (1..pieces)
            .map(|i| {
                let along = i as f64 / pieces as f64 - 0.5;
                let at = start.moved(Move::turn(self.turn * along, Direction::Z))?;
                Seam::new(at, joint)
            })
            .collect::<Result<_>>()?;
        let part = Part::split("channel", whole, seams)?;
        let part = if self.tails {
            part
        } else {
            // the small roofs of the pin holes, which print on their side, need no supports
            part.with_most_reach(mm(2.5))?
        };
        Design::new(printer, vec![part], vec![], vec![])
    }
}
