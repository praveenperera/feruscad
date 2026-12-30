//! A part as features with sizes, where a size can follow others through an equation
//!
//! The steps have the shape of the parametric model in `crates/files/src/history/parametric`: a pad, pockets, rounded
//! and chamfered edges, and here also patterns. Each number is a named [`Size`], so an edit reaches the features that
//! depend on it. Only [`Part::solve`] makes a [`Solved`] part, and only a solved part can be written

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::f64::consts::PI;
use std::fmt;

use eyre::{OptionExt, Result, bail, ensure};

use super::fit::check;
use super::formula::{Formula, Key, Name};
use super::ir::{Millimetres, Sketch};

/// What a size belongs to
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Owner {
    /// The sketch of the boss
    Outline,
    /// A checked prefix with no driving dimensions
    Imported,
    /// The boss
    Boss,
    /// The sketch of one cut
    CutSketch(usize),
    /// One cut
    Cut(usize),
    /// One pattern
    Repeat(usize),
    /// The fillet
    Round,
    /// The chamfer
    Bevel,
}

impl Owner {
    /// The name in the tree
    pub(crate) fn name(self) -> String {
        match self {
            Self::Imported => "Imported1".into(),
            Self::Outline => "Sketch1".into(),
            Self::Boss => "Boss-Extrude1".into(),
            Self::CutSketch(cut) => format!("Sketch{}", cut + 2),
            Self::Cut(cut) => format!("Cut-Extrude{}", cut + 1),
            Self::Repeat(repeat) => format!("LPattern{}", repeat + 1),
            Self::Round => "Fillet1".into(),
            Self::Bevel => "Chamfer1".into(),
        }
    }

    /// If it changes the solid, which a sketch doesn't
    pub(crate) fn is_step(self) -> bool {
        !matches!(self, Self::Outline | Self::CutSketch(_))
    }
}

/// The name of a size: what it belongs to, and its place there
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SizeId {
    owner: Owner,
    place: usize,
}

impl SizeId {
    /// The width of the outline
    pub const WIDTH: Self = Self::new(Owner::Outline, 0);
    /// The height of the outline
    pub const HEIGHT: Self = Self::new(Owner::Outline, 1);
    /// The thickness of the part
    pub const THICKNESS: Self = Self::new(Owner::Boss, 0);
    /// The radius of the fillet
    pub const RADIUS: Self = Self::new(Owner::Round, 0);
    /// How much the chamfer takes off both faces
    pub const BEVEL: Self = Self::new(Owner::Bevel, 0);

    const fn new(owner: Owner, place: usize) -> Self {
        Self { owner, place }
    }

    /// The diameter of a round cut
    pub const fn diameter(cut: usize) -> Self {
        Self::new(Owner::CutSketch(cut), 0)
    }

    /// The distance of a round cut's centre from the origin along x or y
    pub const fn centre(cut: usize, axis: Axis) -> Self {
        Self::new(Owner::CutSketch(cut), 1 + axis as usize)
    }

    /// The width or height of a rectangular cut
    pub const fn side(cut: usize, axis: Axis) -> Self {
        Self::new(Owner::CutSketch(cut), axis as usize)
    }

    /// The distance of a rectangular cut's first corner from the origin along x or y
    pub const fn corner(cut: usize, axis: Axis) -> Self {
        Self::new(Owner::CutSketch(cut), 2 + axis as usize)
    }

    /// The one side of a square cut
    pub const fn square(cut: usize) -> Self {
        Self::new(Owner::CutSketch(cut), 0)
    }

    /// The distance of a square cut's first corner from the origin along x or y
    pub const fn square_corner(cut: usize, axis: Axis) -> Self {
        Self::new(Owner::CutSketch(cut), 1 + axis as usize)
    }

    /// The depth of a blind cut
    pub const fn depth(cut: usize) -> Self {
        Self::new(Owner::Cut(cut), 0)
    }

