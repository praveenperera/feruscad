//! A joint in the terms that a file of Fusion can state
//!
//! Fusion computes the frame of each side again whenever it computes a design, and only from what
//! the side names: the origin of a component, two of its axes and four sizes. A frame that this
//! cannot state does not exist here, so that no place is only there as a stored value

mod fit;

use eyre::{Result, ensure};
use feruscad_kernel::{Affine, Direction, Placement, V3, v3};

use super::formula::Kind;
use crate::parametric::JointKind;

pub(super) use fit::{Sides, fitted};

/// The two frames cannot name the same physical axis for the joint's Z.
#[derive(Debug, thiserror::Error)]
#[error(
    "Fusion cannot recompute this {0} joint from its origins: the joint axis must coincide with a component axis on both sides"
)]
pub(super) struct NoCommonAxis(JointKind);

/// An axis of a component or of a frame
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Along {
    X,
    Y,
    Z,
}

impl Along {
    /// The direction in its own space
    pub fn vector(self) -> V3 {
        match self {
            Self::X => Direction::X,
            Self::Y => Direction::Y,
            Self::Z => Direction::Z,
        }
        .vector()
    }

    /// The axis of a component that x of a frame lies on before its own turn, when its z lies on this
    /// one. A frame that stands like its component names no axes
    pub fn beside(self) -> Option<Self> {
        match self {
            Self::X => Some(Self::Y),
            Self::Y => Some(Self::X),
            Self::Z => None,
        }
    }
}

/// What a joint leaves free, in the frame of its second side
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Freedom {
    /// Nothing
    Rigid,
    /// A turn around z
    Revolute,
    /// A slide along one axis
    Slider(Along),
    /// A turn around z and a slide along it
    Cylindrical,
    /// A slide along x and y, and a turn around z
    Planar,
}

impl Freedom {
    /// The kind of the joint, whatever its frames are
    pub fn kind(self) -> JointKind {
        match self {
            Self::Rigid => JointKind::Rigid,
            Self::Revolute => JointKind::Revolute,
            Self::Slider(_) => JointKind::Slider,
            Self::Cylindrical => JointKind::Cylindrical,
            Self::Planar => JointKind::Planar,
        }
    }
}

/// A frame that sizes move away from the origin of a component
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Origin<S> {
    /// The axis of the component that its z lies on
    pub up: Along,
    /// Whether it is turned over around its x at the end
    pub is_flipped: bool,
    /// The angle around that axis
    pub turn: S,
    /// How far it is along its own three axes
    pub shift: [S; 3],
}

/// The frame of one side of a joint
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Frame<S> {
    /// The origin of the component itself
    Plain,
    /// A frame away from it
    Origin(Origin<S>),
}

/// What a size of a joint is for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    /// The angle of a frame, or the one between both frames, around z
    Turn,
    /// The angle between both frames around x
    Tilt,
    /// A length along an axis
    Shift(Along),
}

impl Role {
    /// What it counts
    pub fn kind(self) -> Kind {
        match self {
            Self::Turn | Self::Tilt => Kind::Angle,
            Self::Shift(_) => Kind::Length,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Turn => "angle",
            Self::Tilt => "tilt",
            Self::Shift(Along::X) => "x",
            Self::Shift(Along::Y) => "y",
            Self::Shift(Along::Z) => "z",
        }
    }
}

/// What has a size
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Of {
    /// The frame of the first side
    First,
    /// The frame of the second side
    Second,
    /// The joint between both
    Joint,
}

/// A size of a joint among all of them
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slot {
    pub of: Of,
    pub role: Role,
}

impl Slot {
    /// A word for names of parts of its equation
    pub fn word(self) -> String {
        let word = self.role.word();
        match self.of {
            Of::First => format!("first_{word}"),
            Of::Second => format!("second_{word}"),
            Of::Joint => word.to_owned(),
        }
    }
}

/// A joint whose first frame follows the second one
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Joint<S> {
    /// What it leaves free
    pub freedom: Freedom,
    /// The frames of both sides, each in the space of its component
    pub frames: [Frame<S>; 2],
    /// Extra X alignment found on readback. No supported joint depends on it.
    pub tilt: Option<S>,
    /// How far it is turned around z of the second one
    pub angle: S,
    /// How far it is along the axes of the second one
    pub shift: [S; 3],
}

/// The axes in the order of the lengths along them
const AXES: [Along; 3] = [Along::X, Along::Y, Along::Z];

fn shifted<S, T>(
    of: Of,
    own: &[S; 3],
    by: &mut impl FnMut(Slot, &S) -> Result<T>,
) -> Result<[T; 3]> {
    let [x, y, z] = own;
    let mut one = |along, own| {
        let role = Role::Shift(along);
        by(Slot { of, role }, own)
    };
    Ok([one(Along::X, x)?, one(Along::Y, y)?, one(Along::Z, z)?])
}

