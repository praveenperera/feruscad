//! Where planes and points of the source lie in the file, as formulas

mod bounds;

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use eyre::{Result, bail, ensure};
use feruscad_kernel::{Affine, Axis, Direction, Placement, Plane, V2, V3, trig, v3};

use super::super::formula::{Extreme, Formula, Function, Kind, Sign};
use super::super::recipe::{Recipe, SizeId};
use super::super::tolerance::SPECK;
use super::Declarations;

/// What counts as nothing between two directions
pub const LEANS: f64 = 1e-9;

/// A signed length that follows from sizes, or one that is 0 whatever they are
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shift {
    formula: Option<Formula>,
}

impl Shift {
    /// A length that sizes may bring to 0, but that is not 0 in itself
    pub fn of(formula: Formula) -> Result<Self> {
        if formula.is_fixed() {
            return Self::fixed(fixed_value(&formula)?);
        }
        Ok(Self {
            formula: Some(formula),
        })
    }

    /// A length that no size changes
    pub fn fixed(mm: f64) -> Result<Self> {
        if mm.abs() < LEANS {
            return Ok(Self::default());
        }
        let amount = Formula::amount(mm.abs(), Kind::Length)?;
        Ok(Self {
            formula: Some(if mm < 0.0 { amount.negated() } else { amount }),
        })
    }

    /// The formula, or nothing for 0
    pub fn formula(&self) -> Option<&Formula> {
        self.formula.as_ref()
    }

    /// Whether both are the same length, whatever the sizes are
    pub fn is_always(&self, other: &Self) -> Result<bool> {
        let left = self.minus(other)?;
        left.formula().map_or(Ok(true), Formula::cancels_out)
    }

    /// Whether no size changes it
    pub fn is_fixed(&self) -> bool {
        self.formula.as_ref().is_none_or(Formula::is_fixed)
    }

    fn is_never_negative_in(&self, bounds: impl Fn(SizeId) -> Option<RangeInclusive<f64>>) -> bool {
        self.bounds(&bounds).is_some_and(|[lo, _]| lo >= 0.0) || self.ordered_difference(&bounds)
    }

    /// The value now, in mm
    pub fn mm(&self, recipe: &Recipe) -> Result<f64> {
        self.formula.as_ref().map_or(Ok(0.0), |own| {
            Ok(recipe.stated(own.clone(), Kind::Length)?.value())
        })
    }

    /// The length without its sign
    pub fn size(&self) -> Result<Self> {
        let Some(own) = &self.formula else {
            return Ok(Self::default());
        };
        let formula = match own {
            Formula::Negative(own) if own.is_fixed() => (**own).clone(),
            own if own.is_fixed() => own.clone(),
            own => own.clone().through(Function::Abs),
        };
        Ok(Self {
            formula: Some(formula),
        })
    }

    /// Both lengths one after the other
    pub fn plus(&self, other: &Self) -> Result<Self> {
        let Some(a) = self.formula() else {
            return Ok(other.clone());
        };
        let Some(b) = other.formula() else {
            return Ok(self.clone());
        };
        if a.is_fixed() && b.is_fixed() {
            return Self::fixed(fixed_value(a)? + fixed_value(b)?);
        }
        let formula = match (a, b) {
            (Formula::Negative(a), b) if !matches!(b, Formula::Negative(_)) => {
                b.clone().both(Sign::Minus, (**a).clone())
            }
            (a, Formula::Negative(b)) => a.clone().both(Sign::Minus, (**b).clone()),
            (a, b) => a.clone().both(Sign::Plus, b.clone()),
        };
        Ok(Self {
            formula: Some(formula),
        })
    }

    /// The least or most of some lengths, whatever the sizes are
    fn outermost(all: &[&Self], which: Extreme) -> Result<Self> {
        let zero = Formula::amount(0.0, Kind::Length)?;
        let all = all
            .iter()
            .map(|own| own.formula.clone().unwrap_or(zero.clone()));
        all.reduce(|a, b| a.or(which, b))
            .map_or_else(|| Ok(Self::default()), Self::of)
    }

    /// The smaller or larger one of two lengths, whatever the sizes are
    pub fn or(&self, which: Extreme, other: &Self) -> Result<Self> {
        Self::outermost(&[self, other], which)
    }

    /// The length without another one
    pub fn minus(&self, other: &Self) -> Result<Self> {
        self.plus(&other.times(-1.0)?)
    }

    /// The length a fixed number of times
    pub fn times(&self, factor: f64) -> Result<Self> {
        let Some(own) = &self.formula else {
            return Ok(Self::default());
        };
        if factor.abs() < LEANS {
            return Ok(Self::default());
        }
        if own.is_fixed() {
            return Self::fixed(fixed_value(own)? * factor);
        }
        let own = if (factor.abs() - 1.0).abs() < LEANS {
            own.clone()
        } else {
            Formula::amount(factor.abs(), Kind::Number)?.both(Sign::Times, own.clone())
        };
        Ok(Self {
            formula: Some(if factor < 0.0 { own.negated() } else { own }),
        })
    }
}

impl Shift {
    /// The length times a number that may follow sizes
    pub fn scaled(&self, by: &Formula) -> Result<Self> {
        if by.is_fixed() {
            return self.times(fixed_number(by)?);
        }
        Ok(Self {
            formula: self.formula.clone().map(|own| match own {
                Formula::Negative(own) => own.both(Sign::Times, by.clone()).negated(),
                own => own.both(Sign::Times, by.clone()),
            }),
        })
    }
}

fn fixed_number(formula: &Formula) -> Result<f64> {
    let none = |_| unreachable!("a fixed formula names no size");
    let (value, kind) = formula.value(&none)?;
    ensure!(kind == Kind::Number, "a factor is no number");
    Ok(value)
}

