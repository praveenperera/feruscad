//! Where planes and points of the source lie in the file, as formulas

use eyre::{Result, bail, ensure};
use feruscad_kernel::{Affine, Placement, Plane, V3, v3};

use super::super::formula::{Formula, Kind, Sign};
use super::super::recipe::Recipe;

/// What counts as nothing between two directions
const LEANS: f64 = 1e-9;

/// What counts as nothing between two places, in mm
const SPECK: f64 = 1e-6;

/// A signed length that follows from sizes, or one that is 0 whatever they are
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shift(Option<Formula>);

impl Shift {
    /// A length that sizes may bring to 0, but that is not 0 in itself
    pub fn of(formula: Formula) -> Result<Self> {
        if formula.is_fixed() {
            return Self::fixed(fixed_value(&formula)?);
        }
        Ok(Self(Some(formula)))
    }

    /// A length that no size changes
    pub fn fixed(mm: f64) -> Result<Self> {
        if mm.abs() < LEANS {
            return Ok(Self(None));
        }
        let amount = Formula::amount(mm.abs(), Kind::Length)?;
        Ok(Self(Some(if mm < 0.0 { amount.negated() } else { amount })))
    }

    /// The formula, or nothing for 0
    pub fn formula(&self) -> Option<&Formula> {
        self.0.as_ref()
    }

    /// Whether it is a fixed length that is not below 0
    fn is_never_negative(&self) -> bool {
        let own = self.0.as_ref();
        own.is_none_or(|own| own.is_fixed() && !matches!(own, Formula::Negative(_)))
    }

    /// The value now, in mm
    pub fn mm(&self, recipe: &Recipe) -> Result<f64> {
        self.0.as_ref().map_or(Ok(0.0), |own| {
            Ok(recipe.stated(own.clone(), Kind::Length)?.value())
        })
    }

    /// Both lengths one after the other
    pub fn plus(&self, other: &Self) -> Result<Self> {
        Ok(match (&self.0, &other.0) {
            (own, None) => Self(own.clone()),
            (None, own) => Self(own.clone()),
            (Some(a), Some(b)) if a.is_fixed() && b.is_fixed() => {
                Self::fixed(fixed_value(a)? + fixed_value(b)?)?
            }
            (Some(Formula::Negative(a)), Some(b)) if !matches!(b, Formula::Negative(_)) => {
                Self(Some(b.clone().both(Sign::Minus, (**a).clone())))
            }
            (Some(a), Some(Formula::Negative(b))) => {
                Self(Some(a.clone().both(Sign::Minus, (**b).clone())))
            }
            (Some(a), Some(b)) => Self(Some(a.clone().both(Sign::Plus, b.clone()))),
        })
    }

    /// The length without another one
    pub fn minus(&self, other: &Self) -> Result<Self> {
        self.plus(&other.times(-1.0)?)
    }

    /// The length a fixed number of times
    pub fn times(&self, factor: f64) -> Result<Self> {
        let Some(own) = &self.0 else {
            return Ok(Self(None));
        };
        if factor.abs() < LEANS {
            return Ok(Self(None));
        }
        if own.is_fixed() {
            return Self::fixed(fixed_value(own)? * factor);
        }
        let own = if (factor.abs() - 1.0).abs() < LEANS {
            own.clone()
        } else {
            Formula::amount(factor.abs(), Kind::Number)?.both(Sign::Times, own.clone())
        };
        Ok(Self(Some(if factor < 0.0 { own.negated() } else { own })))
    }
}

fn fixed_value(formula: &Formula) -> Result<f64> {
    let none = |_| unreachable!("a fixed formula names no size");
    let (value, kind) = formula.value(&none)?;
    ensure!(kind == Kind::Length, "a place is no length");
    Ok(value)
}

/// Three lengths along the axes
pub type Way = [Shift; 3];

pub fn plus(a: &Way, b: &Way) -> Result<Way> {
    let [x, y, z] = [a[0].plus(&b[0]), a[1].plus(&b[1]), a[2].plus(&b[2])];
    Ok([x?, y?, z?])
}