    /// The number of places of a pattern in one direction
    pub(crate) const fn count(repeat: usize, way: Way) -> Self {
        Self::new(Owner::Repeat(repeat), way as usize)
    }

    /// The distance between two places of a pattern in one direction
    pub const fn spacing(repeat: usize, way: Way) -> Self {
        Self::new(Owner::Repeat(repeat), 2 + way as usize)
    }

    pub(crate) fn owner(self) -> Owner {
        self.owner
    }

    /// The name in a dimension, such as `D1`
    pub(crate) fn label(self) -> String {
        format!("D{}", self.place + 1)
    }
}

/// The name in an equation, such as `D1@Sketch1`
impl fmt::Display for SizeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.label(), self.owner.name())
    }
}

/// An axis of the sketch plane
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Along the width
    X = 0,
    /// Along the height
    Y = 1,
}

impl Axis {
    /// The other one
    pub(crate) fn across(self) -> Self {
        match self {
            Self::X => Self::Y,
            Self::Y => Self::X,
        }
    }
}

/// A direction of a pattern, by its place in the feature
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The direction that every pattern has
    First = 0,
    /// The one across it
    Second = 1,
}

/// A size as its author states it
#[derive(Debug, Clone, PartialEq)]
pub enum Size {
    /// A number, in millimetres, that an edit can change
    Driving(f64),
    /// A size that follows others
    Driven(Formula),
}

impl From<Formula> for Size {
    fn from(formula: Formula) -> Self {
        match formula.number() {
            Some(number) => Self::Driving(number),
            None => Self::Driven(formula),
        }
    }
}

/// The outline of the boss, with one corner on the origin
#[derive(Debug, Clone, PartialEq)]
pub enum Outline<T> {
    /// A rectangle
    Rectangle {
        /// Along x
        width: T,
        /// Along y
        height: T,
    },
}

/// The shape of a cut
#[derive(Debug, Clone, PartialEq)]
pub enum Shape<T> {
    /// A circle, by its diameter and the distances of its centre from the origin
    Circle {
        /// The diameter
        diameter: T,
        /// The centre
        centre: [T; 2],
    },
    /// A rectangle, by its sides and the distances of its first corner from the origin
    Rectangle {
        /// Along x and y
        sides: [T; 2],
        /// The corner nearest the origin
        corner: [T; 2],
    },
    /// A square, whose sides are equal by a sketch relation and not by two numbers
    Square {
        /// Every side
        side: T,
        /// The corner nearest the origin
        corner: [T; 2],
    },
}

/// How far a cut goes from the sketch plane
#[derive(Debug, Clone, PartialEq)]
pub enum Reach<T> {
    /// To a depth
    Blind(T),
    /// Blind cut from the upper face
    FromTop(T),
    /// Through all of the part
    Through,
    /// Through all from the end cap
    ThroughFromTop,
}

/// A cut from the sketch plane into the part
#[derive(Debug, Clone, PartialEq)]
pub struct Cut<T> {
    /// Its shape
    pub shape: Shape<T>,
    /// How far it goes
    pub reach: Reach<T>,
}

/// How many places a direction of a pattern has, with the one of the original
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count(u32);

impl Count {
    const MOST: u32 = 100;

    /// Fails for less than two places, which is no pattern, and for more than a hundred
    pub fn new(places: u32) -> Result<Self> {
        ensure!(
            (2..=Self::MOST).contains(&places),
            "a pattern has 2 to {} places in a direction, and not {places}",
            Self::MOST
        );
        Ok(Self(places))
    }

    /// The number of places
    pub fn get(self) -> u32 {
        self.0
    }
}

/// One direction of a pattern
#[derive(Debug, Clone, PartialEq)]
pub struct Row<T> {
    /// The number of places
    pub count: Count,
    /// The distance from one place to the next
    pub spacing: T,
}