fn fixed_value(formula: &Formula) -> Result<f64> {
    let none = |_| unreachable!("a fixed formula names no size");
    let (value, kind) = formula.value(&none)?;
    ensure!(kind == Kind::Length, "a place is no length");
    Ok(value)
}

/// Three lengths along the axes
pub type Way = [Shift; 3];

/// A length along a fixed direction
pub fn along(by: &Shift, direction: Direction) -> Result<Way> {
    let V3 { x, y, z } = direction.vector();
    let [x, y, z] = [x, y, z].map(|part| by.times(part));
    Ok([x?, y?, z?])
}

pub fn plus(a: &Way, b: &Way) -> Result<Way> {
    let [x, y, z] = [a[0].plus(&b[0]), a[1].plus(&b[1]), a[2].plus(&b[2])];
    Ok([x?, y?, z?])
}

/// The lengths after a fixed linear map, given where it takes each axis
fn mapped(way: &Way, [x, y, z]: [V3; 3]) -> Result<Way> {
    let along = |of: fn(V3) -> f64| {
        let parts = [
            way[0].times(of(x))?,
            way[1].times(of(y))?,
            way[2].times(of(z))?,
        ];
        parts[0].plus(&parts[1])?.plus(&parts[2])
    };
    Ok([along(|v| v.x)?, along(|v| v.y)?, along(|v| v.z)?])
}

/// The lengths after a fixed turn
pub fn turned(way: &Way, by: Placement) -> Result<Way> {
    let [x, y, z, _] = by.map().columns();
    mapped(way, [x, y, z])
}

/// A turn around a fixed axis through the origin by an angle that follows sizes
#[derive(Clone, Debug, PartialEq)]
pub struct Spin {
    axis: Direction,
    angle: Formula,
}

impl Spin {
    pub fn new(axis: Direction, angle: Formula) -> Self {
        Self { axis, angle }
    }

    /// The axis of the turn
    pub fn axis(&self) -> Direction {
        self.axis
    }

    /// The angle around a direction, or nothing for one that the axis is not parallel to
    pub fn around(&self, way: V3) -> Option<Formula> {
        let along = self.axis.vector().dot(way);
        if (along.abs() - 1.0).abs() > LEANS {
            return None;
        }
        Some(if along < 0.0 {
            self.angle.clone().negated()
        } else {
            self.angle.clone()
        })
    }

    /// The angle now, in degrees
    fn degrees(&self, recipe: &Recipe) -> Result<f64> {
        Ok(recipe.stated(self.angle.clone(), Kind::Angle)?.value())
    }

    /// Three lengths after the turn. The part along the axis stays, and the rest goes around
    fn moved(&self, way: &Way) -> Result<Way> {
        let axis = self.axis.vector();
        let along = |v: V3| axis * axis.dot(v);
        let units = [v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)];
        let stays = mapped(way, units.map(along))?;
        let goes = mapped(way, units.map(|v| v - along(v)))?;
        let beside = mapped(way, units.map(|v| axis.cross(v)))?;
        let [cos, sin] = [Function::Cos, Function::Sin].map(|own| self.angle.clone().through(own));
        let scaled = |way: &Way, by| -> Result<Way> {
            let [x, y, z] = way.each_ref().map(|own| own.scaled(by));
            Ok([x?, y?, z?])
        };
        plus(
            &stays,
            &plus(&scaled(&goes, &cos)?, &scaled(&beside, &sin)?)?,
        )
    }
}

/// What the motions of the source that follow sizes do to a place together. The file has them in the
/// places of its sketches from the start
#[derive(Clone, Debug, Default)]
pub struct Driven {
    /// The turn, which comes first
    spin: Option<Spin>,
    /// The shift after it
    shift: Way,
}

impl Driven {
    /// Whether sizes turn the body
    pub fn is_spinning(&self) -> bool {
        self.spin.is_some()
    }

    /// The turn by sizes
    pub fn spin(&self) -> Option<&Spin> {
        self.spin.as_ref()
    }

    fn spun(&self, way: &Way) -> Result<Way> {
        match &self.spin {
            Some(spin) => spin.moved(way),
            None => Ok(way.clone()),
        }
    }

    /// The place of a formula of the source
    fn place(&self, at: &Way) -> Result<Way> {
        plus(&self.spun(at)?, &self.shift)
    }

    /// The same after a shift that comes before
    pub fn after_shift(&self, by: &Way) -> Result<Self> {
        Ok(Self {
            spin: self.spin.clone(),
            shift: self.place(by)?,
        })
    }

    /// The same after a turn that comes before
    pub fn after_spin(&self, by: Spin) -> Result<Self> {
        let spin = match &self.spin {
            None => by,
            Some(own) => {
                let Some(angle) = own.around(by.axis.vector()) else {
                    bail!(
                        "two rotations that follow parameters around different axes are unsupported"
                    );
                };
                Spin::new(by.axis, by.angle.both(Sign::Plus, angle))
            }
        };
        Ok(Self {
            spin: Some(spin),
            shift: self.shift.clone(),
        })
    }

    /// What has to happen before a fixed motion for the same result as this has after it
    pub fn before(&self, by: Placement) -> Result<Self> {
        let back = turn_of(by)?.inverse();
        let [_, _, _, origin] = by.map().columns();
        let far = [
            Shift::fixed(origin.x)?,
            Shift::fixed(origin.y)?,
            Shift::fixed(origin.z)?,
        ];
        // without a turn the fixed motion takes its own shift off again
        let (spin, shift) = match &self.spin {
            None => (None, self.shift.clone()),
            Some(spin) => {
                let axis = back.map().vector(spin.axis.vector());
                let gone = far.each_ref().map(|own| own.times(-1.0));
                let [x, y, z] = gone;
                let turned = plus(&spin.moved(&far)?, &[x?, y?, z?])?;
                let shift = plus(&turned, &self.shift)?;
                (
                    Some(Spin::new(Direction::new(axis)?, spin.angle.clone())),
                    shift,
                )
            }
        };
        Ok(Self {
            spin,
            shift: turned(&shift, back)?,
        })
    }