/// The lengths after a fixed turn
pub fn turned(way: &Way, by: Placement) -> Result<Way> {
    let [x, y, z, _] = by.map().columns();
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

/// How the file holds a body for now. A place of the source is first shifted and then turned
///
/// The shift stands for the motions of the source that follow sizes, which the file has in the places
/// of its sketches from the start. The turn lays a body that starts on a tilted plane down until a
/// step of the file puts it up
#[derive(Clone, Debug)]
pub struct Frame {
    /// The shift
    pub shift: Way,
    /// The turn
    pub turn: Placement,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            shift: Way::default(),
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
        let [x, y, z] = [
            self.shift[0].mm(recipe)?,
            self.shift[1].mm(recipe)?,
            self.shift[2].mm(recipe)?,
        ];
        Ok(Affine::shift(v3(x, y, z)).then(self.turn.map()))
    }

    /// The place of a formula of the source
    pub fn place(&self, at: &Way) -> Result<Way> {
        turned(&plus(at, &self.shift)?, self.turn)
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
    /// How its axes run
    pub axes: Axes,
    /// The place of its origin along x and y
    pub at: [Shift; 2],
    /// How far it is above the ground
    pub level: Shift,
}

impl Laid {
    /// A plane with its origin in the file as formulas, which have to agree with the solved plane
    pub fn new(
        plane: Plane,
        frame: &Frame,
        [x, y, level]: Way,
        recipe: &Recipe,
    ) -> Result<Option<Self>> {
        let Some(axes) = Axes::of(plane, frame.turn) else {
            return Ok(None);
        };
        let solved = frame.map(recipe)?.point(plane.origin());
        let stated = v3(x.mm(recipe)?, y.mm(recipe)?, level.mm(recipe)?);
        if stated.distance_to(solved) > SPECK {
            bail!("the origin of the sketch is at {solved:?} and not at {stated:?}");
        }
        Ok(Some(Self {
            axes,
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

    /// The end that is not at a level
    pub fn far_from(&self, level: &Shift) -> &Shift {
        if *level == self.low {
            &self.high
        } else {
            &self.low
        }
    }

    /// The levels after a fixed motion, or nothing when it does not keep level planes level
    fn moved(&self, by: Placement) -> Result<Option<Self>> {
        let ends = moved_level(&self.low, by)?.zip(moved_level(&self.high, by)?);
        let is_kept = by.map().columns()[2].z > 0.0;
        Ok(ends.map(|(low, high)| {
            let (low, high) = if is_kept { (low, high) } else { (high, low) };
            Self {
                low,
                high,
                tall: self.tall.clone(),
            }
        }))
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
    pub fn of(first: Span) -> Self {
        Self {
            first,
            joined: Vec::new(),
        }
    }

    pub fn join(&mut self, other: Self) {
        self.joined.extend(other.into_spans());
    }

    fn into_spans(self) -> impl Iterator<Item = Span> {
        std::iter::once(self.first).chain(self.joined)
    }

    pub fn spans(&self) -> impl Iterator<Item = &Span> {
        std::iter::once(&self.first).chain(&self.joined)
    }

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

    /// Whether no size can bring material below the ground. Each extrusion has to start at a fixed
    /// level, or where another one that stays above the ground ends
    pub fn stays_above_ground(&self) -> bool {
        let mut left: Vec<&Span> = self.spans().collect();
        let mut ends: Vec<&Shift> = Vec::new();
        while !left.is_empty() {
            let count = left.len();
            left.retain(|own| {
                let stays = own.low.is_never_negative() || ends.contains(&&own.low);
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

    /// The levels after a fixed motion, or nothing when it does not keep level planes level
    pub fn moved(&self, by: Placement) -> Result<Option<Self>> {
        let Some(first) = self.first.moved(by)? else {
            return Ok(None);
        };
        let joined = self.joined.iter().map(|own| own.moved(by));
        let joined: Option<Vec<_>> = joined.collect::<Result<_>>()?;
        Ok(joined.map(|joined| Self { first, joined }))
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