/// Copies of one cut in a grid
#[derive(Debug, Clone, PartialEq)]
pub struct Repeat<T> {
    /// The cut, by its place in the part
    pub cut: usize,
    /// Where the first direction goes, away from the origin
    pub along: Axis,
    /// The first direction
    pub first: Row<T>,
    /// The direction across it
    pub second: Option<Row<T>>,
}

impl Repeat<Millimetres> {
    /// Each copy by its steps from the original, and how far it is away along x and y
    pub(crate) fn copies(&self) -> Vec<([u32; 2], [f64; 2])> {
        let rows = self.second.as_ref();
        let counts = [self.first.count.0, rows.map_or(1, |row| row.count.0)];
        let spacings =
            [&Some(&self.first), &rows].map(|row| row.map_or(0.0, |row| row.spacing.value()));
        let steps = (0..counts[1]).flat_map(|up| (0..counts[0]).map(move |on| [on, up]));
        let copies = steps.filter(|steps| *steps != [0, 0]).map(|steps| {
            let [on, up] = [0, 1].map(|way| f64::from(steps[way]) * spacings[way]);
            let away = match self.along {
                Axis::X => [on, up],
                Axis::Y => [up, on],
            };
            (steps, away)
        });
        copies.collect()
    }
}

/// The shape applied to all selected corners in one step
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FinishKind {
    Round,
    Bevel,
}

impl FinishKind {
    pub(super) fn owner(self) -> Owner {
        match self {
            Self::Round => Owner::Round,
            Self::Bevel => Owner::Bevel,
        }
    }
}

/// One fillet or chamfer on vertical edges of the boss
#[derive(Debug, Clone, PartialEq)]
pub(super) struct EdgeFinish<T> {
    pub kind: FinishKind,
    /// The radius or equal setback on both faces
    pub size: T,
    /// Each corner by the side before it, counted from the side on the x axis
    pub corners: BTreeSet<usize>,
}

/// A checked base and its features in source order
#[derive(Debug, Clone, PartialEq)]
pub struct Part<T> {
    /// The name of the document
    pub name: String,
    /// Values with a name that sizes can follow
    pub parameters: Vec<(Key, T)>,
    /// The profile of the boss
    pub outline: Outline<T>,
    /// The depth of the boss
    pub thickness: T,
    /// The cuts, in order
    pub cuts: Vec<Cut<T>>,
    /// The patterns, in order
    pub repeats: Vec<Repeat<T>>,
    pub finish: Option<EdgeFinish<T>>,
    pub order: Vec<Owner>,
}

impl<T> Outline<T> {
    fn try_map<'a, U, E>(
        &'a self,
        size: &mut impl FnMut(SizeId, &'a T) -> Result<U, E>,
    ) -> Result<Outline<U>, E> {
        Ok(match self {
            Self::Rectangle { width, height } => Outline::Rectangle {
                width: size(SizeId::WIDTH, width)?,
                height: size(SizeId::HEIGHT, height)?,
            },
        })
    }
}

impl<T> Shape<T> {
    fn try_map<'a, U, E>(
        &'a self,
        at: usize,
        size: &mut impl FnMut(SizeId, &'a T) -> Result<U, E>,
    ) -> Result<Shape<U>, E> {
        Ok(match self {
            Shape::Circle {
                diameter,
                centre: [x, y],
            } => Shape::Circle {
                diameter: size(SizeId::diameter(at), diameter)?,
                centre: [
                    size(SizeId::centre(at, Axis::X), x)?,
                    size(SizeId::centre(at, Axis::Y), y)?,
                ],
            },
            Shape::Rectangle {
                sides: [width, height],
                corner: [x, y],
            } => Shape::Rectangle {
                sides: [
                    size(SizeId::side(at, Axis::X), width)?,
                    size(SizeId::side(at, Axis::Y), height)?,
                ],
                corner: [
                    size(SizeId::corner(at, Axis::X), x)?,
                    size(SizeId::corner(at, Axis::Y), y)?,
                ],
            },
            Shape::Square {
                side,
                corner: [x, y],
            } => Shape::Square {
                side: size(SizeId::square(at), side)?,
                corner: [
                    size(SizeId::square_corner(at, Axis::X), x)?,
                    size(SizeId::square_corner(at, Axis::Y), y)?,
                ],
            },
        })
    }
}