    fn map(&self, recipe: &Recipe) -> Result<Affine> {
        let [x, y, z] = [
            self.shift[0].mm(recipe)?,
            self.shift[1].mm(recipe)?,
            self.shift[2].mm(recipe)?,
        ];
        let shift = Affine::shift(v3(x, y, z));
        let Some(spin) = &self.spin else {
            return Ok(shift);
        };
        let around = Axis {
            direction: spin.axis,
            ..Axis::default()
        };
        Ok(Affine::turn(spin.degrees(recipe)?, around).then(shift))
    }
}

/// How the file holds a body for now. A place of the source first follows the motions that sizes
/// drive and is then turned
///
/// The turn lays a body that starts on a tilted plane down until a step of the file puts it up
#[derive(Clone, Debug)]
pub struct Frame {
    /// The motions that follow sizes
    pub driven: Driven,
    /// The turn
    pub turn: Placement,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            driven: Driven::default(),
            turn: Placement::STILL,
        }
    }
}

impl Frame {
    /// Whether the body is turned like in the source
    pub fn is_upright(&self) -> bool {
        is_same_turn(self.turn, Placement::STILL)
    }

    /// From the source to the file, with the sizes of now
    pub fn map(&self, recipe: &Recipe) -> Result<Affine> {
        Ok(self.driven.map(recipe)?.then(self.turn.map()))
    }

    /// The place of a formula of the source
    pub fn place(&self, at: &Way) -> Result<Way> {
        turned(&self.driven.place(at)?, self.turn)
    }

    /// The angle that sizes turn the body by around the upright of the file, or nothing when they
    /// tilt it
    fn spin(&self) -> Option<Spun> {
        match &self.driven.spin {
            None => Some(None),
            Some(spin) => {
                let up = self.turn.inverse().map().vector(v3(0.0, 0.0, 1.0));
                spin.around(up).map(Some)
            }
        }
    }
}

/// An angle that sizes turn a sketch by, counterclockwise in the file, if any do
pub type Spun = Option<Formula>;

/// An angle after a fixed one
pub(super) fn turned_ahead(angle: Option<Formula>, degrees: f64) -> Result<Formula> {
    let fixed = Formula::amount(degrees.abs(), Kind::Angle)?;
    let sign = if degrees < 0.0 {
        Sign::Minus
    } else {
        Sign::Plus
    };
    Ok(match angle {
        None if degrees < 0.0 => fixed.negated(),
        None => fixed,
        Some(own) if degrees == 0.0 => own,
        Some(own) => own.both(sign, fixed),
    })
}

/// The middle of a body that looks the same after any turn around its axis
#[derive(Clone, Debug)]
pub struct Spindle {
    /// A place on the axis in the source
    pub at: Way,
    /// The direction of the axis in the source, or nothing for a ball, which has one in every direction
    pub direction: Option<Direction>,
}

/// A plane of the source beside a place
#[derive(Clone, Debug)]
pub struct Leaf {
    /// The plane now, of which only the directions count
    pub plane: Plane,
    /// The way from the place to the origin of the plane
    pub beyond: Way,
}

impl Spindle {
    /// The turn of a frame that shows on the body. One around its own axis does not
    pub fn shown<'a>(&self, frame: &'a Frame) -> Option<&'a Spin> {
        let axis = self.direction?.vector();
        let spin = frame.driven.spin.as_ref()?;
        spin.around(axis).is_none().then_some(spin)
    }

    /// Whether the axis goes up or down in the file, as 1 or -1, or nothing for any other direction
    pub fn upright(&self, frame: &Frame) -> Option<f64> {
        if self.shown(frame).is_some() {
            return None;
        }
        let up = frame.turn.map().vector(self.direction?.vector()).z;
        ((up.abs() - 1.0).abs() < LEANS).then_some(up.signum())
    }
}

/// A motion without its shift
pub fn turn_of(by: Placement) -> Result<Placement> {
    let [x, y, z, _] = by.map().columns();
    Ok(Placement::new(Affine::from_columns(
        x,
        y,
        z,
        v3(0.0, 0.0, 0.0),
    )?)?)
}

pub fn is_same_turn(a: Placement, b: Placement) -> bool {
    let (a, b) = (a.map().columns(), b.map().columns());
    a.iter().zip(b).take(3).all(|(a, b)| (*a - b).len() < LEANS)
}

/// How the axes of a sketch run in a level plane of the file
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axes {
    /// Whether the sketch has its x along y of the file
    pub is_swapped: bool,
    /// Whether x and y of the file run against the axes of the sketch
    pub is_reversed: [bool; 2],
    /// Whether the plane looks up
    pub is_up: bool,
}

impl Axes {
    /// The axes of a plane in the file, or nothing for a plane that is not level or turned by a part
    /// of a right angle
    pub fn of(plane: Plane, turn: Placement) -> Option<Self> {
        let turn = turn.map();
        let [x, normal] = [plane.x(), plane.normal()].map(|d| turn.vector(d.vector()));
        let y = turn.vector(plane.y().vector());
        let is_one = |a: f64| (a.abs() - 1.0).abs() < LEANS;
        if !is_one(normal.z) {
            return None;
        }
        let is_swapped = is_one(x.y);
        if !is_swapped && !is_one(x.x) {
            return None;
        }
        let along = if is_swapped { [y.x, x.y] } else { [x.x, y.y] };
        Some(Self {
            is_swapped,
            is_reversed: along.map(|a| a < 0.0),
            is_up: normal.z > 0.0,
        })
    }