impl<S> Frame<S> {
    fn try_map<T>(&self, of: Of, by: &mut impl FnMut(Slot, &S) -> Result<T>) -> Result<Frame<T>> {
        Ok(match self {
            Self::Plain => Frame::Plain,
            Self::Origin(own) => Frame::Origin(Origin {
                up: own.up,
                is_flipped: own.is_flipped,
                shift: shifted(of, &own.shift, by)?,
                turn: by(
                    Slot {
                        of,
                        role: Role::Turn,
                    },
                    &own.turn,
                )?,
            }),
        })
    }

    fn sizes(&self, of: Of) -> impl Iterator<Item = (Slot, &S)> {
        let own = match self {
            Self::Plain => None,
            Self::Origin(own) => Some(own),
        };
        own.into_iter().flat_map(move |own| {
            let lengths = AXES.into_iter().map(Role::Shift).zip(&own.shift);
            let all = lengths.chain([(Role::Turn, &own.turn)]);
            all.map(move |(role, size)| (Slot { of, role }, size))
        })
    }
}

impl<S> Joint<S> {
    /// Older exports put the missing tilt in the two extra joint sizes.
    /// Reading those references does not establish a recomputable direction.
    pub fn check_alignment(&self) -> Result<()> {
        ensure!(
            self.tilt.is_none(),
            "alignAngleX and alignAngleY cannot supply the missing joint axis on Compute All"
        );
        Ok(())
    }

    /// The same joint with its sizes in another form
    pub fn try_map<T>(&self, mut by: impl FnMut(Slot, &S) -> Result<T>) -> Result<Joint<T>> {
        let [first, second] = &self.frames;
        let own = |role| Slot {
            of: Of::Joint,
            role,
        };
        let tilt = self.tilt.as_ref();
        Ok(Joint {
            freedom: self.freedom,
            frames: [
                first.try_map(Of::First, &mut by)?,
                second.try_map(Of::Second, &mut by)?,
            ],
            tilt: tilt.map(|size| by(own(Role::Tilt), size)).transpose()?,
            angle: by(own(Role::Turn), &self.angle)?,
            shift: shifted(Of::Joint, &self.shift, &mut by)?,
        })
    }

    /// All sizes with what they are for
    pub fn sizes(&self) -> impl Iterator<Item = (Slot, &S)> {
        let [first, second] = &self.frames;
        let lengths = AXES.into_iter().map(Role::Shift).zip(&self.shift);
        let own = self.tilt.iter().map(|size| (Role::Tilt, size));
        let own = own.chain([(Role::Turn, &self.angle)]).chain(lengths);
        let own = own.map(|(role, size)| {
            let of = Of::Joint;
            (Slot { of, role }, size)
        });
        let frames = first.sizes(Of::First).chain(second.sizes(Of::Second));
        frames.chain(own)
    }

    /// The joint without the values of its sizes
    pub fn form(&self) -> Result<Joint<()>> {
        self.try_map(|_, _| Ok(()))
    }
}

/// Where a joint has its sides, with lengths in mm
#[derive(Clone, Copy, Debug)]
pub(super) struct Stands {
    /// The frames of both sides, each in the space of its component
    pub frames: [Placement; 2],
    /// The first side in the space of the second one
    pub first: Placement,
}

impl Stands {
    /// Where the free motions start on both sides: the second frame, as each side sees it
    pub fn rests(&self) -> [Placement; 2] {
        let [_, second] = self.frames;
        [second.then(self.first.inverse()), second]
    }
}

/// The turn over around x
fn turned_over() -> Result<Placement> {
    let [x, y, z] = AXES.map(Along::vector);
    turn([x, y * -1.0, z * -1.0])
}

/// A turn that takes the axes to three directions
fn turn([x, y, z]: [V3; 3]) -> Result<Placement> {
    let origin = v3(0.0, 0.0, 0.0);
    Ok(Placement::new(Affine::from_columns(x, y, z, origin)?)?)
}

/// The directions of a frame before its own turn
fn upright(up: Along) -> Result<Placement> {
    let Some(beside) = up.beside() else {
        return Ok(Placement::STILL);
    };
    let (z, x) = (up.vector(), beside.vector());
    turn([x, z.cross(x), z])
}

impl Frame<f64> {
    /// Where the frame is in its component, for lengths in mm and an angle in degrees
    fn stands(&self) -> Result<Placement> {
        let own = match self {
            Self::Plain => return Ok(Placement::STILL),
            Self::Origin(own) => own,
        };
        let [x, y, z] = own.shift;
        let shift = Placement::shift(v3(x, y, z))?;
        let over = if own.is_flipped {
            turned_over()?
        } else {
            Placement::STILL
        };
        let turn = Placement::new(Affine::turn_z(own.turn))?;
        Ok(shift.then(over).then(turn).then(upright(own.up)?))
    }
}

impl Joint<f64> {
    /// Where the sides are for lengths in mm and angles in degrees. The free motions are at 0
    pub fn stands(&self) -> Result<Stands> {
        let [first, second] = [self.frames[0].stands()?, self.frames[1].stands()?];
        let [x, y, z] = self.shift;
        self.check_alignment()?;
        let between = Affine::turn_z(self.angle).then(Affine::shift(v3(x, y, z)));
        Ok(Stands {
            frames: [first, second],
            first: first.inverse().then(Placement::new(between)?).then(second),
        })
    }
}
