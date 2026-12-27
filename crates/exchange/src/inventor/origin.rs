//! The planes, axes and the point that every document starts with
//!
//! A part keeps them in a folder of the history, and an assembly right below its root
type Space = [f64; 3];

use super::{
    bytes::Id,
    class,
    records::{LIST, Records, Ref, refs},
};

/// One thing at the origin
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// The plane across this axis
    Plane(Axis),
    /// This axis
    Line(Axis),
    /// Where the axes meet
    Point,
}

/// An axis of the document
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    const fn vector(self) -> Space {
        match self {
            Self::X => [1.0, 0.0, 0.0],
            Self::Y => [0.0, 1.0, 0.0],
            Self::Z => [0.0, 0.0, 1.0],
        }
    }

    /// Two directions along the plane across it, as Inventor stores them
    const fn along(self) -> [Space; 2] {
        match self {
            Self::X => [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            Self::Y => [[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            Self::Z => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        }
    }
}

impl Item {
    /// All seven in the order that Inventor keeps them in
    pub const ALL: [Self; 7] = [
        Self::Plane(Axis::X),
        Self::Plane(Axis::Y),
        Self::Plane(Axis::Z),
        Self::Line(Axis::X),
        Self::Line(Axis::Y),
        Self::Line(Axis::Z),
        Self::Point,
    ];

    /// Name that the user sees
    pub const fn name(self) -> &'static str {
        match self {
            Self::Plane(Axis::X) => "YZ Plane",
            Self::Plane(Axis::Y) => "XZ Plane",
            Self::Plane(Axis::Z) => "XY Plane",
            Self::Line(Axis::X) => "X Axis",
            Self::Line(Axis::Y) => "Y Axis",
            Self::Line(Axis::Z) => "Z Axis",
            Self::Point => "Center Point",
        }
    }

    /// Class of its record
    pub const fn class(self) -> Id {
        match self {
            Self::Plane(_) => class::PLANE,
            Self::Line(_) => class::AXIS,
            Self::Point => class::WORK_POINT,
        }
    }

    /// Number that the browser has for it
    pub const fn kind(self) -> u32 {
        match self {
            Self::Plane(Axis::Z) => 6,
            Self::Plane(Axis::Y) => 7,
            Self::Plane(Axis::X) => 8,
            Self::Line(Axis::X) => 9,
            Self::Line(Axis::Y) => 10,
            Self::Line(Axis::Z) => 11,
            Self::Point => 12,
        }
    }
}

/// Adds all of them with their names, in the order of [`Item::ALL`]
pub fn write(out: &mut Records) -> [Ref; 7] {
    Item::ALL.map(|item| {
        let [at, label] = [item.class(), class::LABEL].map(|class| out.arena.reserve(class));
        let mut w = out.head(at, label, 0x0002_0200);
        w.i32(-1).i32(-1).u32(match item {
            Item::Plane(_) => 0x0042_8000,
            Item::Line(_) => 0x0042_4000,
            Item::Point => 0x0002_2000,
        });
        // nothing that it was copied from, and two numbers that are zero in most planes
        w.u32(0).u32(0).u32(0);
        match item {
            Item::Plane(axis) => {
                let [u, v] = axis.along();
                w.u32(0);
                for value in [[0.0; 3], u, v].iter().flatten() {
                    w.f64(*value);
                }
            }
            Item::Line(axis) => {
                refs(&mut w, LIST, &[]);
                // it is drawn from one centimetre before the origin to one behind it
                let ends = [
                    axis.vector().map(|it| -it),
                    axis.vector().map(|it| 2.0 * it),
                ];
                for value in ends.iter().flatten() {
                    w.f64(value + 0.0);
                }
                w.u8(0);
            }
            Item::Point => {
                w.f64(0.0).f64(0.0).f64(0.0);
                refs(&mut w, LIST, &[]);
                refs(&mut w, LIST, &[]);
            }
        }
        out.arena.set(at, w);
        out.label(label, at, &[], item.name(), None);
        at
    })
}