    /// Coordinates of the sketch along x and y of the file
    pub fn turned<T>(self, [u, v]: [T; 2], negated: impl Fn(T) -> Result<T>) -> Result<[T; 2]> {
        let [x, y] = if self.is_swapped { [v, u] } else { [u, v] };
        let [is_x, is_y] = self.is_reversed;
        Ok([
            if is_x { negated(x)? } else { x },
            if is_y { negated(y)? } else { y },
        ])
    }

    /// Whether angles run the other way in the file
    pub fn is_mirrored(self) -> bool {
        self.is_swapped != (self.is_reversed[0] != self.is_reversed[1])
    }
}

/// A level plane of the source in the file
#[derive(Clone, Debug)]
pub struct Laid {
    /// Relative orientation of a face whose normal and local Y can reverse together.
    pub flip: Option<Formula>,
    /// How its axes run before the spin
    pub axes: Axes,
    /// How far sizes turn it in the plane
    pub spin: Spun,
    /// The place of its origin along x and y
    pub at: [Shift; 2],
    /// How far it is above the ground
    pub level: Shift,
}

impl Laid {
    /// The ground with the axes of the file
    pub fn flat() -> Self {
        Self {
            flip: None,
            axes: Axes {
                is_swapped: false,
                is_reversed: [false; 2],
                is_up: true,
            },
            spin: None,
            at: Default::default(),
            level: Shift::default(),
        }
    }

    /// The place in the file of coordinates of the sketch
    pub fn placed(&self, at: [Shift; 2]) -> Result<[Shift; 2]> {
        let [x, y] = self.offset(at)?;
        Ok([self.at[0].plus(&x)?, self.at[1].plus(&y)?])
    }

    /// The way in the file of a way in the sketch
    pub fn offset(&self, mut by: [Shift; 2]) -> Result<[Shift; 2]> {
        if let Some(flip) = &self.flip {
            by[1] = by[1].scaled(flip)?;
        }
        let [x, y] = self.axes.turned(by, |own: Shift| own.times(-1.0))?;
        let Some(angle) = &self.spin else {
            return Ok([x, y]);
        };
        let [cos, sin] = [Function::Cos, Function::Sin].map(|own| angle.clone().through(own));
        Ok([
            x.scaled(&cos)?.minus(&y.scaled(&sin)?)?,
            x.scaled(&sin)?.plus(&y.scaled(&cos)?)?,
        ])
    }

    /// Where a solved place of the sketch is in the file now, in mm
    pub fn solved(&self, at: V2, recipe: &Recipe) -> Result<[f64; 2]> {
        let [x, y] = self.axes.turned([at.x, at.y], |a: f64| Ok(-a))?;
        let degrees = match &self.spin {
            Some(angle) => recipe.stated(angle.clone(), Kind::Angle)?.value(),
            None => 0.0,
        };
        let (sin, cos) = trig::sin_cos(degrees.to_radians());
        Ok([
            self.at[0].mm(recipe)? + x * cos - y * sin,
            self.at[1].mm(recipe)? + x * sin + y * cos,
        ])
    }

    /// The source projects a world axis onto the cap independently of the pad's sketch axes.
    pub fn on_cap(plane: Plane, frame: &Frame, at: Way, recipe: &Recipe) -> Result<Option<Self>> {
        if Axes::of(plane, frame.turn).is_some() {
            return Self::new(plane, frame, at, recipe);
        }
        let normal = frame.turn.map().vector(plane.normal().vector());
        if trig::hypot(normal.x, normal.y) > LEANS {
            return Ok(None);
        }
        let x = frame.turn.map().vector(plane.x().vector());
        let angle = trig::atan2(x.y, x.x).to_degrees();
        let along = frame.turn.inverse().map().vector(Direction::X.vector());
        let flat = Plane::new(plane.origin(), Direction::new(along)?, plane.normal())?;
        let Some(mut laid) = Self::new(flat, frame, at, recipe)? else {
            return Ok(None);
        };
        laid.spin = Some(turned_ahead(laid.spin, angle)?);
        Ok(Some(laid))
    }

    /// A plane with its origin in the file as formulas, which have to agree with the solved plane
    pub fn new(
        plane: Plane,
        frame: &Frame,
        [x, y, level]: Way,
        recipe: &Recipe,
    ) -> Result<Option<Self>> {
        let (Some(axes), Some(spin)) = (Axes::of(plane, frame.turn), frame.spin()) else {
            return Ok(None);
        };
        let solved = frame.map(recipe)?.point(plane.origin());
        let stated = v3(x.mm(recipe)?, y.mm(recipe)?, level.mm(recipe)?);
        if stated.distance_to(solved) > SPECK {
            bail!("the origin of the sketch is at {solved:?} and not at {stated:?}");
        }
        Ok(Some(Self {
            flip: None,
            axes,
            spin,
            at: [x, y],
            level,
        }))
    }
}

impl Laid {
    /// A plane beside a place of the source, or nothing for one that is not level in the file. The turn
    /// by sizes is given for bodies that do not show all of it
    pub fn beside(
        at: &Way,
        spin: Option<&Spin>,
        leaf: &Leaf,
        frame: &Frame,
    ) -> Result<Option<Self>> {
        let shown = Frame {
            driven: Driven {
                spin: spin.cloned(),
                shift: Way::default(),
            },
            turn: frame.turn,
        };
        let (Some(axes), Some(spin)) = (Axes::of(leaf.plane, frame.turn), shown.spin()) else {
            return Ok(None);
        };
        let [x, y, level] = plus(&frame.place(at)?, &shown.place(&leaf.beyond)?)?;
        Ok(Some(Self {
            flip: None,
            axes,
            spin,
            at: [x, y],
            level,
        }))
    }
}