impl<T> Cut<T> {
    fn try_map<'a, U, E>(
        &'a self,
        at: usize,
        size: &mut impl FnMut(SizeId, &'a T) -> Result<U, E>,
    ) -> Result<Cut<U>, E> {
        let shape = self.shape.try_map(at, size)?;
        let reach = match &self.reach {
            Reach::Blind(depth) => Reach::Blind(size(SizeId::depth(at), depth)?),
            Reach::FromTop(depth) => Reach::FromTop(size(SizeId::depth(at), depth)?),
            Reach::Through => Reach::Through,
            Reach::ThroughFromTop => Reach::ThroughFromTop,
        };
        Ok(Cut { shape, reach })
    }
}

impl<T> Repeat<T> {
    fn try_map<'a, U, E>(
        &'a self,
        at: usize,
        size: &mut impl FnMut(SizeId, &'a T) -> Result<U, E>,
    ) -> Result<Repeat<U>, E> {
        let mut row = |row: &'a Row<T>, way| {
            Ok(Row {
                count: row.count,
                spacing: size(SizeId::spacing(at, way), &row.spacing)?,
            })
        };
        Ok(Repeat {
            cut: self.cut,
            along: self.along,
            first: row(&self.first, Way::First)?,
            second: self
                .second
                .as_ref()
                .map(|second| row(second, Way::Second))
                .transpose()?,
        })
    }
}

impl<T> Part<T> {
    /// Replaces every value, with the parameters first and then in the order of the tree
    fn try_map<'a, U, E>(
        &'a self,
        mut map: impl FnMut(Name, &'a T) -> Result<U, E>,
    ) -> Result<Part<U>, E> {
        let parameters = self.parameters.iter();
        let parameters = parameters
            .map(|(key, value)| Ok((key.clone(), map(Name::Parameter(key.clone()), value)?)))
            .collect::<Result<_, E>>()?;
        let mut size = |id, value: &'a T| map(Name::Size(id), value);
        let outline = self.outline.try_map(&mut size)?;
        let thickness = size(SizeId::THICKNESS, &self.thickness)?;
        let cuts = self.cuts.iter().enumerate();
        let cuts = cuts
            .map(|(at, cut)| cut.try_map(at, &mut size))
            .collect::<Result<_, E>>()?;
        let repeats = self.repeats.iter().enumerate();
        let repeats = repeats
            .map(|(at, repeat)| repeat.try_map(at, &mut size))
            .collect::<Result<_, E>>()?;
        let finish = match &self.finish {
            Some(edge) => {
                let id = match edge.kind {
                    FinishKind::Round => SizeId::RADIUS,
                    FinishKind::Bevel => SizeId::BEVEL,
                };
                Some(EdgeFinish {
                    kind: edge.kind,
                    size: size(id, &edge.size)?,
                    corners: edge.corners.clone(),
                })
            }
            None => None,
        };
        Ok(Part {
            name: self.name.clone(),
            parameters,
            outline,
            thickness,
            cuts,
            repeats,
            finish,
            order: self.order.clone(),
        })
    }

    fn values(&self) -> Vec<(Name, &T)> {
        let mut values = Vec::new();
        let Ok(_) = self.try_map(|name, value| {
            values.push((name, value));
            Ok::<_, Infallible>(())
        });
        values
    }