/// The levels between which an extrusion goes
#[derive(Clone, Debug)]
pub struct Span {
    /// Its lowest level
    pub low: Shift,
    /// Its highest level
    pub high: Shift,
    /// How tall it is
    pub tall: Shift,
}

impl Span {
    pub fn upward(low: Shift, tall: Shift) -> Result<Self> {
        let high = low.plus(&tall)?;
        Ok(Self { low, high, tall })
    }

    pub fn downward(high: Shift, tall: Shift) -> Result<Self> {
        let low = high.minus(&tall)?;
        Ok(Self { low, high, tall })
    }

    /// The way between the outermost of some places, or nothing without any
    pub fn around(places: &[Shift], recipe: &Recipe) -> Result<Option<Self>> {
        let mut places = places
            .iter()
            .map(|own| Ok((own.mm(recipe)?, own)))
            .collect::<Result<Vec<_>>>()?;
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (Some(&(_, low)), Some(&(_, high))) = (places.first(), places.last()) else {
            return Ok(None);
        };
        let are_fixed = places.iter().all(|(_, own)| own.is_fixed());
        let all_same = places.iter().all(|(_, own)| *own == low);
        let (low, high) = if are_fixed || all_same {
            (low.clone(), high.clone())
        } else {
            // only the outermost of the fixed places can be an end
            let mut fixed = places.iter().filter(|(_, own)| own.is_fixed());
            let first = fixed.next();
            let ends = [first, fixed.next_back()].into_iter().flatten();
            let mut all: Vec<&Shift> = Vec::new();
            for &(_, own) in ends {
                if !all.contains(&own) {
                    all.push(own);
                }
            }
            for &(_, own) in &places {
                if !own.is_fixed() && !all.contains(&own) {
                    all.push(own);
                }
            }
            (
                Shift::outermost(&all, Extreme::Least)?,
                Shift::outermost(&all, Extreme::Most)?,
            )
        };
        let tall = if low == high {
            Shift::default()
        } else {
            high.minus(&low)?
        };
        Ok(Some(Self { low, high, tall }))
    }

    /// The way to both sides of a place
    pub fn beside(middle: &Shift, far: &Shift) -> Result<Self> {
        Ok(Self {
            low: middle.minus(far)?,
            high: middle.plus(far)?,
            tall: far.times(2.0)?,
        })
    }

    fn times(&self, factor: f64) -> Result<Self> {
        let (low, high) = (self.low.times(factor)?, self.high.times(factor)?);
        let (low, high) = if factor < 0.0 {
            (high, low)
        } else {
            (low, high)
        };
        let tall = self.tall.times(factor.abs())?;
        Ok(Self { low, high, tall })
    }

    fn plus(&self, other: &Self) -> Result<Self> {
        Ok(Self {
            low: self.low.plus(&other.low)?,
            high: self.high.plus(&other.high)?,
            tall: self.tall.plus(&other.tall)?,
        })
    }
}

/// A box along the axes of the file that holds an extrusion with any sizes. It has nothing for an
/// axis where the sketch does not state how far it goes
#[derive(Clone, Debug)]
pub struct Extent(pub [Option<Span>; 3]);

impl Extent {
    /// The box of a body that goes some way along a spindle and some way around it
    pub fn around(spindle: &Spindle, frame: &Frame, along: &Span, around: &Shift) -> Result<Self> {
        let at = frame.place(&spindle.at)?;
        let turn = frame.turn.map();
        let axis = spindle.direction.map(|own| turn.vector(own.vector()));
        let spin = spindle.shown(frame);
        let spin = spin.map(|own| turn.vector(own.axis.vector()));
        let own = |of: fn(V3) -> f64, at: &Shift| -> Result<Option<Span>> {
            // around an axis of the file, a turn leaves the way along that axis alone
            if spin.is_some_and(|spin| (of(spin).abs() - 1.0).abs() > LEANS) {
                return Ok(None);
            }
            let lean = axis.map_or(0.0, of);
            let beside = Span::beside(at, &around.times((1.0 - lean * lean).max(0.0).sqrt())?)?;
            Ok(Some(beside.plus(&along.times(lean)?)?))
        };
        Ok(Self([
            own(|v| v.x, &at[0])?,
            own(|v| v.y, &at[1])?,
            own(|v| v.z, &at[2])?,
        ]))
    }

    /// The box after a fixed motion. A part of a right angle gives one with room to spare
    fn moved(&self, by: Placement) -> Result<Self> {
        let [x, y, z, origin] = by.map().columns();
        let along = |of: fn(V3) -> f64| -> Result<Option<Span>> {
            let mut all: Option<Span> = None;
            for (own, part) in self.0.iter().zip([x, y, z].map(of)) {
                if part.abs() < LEANS {
                    continue;
                }
                let Some(own) = own else {
                    return Ok(None);
                };
                let own = own.times(part)?;
                all = Some(match all {
                    Some(all) => all.plus(&own)?,
                    None => own,
                });
            }
            let shift = Shift::fixed(of(origin))?;
            let end = Span {
                low: shift.clone(),
                high: shift,
                tall: Shift::default(),
            };
            all.map(|all| all.plus(&end)).transpose()
        };
        Ok(Self([along(|v| v.x)?, along(|v| v.y)?, along(|v| v.z)?]))
    }
}

/// The boxes of the extrusions that a body grew out of
#[derive(Clone, Debug)]
pub struct Extents {
    first: Extent,
    joined: Vec<Extent>,
}

impl Extents {
    pub fn of(first: Extent) -> Self {
        Self {
            first,
            joined: Vec::new(),
        }
    }

    pub fn join(&mut self, other: Self) {
        self.joined.push(other.first);
        self.joined.extend(other.joined);
    }

    pub fn moved(&self, by: Placement) -> Result<Self> {
        let joined = self.joined.iter().map(|own| own.moved(by));
        Ok(Self {
            first: self.first.moved(by)?,
            joined: joined.collect::<Result<_>>()?,
        })
    }

    /// The levels of all extrusions, or nothing when those of one are not known
    pub fn stack(&self) -> Option<Stack> {
        let upright = |own: &Extent| own.0[2].clone();
        let joined = self.joined.iter().map(upright);
        Some(Stack {
            first: upright(&self.first)?,
            joined: joined.collect::<Option<_>>()?,
        })
    }
}

/// The levels of a body that grew out of extrusions which touch each other
///
/// Which of them ends highest can change with the sizes. But as they touch, no material lies
/// farther beyond an end of the first one than all others are tall together
#[derive(Clone, Debug)]
pub struct Stack {
    first: Span,
    joined: Vec<Span>,
}

impl Stack {
    /// The only extrusion of the body, if nothing was joined with it
    pub fn only(&self) -> Option<&Span> {
        self.joined.is_empty().then_some(&self.first)
    }

    /// How far material can lie beyond an end of the first extrusion
    fn beyond(&self) -> Result<Shift> {
        let mut talls = self.joined.iter().map(|own| &own.tall);
        talls.try_fold(Shift::default(), |all, own| all.plus(own))
    }

    /// Levels that hold all material with any sizes
    pub fn around(&self) -> Result<Span> {
        let Span { low, high, tall } = &self.first;
        let beyond = self.beyond()?;
        Ok(Span {
            low: low.minus(&beyond)?,
            high: high.plus(&beyond)?,
            tall: tall.plus(&beyond.times(2.0)?)?,
        })
    }

    /// Levels that hold all material below a level with any sizes
    pub fn below(&self, level: &Shift) -> Result<Span> {
        let beyond = self.beyond()?;
        let low = self.first.low.minus(&beyond)?;
        let tall = if *level == self.first.high {
            self.first.tall.plus(&beyond)?
        } else {
            level.minus(&low)?
        };
        let high = level.clone();
        Ok(Span { low, high, tall })
    }

    /// Levels that hold all material above a level with any sizes
    pub fn above(&self, level: &Shift) -> Result<Span> {
        let beyond = self.beyond()?;
        let high = self.first.high.plus(&beyond)?;
        let tall = if *level == self.first.low {
            self.first.tall.plus(&beyond)?
        } else {
            high.minus(level)?
        };
        let low = level.clone();
        Ok(Span { low, high, tall })
    }

    /// One sufficient set of declared ranges for keeping all material at or above ground.
    pub(super) fn stays_above_ground(&self, declared: &Declarations) -> Option<Vec<SizeId>> {
        if self.above_ground_in(|_| None) {
            return Some(Vec::new());
        }
        if declared.is_empty() || !self.above_ground_in(|id| declared.get(&id).cloned()) {
            return None;
        }

        // A size can occur in a floor without its limits contributing to the proof.
        let mut needed: BTreeSet<_> = std::iter::once(&self.first)
            .chain(&self.joined)
            .filter_map(|span| span.low.formula())
            .flat_map(Formula::sizes)
            .filter(|id| declared.contains_key(id))
            .collect();
        for id in needed.clone() {
            if needed.len() == 1 {
                break;
            }
            needed.remove(&id);
            if !self
                .above_ground_in(|id| declared.get(&id).filter(|_| needed.contains(&id)).cloned())
            {
                needed.insert(id);
            }
        }
        Some(needed.into_iter().collect())
    }

    fn above_ground_in(&self, bounds: impl Fn(SizeId) -> Option<RangeInclusive<f64>>) -> bool {
        let mut left: Vec<&Span> = std::iter::once(&self.first).chain(&self.joined).collect();
        let mut ends: Vec<&Shift> = Vec::new();
        while !left.is_empty() {
            let count = left.len();
            left.retain(|own| {
                let low = &own.low;
                let stays = ends.contains(&low) || low.is_never_negative_in(&bounds);
                if stays {
                    ends.push(&own.high);
                }
                !stays
            });
            if left.len() == count {
                return false;
            }
        }
        true
    }
}

/// A level after a fixed motion, or nothing when the motion does not keep it level
pub fn moved_level(level: &Shift, by: Placement) -> Result<Option<Shift>> {
    let [_, _, z, origin] = by.map().columns();
    if (z.z.abs() - 1.0).abs() > LEANS {
        return Ok(None);
    }
    Ok(Some(level.times(z.z)?.plus(&Shift::fixed(origin.z)?)?))
}

#[cfg(test)]
mod tests {
    use super::super::Names;
    use super::*;

    fn length(value: f64) -> Formula {
        Formula::amount(value, Kind::Length).unwrap()
    }

    fn number(value: f64) -> Formula {
        Formula::amount(value, Kind::Number).unwrap()
    }