    /// Every size with its name, in the order of the tree
    pub fn sizes(&self) -> Vec<(SizeId, &T)> {
        let values = self.values().into_iter();
        let sizes = values.filter_map(|(name, value)| match name {
            Name::Size(id) => Some((id, value)),
            Name::Parameter(_) | Name::Gap(_) | Name::Turn(_) => None,
        });
        sizes.collect()
    }

    /// The numbers of places of the patterns, which are dimensions too but no lengths
    pub fn counts(&self) -> Vec<(SizeId, Count)> {
        let repeats = self.repeats.iter().enumerate();
        let counts = repeats.flat_map(|(at, repeat)| {
            let first = (SizeId::count(at, Way::First), repeat.first.count);
            let second = repeat.second.as_ref();
            let second = second.map(|row| (SizeId::count(at, Way::Second), row.count));
            std::iter::once(first).chain(second)
        });
        counts.collect()
    }

    /// Every size and count in the order in which the tree writes its dimensions, which gives them their ids
    pub(crate) fn dimensions(&self) -> Vec<SizeId> {
        let mut found: Vec<_> = self.sizes().into_iter().map(|(id, _)| id).collect();
        found.extend(self.counts().into_iter().map(|(id, _)| id));
        // a pattern has the count and then the spacing of each direction, and its places are the two counts first
        found.sort_by_key(|id| match id.owner {
            Owner::Repeat(_) => (id.owner, id.place % 2, id.place),
            _ => (id.owner, 0, id.place),
        });
        let order = self.owners();
        found.retain(|id| order.contains(&id.owner));
        found.sort_by_key(|id| order.iter().position(|owner| *owner == id.owner));
        found
    }

    /// The features and sketches in the order of the tree
    pub(crate) fn owners(&self) -> Vec<Owner> {
        self.order.clone()
    }

    /// The features that change the solid, in order
    pub(crate) fn steps(&self) -> Vec<Owner> {
        let owners = self.owners().into_iter();
        owners.filter(|owner| owner.is_step()).collect()
    }
}

impl Part<Size> {
    /// Works out every size and checks that the steps can be built
    pub fn solve(&self) -> Result<Solved> {
        let relations = Relations::solve(&self.values())?;
        let part = self.try_map(|name, _| {
            let value = relations.value(&name).ok_or_eyre("unsolved size")?;
            Ok::<_, eyre::Report>(Millimetres::new(value))
        })?;
        check(&part)?;
        Ok(Solved { part, relations })
    }
}

/// The value of `name`, following equations through `trail`
fn value(
    name: &Name,
    values: &BTreeMap<Name, &Size>,
    known: &mut BTreeMap<Name, f64>,
    trail: &mut Vec<Name>,
    equations: &mut Vec<(Name, Formula)>,
) -> Result<f64> {
    if let Some(value) = known.get(name) {
        return Ok(*value);
    }
    ensure!(!trail.contains(name), "{name} depends on itself");
    let found = match values.get(name) {
        None => bail!("an equation uses {name}, which the part doesn't have"),
        Some(Size::Driving(value)) => {
            if matches!(name, Name::Parameter(_)) {
                equations.push((name.clone(), Formula::mm(*value)));
            }
            *value
        }
        Some(Size::Driven(formula)) => {
            trail.push(name.clone());
            let found = formula.value(|of| value(of, values, known, trail, equations))?;
            trail.pop();
            // emit once, after solving every symbol on the right side
            equations.push((name.clone(), formula.clone()));
            found
        }
    };
    ensure!(
        found.is_finite() && (!matches!(name, Name::Size(_)) || found > 0.0),
        "{name} must be more than zero, and is {found}"
    );
    known.insert(name.clone(), found);
    Ok(found)
}

/// Named values with the equations that tie them together
#[derive(Debug, Clone, PartialEq)]
pub struct Relations {
    equations: Vec<(Name, Formula)>,
    values: BTreeMap<Name, f64>,
}