    #[test]
    fn translated_levels_use_only_declared_limits() -> Result<()> {
        use super::super::{Translation, contract};
        use feruscad_files::parametric::{
            Check, FirstFeature, FirstWork, Formula as Input, Key, Limit, ModelParts, Parameters,
            ParametricModel, PlannedPart, PlannedRequirement, PlannedShape, Purpose,
        };

        let key = |name: &str| name.parse::<Key>().unwrap();
        let of = |name: &str| Input::of(&key(name));
        let mm = Input::mm;
        let names = ["width", "margin", "other", "free", "limited"];
        let mut sizes = names.map(|name| (key(name), mm(4.0))).to_vec();
        sizes.push((key("count"), Input::number(3.0)));
        let parameters = Parameters::new(sizes)?.with_integer(&key("count"), 1..=5)?;
        let part = FirstFeature {
            name: key("ball"),
            work: FirstWork::Shape(PlannedShape::Sphere {
                center: [mm(0.0), mm(0.0), mm(0.0)],
                radius: mm(1.0),
            }),
        };
        let requirements = [
            (of("margin"), Limit::GreaterOrEqual, mm(0.0)),
            (of("other"), Limit::GreaterOrEqual, mm(0.0)),
            (of("free"), Limit::AtLeast, mm(0.0)),
            (of("limited"), Limit::GreaterOrEqual, mm(2.0)),
            (of("limited"), Limit::LessOrEqual, mm(6.0)),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (left, limit, right))| PlannedRequirement {
            name: key(&format!("bound_{i}")),
            purpose: Purpose::Functional,
            reason: "input limits".into(),
            check: Check::Formula { left, limit, right },
        })
        .collect();
        let model = ParametricModel::new(
            key("design"),
            ModelParts {
                parameters,
                parts: vec![PlannedPart::single(key("part"), part, vec![])],
                requirements,
                ..Default::default()
            },
        )?;
        let names = Names::of_assembly(&model);
        let mut work = Translation::new(&model, names.clone(), contract::required(&model, &names))?;
        let mut stays = |level: Input| -> Result<bool> {
            let low = work.shift(&level)?;
            Ok(Stack {
                first: Span::upward(low, Shift::fixed(1.0)?)?,
                joined: vec![],
            }
            .stays_above_ground(&work.declared)
            .is_some())
        };
        assert!(stays(of("width").max(mm(0.0)) + mm(1.0))?);
        let half = of("width") / 2.0;
        assert!(stays((half.clone() + of("margin")) - half.clone())?);
        assert!(!stays((half.clone() + of("free")) - half)?);
        let sum = of("width") + of("margin");
        assert!(stays(sum.clone() - (of("width") - of("other")))?);
        assert!(!stays(sum.clone() - (of("width") - of("free")))?);
        assert!(!stays(sum - (of("width") + of("other")))?);
        assert!(stays(of("limited") - mm(1.0))?);
        assert!(stays(mm(7.0) - of("limited"))?);
        assert!(stays(mm(6.0) - mm(1.0) * of("count"))?);
        assert!(!stays(mm(4.0) - mm(1.0) * of("count"))?);
        assert!(!stays(of("free"))?);
        assert!(!stays(of("width"))?);
        assert!(stays(of("width").positive_length())?);
        Ok(())
    }

    fn sizes() -> Result<[Formula; 3]> {
        let mut recipe = Recipe::default();
        let mut size = |name: &str| recipe.add_size(name, length(10.0)).map(Formula::Size);
        Ok([size("Alpha")?, size("Beta")?, size("Third")?])
    }

    fn difference() -> Result<Shift> {
        let [a, b, c] = sizes()?;
        let left = Shift::of(a.clone().both(Sign::Plus, b))?;
        left.minus(&Shift::of(a.both(Sign::Minus, c))?)
    }

    #[test]
    fn common_size_cancels_before_testing_either_sign() -> Result<()> {
        let shift = difference()?;
        let ranges = [10.0..=1000.0, 1.0..=5.0, 1.0..=2.0];
        let declared = |id: SizeId| ranges.get(id.index()).cloned();
        let [lo, hi] = shift.bounds(declared).unwrap();
        assert!(lo > 0.0 && lo <= 2.0 && hi >= 7.0);
        assert!(shift.times(-1.0)?.bounds(declared).unwrap()[1] < 0.0);
        Ok(())
    }

    #[test]
    fn common_size_cannot_hide_a_sign_change_or_zero() -> Result<()> {
        let shift = difference()?;
        for min in [-5.0, -1.0] {
            let ranges = [10.0..=1000.0, min..=5.0, 1.0..=2.0];
            let [lo, hi] = shift.bounds(|id| ranges.get(id.index()).cloned()).unwrap();
            assert!(lo <= min + 1.0 && hi >= 7.0);
        }
        assert!(!shift.is_never_negative_in(|_| None));
        assert!(!shift.is_never_negative_in(|_| Some(-1.0..=f64::INFINITY)));
        Ok(())
    }

    #[test]
    fn half_width_cancels_leaving_a_positive_margin() -> Result<()> {
        let [width, margin, _] = sizes()?;
        let half = Shift::of(width.both(Sign::Over, number(2.0)))?;
        let shift = half.plus(&Shift::of(margin)?)?.minus(&half)?;
        let ranges = [10.0..=1000.0, 1.0..=5.0];
        let ranges = |id: SizeId| ranges.get(id.index()).cloned();
        assert!(shift.is_never_negative_in(ranges));
        let [lo, hi] = shift.bounds(ranges).unwrap();
        assert!(lo > 0.0 && lo <= 1.0 && hi >= 5.0);
        Ok(())
    }

    #[test]
    fn scaling_distributes_over_a_sum() -> Result<()> {
        let [a, _, _] = sizes()?;
        let left = number(2.0).both(Sign::Times, a.clone().both(Sign::Plus, length(1.0)));
        let right = a
            .both(Sign::Times, number(2.0))
            .both(Sign::Plus, length(1.0));
        let shift = Shift::of(left.both(Sign::Minus, right))?;
        let [lo, hi] = shift.bounds(|_| Some(10.0..=1000.0)).unwrap();
        assert!(lo > 0.0 && lo <= 1.0 && (1.0..2.0).contains(&hi));
        Ok(())
    }

    #[test]
    fn cancellation_retains_rounding_of_the_original_sum() -> Result<()> {
        let [a, _, _] = sizes()?;
        let sum = a.clone().both(Sign::Plus, length(1e-16));
        let shift = Shift::of(sum.both(Sign::Minus, a))?;
        assert!(shift.is_never_negative_in(|_| None));
        let [lo, hi] = shift.bounds(|_| Some(1e12..=1e16)).unwrap();
        assert!(lo <= 0.0 && hi >= 0.0);
        Ok(())
    }

    #[test]
    fn one_sided_bounds_preserve_sign_without_declared_limits() -> Result<()> {
        let [width, _, _] = sizes()?;
        let clamped = width.clone().or(Extreme::Most, length(0.0));
        for base in [clamped.clone(), width.through(Function::Abs)] {
            let shift = Shift::of(base.both(Sign::Plus, length(1.0)))?;
            assert_eq!(shift.bounds(|_| None), Some([1.0, f64::INFINITY]));
            assert!(shift.is_never_negative_in(|_| None));
        }

        let half = Shift::of(clamped.clone().both(Sign::Over, number(2.0)))?;
        assert_eq!(half.bounds(|_| None), Some([0.0, f64::INFINITY]));
        assert!(half.is_never_negative_in(|_| None));

        let negative = Shift::of(clamped.negated().both(Sign::Times, number(0.5)))?;
        assert_eq!(negative.bounds(|_| None), Some([f64::NEG_INFINITY, 0.0]));
        Ok(())
    }

    #[test]
    fn division_requires_a_denominator_separated_from_zero() -> Result<()> {
        let [a, b, c] = sizes()?;
        let numerator = a.clone().both(Sign::Plus, b);
        let denominator = a.clone().both(Sign::Plus, c).both(Sign::Minus, a);
        let ratio = numerator.both(Sign::Over, denominator);
        let shift = Shift::of(length(1.0).both(Sign::Times, ratio))?;
        let bounds = |range| {
            let ranges = [10.0..=1000.0, 1.0..=5.0, range];
            shift.bounds(|id| ranges.get(id.index()).cloned())
        };
        assert!(bounds(1.0..=2.0).unwrap()[0] > 0.0);
        assert!(bounds(-2.0..=-1.0).unwrap()[1] < 0.0);
        assert!(bounds(0.0..=2.0).is_none());
        assert!(bounds(-1.0..=2.0).is_none());
        Ok(())
    }

    #[test]
    fn ordered_differences_report_only_the_limits_they_need() -> Result<()> {
        let [Formula::Size(w), Formula::Size(m), Formula::Size(g)] = sizes()? else {
            unreachable!()
        };
        let declared =
            Declarations::from([(w, 1.0..=20.0), (m, 0.0..=6.0), (g, 0.0..=f64::INFINITY)]);
        let proof = |low| -> Result<_> {
            Ok(Stack {
                first: Span::upward(low, Shift::fixed(1.0)?)?,
                joined: vec![],
            }
            .stays_above_ground(&declared))
        };
        let width = Shift::of(Formula::Size(w))?;
        let margin = Shift::of(Formula::Size(m))?;
        let gap = Shift::of(Formula::Size(g))?;
        let sum = width.plus(&margin)?;
        assert_eq!(proof(width.minus(&width)?)?, Some(vec![]));
        assert_eq!(
            proof(width.plus(&gap.times(2.0)?)?.minus(&width)?)?,
            Some(vec![g])
        );
        assert_eq!(proof(sum.minus(&sum.minus(&gap)?)?)?, Some(vec![m, g]));
        assert_eq!(proof(sum.minus(&width.minus(&gap)?)?)?, Some(vec![m, g]));
        Ok(())
    }

    #[test]
    fn ordered_differences_need_a_defined_common_term() -> Result<()> {
        let [a, b, c] = sizes()?;
        let declared = |id: SizeId| (Formula::Size(id) == c).then_some(0.0..=f64::INFINITY);
        let margin = Shift::of(c.clone())?;
        let base = Shift::of(a.clone().both(Sign::Over, b))?;
        for base in [base, Shift::of(a)?.times(2.0)?] {
            let shift = base.plus(&margin)?.minus(&base)?;
            assert!(!shift.is_never_negative_in(declared));
        }
        Ok(())
    }

    #[test]
    fn invalid_ranges_and_overflow_give_no_proof() -> Result<()> {
        let [a, _, _] = sizes()?;
        let shift = Shift::of(a)?.times(2.0)?;
        assert!(shift.bounds(|_| Some(0.0..=f64::INFINITY)).is_none());
        assert!(shift.bounds(|_| Some(f64::NAN..=1.0)).is_none());
        assert!(shift.bounds(|_| Some(1.0..=f64::MAX)).is_none());
        // A potentially overflowing product cannot cancel with itself.
        assert!(shift.minus(&shift)?.bounds(|_| None).is_none());
        Ok(())
    }

    #[test]
    fn identical_terms_cancel_only_when_defined() -> Result<()> {
        let [a, b, _] = sizes()?;
        let shift = Shift::of(a.clone())?;
        let zero = shift.minus(&shift)?;
        assert_eq!(zero.bounds(|_| None), Some([0.0; 2]));
        assert!(zero.is_never_negative_in(|_| None));

        let ratio = a.both(Sign::Over, b);
        let quotient = Shift::of(length(1.0).both(Sign::Times, ratio))?;
        let difference = quotient.minus(&quotient)?;
        assert!(difference.bounds(|_| Some(-1.0..=1.0)).is_none());
        Ok(())
    }

    #[test]
    fn stack_uses_formula_limits_without_assuming_current_sizes() -> Result<()> {
        let [a, _, _] = sizes()?;
        let bounded = a
            .clone()
            .or(Extreme::Most, length(10.0))
            .or(Extreme::Least, length(1000.0));
        let stack = |base: Formula| -> Result<Stack> {
            let sum = base.clone().both(Sign::Plus, length(1.0));
            let low = Shift::of(sum.both(Sign::Minus, base))?;
            Ok(Stack {
                first: Span::upward(low, Shift::fixed(1.0)?)?,
                joined: Vec::new(),
            })
        };
        let declared = Declarations::new();
        for base in [bounded, a] {
            assert_eq!(stack(base)?.stays_above_ground(&declared), Some(vec![]));
        }
        Ok(())
    }
}