impl Relations {
    /// Works out every value, in the order of `sizes`
    pub(super) fn solve(sizes: &[(Name, &Size)]) -> Result<Self> {
        let named: BTreeMap<_, _> = sizes.iter().cloned().collect();
        ensure!(
            named.len() == sizes.len(),
            "two parameters have the same name"
        );
        let mut values = BTreeMap::new();
        let mut equations = Vec::new();
        for (name, _) in sizes {
            value(name, &named, &mut values, &mut Vec::new(), &mut equations)?;
        }
        Ok(Self { equations, values })
    }

    /// Each equation follows all the equations it reads
    pub fn equations(&self) -> &[(Name, Formula)] {
        &self.equations
    }

    /// The value of a length in millimetres, of an angle in degrees, or of a number
    pub fn value(&self, name: &Name) -> Option<f64> {
        self.values.get(name).copied()
    }
}

/// A part whose sizes are numbers, whose steps can all be built, and whose equations hold
#[derive(Debug, Clone, PartialEq)]
pub struct Solved {
    part: Part<Millimetres>,
    relations: Relations,
}

impl Solved {
    /// The steps with their sizes
    pub fn part(&self) -> &Part<Millimetres> {
        &self.part
    }

    /// The equations and the value of every name
    pub fn relations(&self) -> &Relations {
        &self.relations
    }

    /// Each equation follows all the equations it reads
    pub fn equations(&self) -> &[(Name, Formula)] {
        self.relations.equations()
    }

    /// The value of a size or a parameter in millimetres
    pub fn value(&self, name: &Name) -> Option<f64> {
        self.relations.value(name)
    }

    /// The volume in cubic millimetres, from formulas and not from the saved solid
    pub fn volume(&self) -> f64 {
        let part = &self.part;
        let thickness = part.thickness.value();
        let outline = Sketch::outline(&part.outline).corners();
        // a finished edge takes material from an outside corner and adds it to an inside one
        let finished = |corners: &BTreeSet<usize>, missing: f64| -> f64 {
            let turns = corners.iter().map(|at| turn(&outline, *at));
            turns
                .map(|left| if left { missing } else { -missing })
                .sum()
        };
        let removed = part.finish.as_ref().map_or(0.0, |edge| {
            let size = edge.size.value();
            let factor = match edge.kind {
                FinishKind::Round => 1.0 - PI / 4.0,
                FinishKind::Bevel => 0.5,
            };
            finished(&edge.corners, factor * size * size)
        });
        let cut = |cut: &Cut<Millimetres>| {
            let area = match &cut.shape {
                Shape::Circle { diameter, .. } => PI * diameter.value() * diameter.value() / 4.0,
                Shape::Rectangle { sides: [x, y], .. } => x.value() * y.value(),
                Shape::Square { side, .. } => side.value() * side.value(),
            };
            area * match &cut.reach {
                Reach::Blind(depth) | Reach::FromTop(depth) => depth.value(),
                Reach::Through | Reach::ThroughFromTop => thickness,
            }
        };
        let cuts: f64 = part.cuts.iter().map(cut).sum();
        let repeats = part.repeats.iter();
        let copies: f64 = repeats
            .map(|repeat| repeat.copies().len() as f64 * cut(&part.cuts[repeat.cut]))
            .sum();
        (area(&outline) - removed) * thickness - cuts - copies
    }
}

/// The area inside corners that run counter-clockwise
fn area(corners: &[[f64; 2]]) -> f64 {
    let next = corners.iter().cycle().skip(1);
    let parts = corners.iter().zip(next);
    parts.map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>() / 2.0
}

/// If the outline turns left at the end of side `at`, so that the corner points outwards
pub(crate) fn turn(corners: &[[f64; 2]], at: usize) -> bool {
    let count = corners.len();
    let [a, b, c] = [at, at + 1, at + 2].map(|at| corners[at % count]);
    (b[0] - a[0]) * (c[1] - b[1]) > (b[1] - a[1]) * (c[0] - b[0])
}
