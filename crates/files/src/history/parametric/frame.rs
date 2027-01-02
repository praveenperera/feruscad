//! Parametric directions and datum planes for sketch supports

use std::collections::BTreeSet;

use feruscad_kernel::{Affine, Axis, Direction, Placement, Plane, PlaneName, ShapeError, v3};
use feruscad_units::Dimension;

use super::formula::Parameters;
use super::sketch::Sized;
use super::{Formula, FormulaError, Key};

/// How close a plane normal can get to world Z before it counts as level, matching `feruscad::Plane::facing`
const LEVEL: f64 = 1e-4;

/// A world coordinate axis with sign
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CardinalAxis {
    /// Positive X
    PosX,
    /// Negative X
    NegX,
    /// Positive Y
    PosY,
    /// Negative Y
    NegY,
    /// Positive Z
    PosZ,
    /// Negative Z
    NegZ,
}

impl CardinalAxis {
    /// The unit direction along this axis
    pub fn direction(self) -> Direction {
        match self {
            Self::PosX => Direction::X,
            Self::NegX => Direction::X.reversed(),
            Self::PosY => Direction::Y,
            Self::NegY => Direction::Y.reversed(),
            Self::PosZ => Direction::Z,
            Self::NegZ => Direction::Z.reversed(),
        }
    }

    /// The opposite world axis
    pub fn reversed(self) -> Self {
        match self {
            Self::PosX => Self::NegX,
            Self::NegX => Self::PosX,
            Self::PosY => Self::NegY,
            Self::NegY => Self::PosY,
            Self::PosZ => Self::NegZ,
            Self::NegZ => Self::PosZ,
        }
    }
}

/// A change to a body in part coordinates. Only rigid motions can be composed or used for printing.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedTransform {
    /// A single solid operation, only valid as a standalone body step.
    ShapeOp(Box<super::PlannedShapeOp>),
    /// Shift by three signed lengths
    Translate([Formula; 3]),
    /// Turn around a world axis through the origin
    RotateAxis {
        /// Signed axis
        axis: CardinalAxis,
        /// Right-handed angle
        angle: Formula,
    },
    /// Apply each motion in order
    Compose(Vec<Self>),
}

impl PlannedTransform {
    /// Every parameter that the change follows
    pub fn parameters(&self) -> BTreeSet<Key> {
        let all = self.sizes().into_iter();
        all.flat_map(|own| own.formula.parameters()).collect()
    }

    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Translate([x, y, z]) => vec![
                Sized::length("x", x),
                Sized::length("y", y),
                Sized::length("z", z),
            ],
            Self::RotateAxis { angle, .. } => vec![Sized::angle("angle", angle)],
            Self::ShapeOp(op) => op.sizes(),
            Self::Compose(parts) => parts.iter().flat_map(Self::sizes).collect(),
        }
    }
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Translate([x, y, z]) => vec![x, y, z],
            Self::RotateAxis { angle, .. } => vec![angle],
            Self::ShapeOp(op) => op.formulas_mut(),
            Self::Compose(parts) => parts.iter_mut().flat_map(Self::formulas_mut).collect(),
        }
    }
    pub(crate) fn resolve(&self, p: &Parameters) -> Result<Placement, FrameError> {
        let map = match self {
            Self::ShapeOp(_) => {
                return Err(FrameError::Shape(
                    feruscad_kernel::ShapeErrorKind::BadSize.into(),
                ));
            }
            Self::Translate([x, y, z]) => Affine::shift(v3(
                p.as_kind(x, Dimension::LENGTH)?,
                p.as_kind(y, Dimension::LENGTH)?,
                p.as_kind(z, Dimension::LENGTH)?,
            )),
            Self::RotateAxis { axis, angle } => Affine::turn(
                p.as_kind(angle, Dimension::ANGLE)?,
                Axis {
                    direction: axis.direction(),
                    ..Axis::default()
                },
            ),
            Self::Compose(parts) => {
                let mut result = Placement::STILL;
                for part in parts {
                    result = result.then(part.resolve(p)?);
                }
                result.map()
            }
        };
        Placement::new(map)
            .map_err(|_| FrameError::Shape(feruscad_kernel::ShapeErrorKind::OutOfReach.into()))
    }
}

/// A parametric 3D direction
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedDirection {
    /// One of the six signed world axes
    Cardinal(CardinalAxis),
    /// The direction from the origin toward a parametric 3D point (lengths in mm)
    Vector([Formula; 3]),
}

impl PlannedDirection {
    /// The opposite direction
    pub fn reversed(&self) -> Self {
        match self {
            Self::Cardinal(axis) => Self::Cardinal(axis.reversed()),
            Self::Vector([x, y, z]) => Self::Vector([-x.clone(), -y.clone(), -z.clone()]),
        }
    }

    /// Whether every coordinate formula is fixed (no parameter references)
    pub fn is_fixed(&self) -> bool {
        match self {
            Self::Cardinal(_) => true,
            Self::Vector(coords) => coords.iter().all(Formula::is_fixed),
        }
    }

    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Cardinal(_) => Vec::new(),
            Self::Vector([x, y, z]) => vec![
                Sized::length("dir_x", x),
                Sized::length("dir_y", y),
                Sized::length("dir_z", z),
            ],
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Cardinal(_) => Vec::new(),
            Self::Vector([x, y, z]) => vec![x, y, z],
        }
    }

    pub(crate) fn resolve(&self, parameters: &Parameters) -> Result<Direction, FrameError> {
        match self {
            Self::Cardinal(axis) => Ok(axis.direction()),
            Self::Vector([x, y, z]) => {
                let x = parameters.as_kind(x, Dimension::LENGTH)?;
                let y = parameters.as_kind(y, Dimension::LENGTH)?;
                let z = parameters.as_kind(z, Dimension::LENGTH)?;
                Ok(Direction::new(v3(x, y, z))?)
            }
        }
    }
}

/// Why a parametric datum plane or direction could not be resolved for the current sizes
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FrameError {
    Formula(FormulaError),
    Shape(ShapeError),
}

impl From<FormulaError> for FrameError {
    fn from(own: FormulaError) -> Self {
        Self::Formula(own)
    }
}

impl From<ShapeError> for FrameError {
    fn from(own: ShapeError) -> Self {
        Self::Shape(own)
    }
}

/// A datum plane defined by a parametric origin, outward normal and optional sketch X direction
#[derive(Clone, Debug, PartialEq)]
pub struct FacingPlane {
    /// Sketch origin in part coordinates
    pub origin: [Formula; 3],
    /// Outward plane normal
    pub normal: PlannedDirection,
    /// Optional sketch x direction projected onto the plane
    pub x: Option<PlannedDirection>,
}

/// A parametric datum plane on which a sketch lies
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedPlane {
    /// A standard plane through the origin with an optional signed offset along its normal
    Canonical {
        /// Standard plane orientation
        plane: PlaneName,
        /// Optional signed offset along the plane normal
        offset: Option<Box<Formula>>,
    },
    /// A plane through a parametric origin facing a direction, using the Z-up convention
    /// (`x = Z x normal`, or `+X` when level) unless overridden by `x`
    Facing(Box<FacingPlane>),
    /// The seam follows the kernel cylinder axis convention
    Axial {
        /// Start of the cylinder
        origin: Box<[Formula; 3]>,
        /// Direction from start to end
        normal: Box<PlannedDirection>,
    },
}

impl From<PlaneName> for PlannedPlane {
    fn from(plane: PlaneName) -> Self {
        Self::canonical(plane)
    }
}

impl PlannedPlane {
    /// A standard plane through the origin without offset
    pub fn canonical(plane: PlaneName) -> Self {
        Self::Canonical {
            plane,
            offset: None,
        }
    }

    /// A standard plane moved by a signed length along its normal
    pub fn canonical_offset(plane: PlaneName, offset: Formula) -> Self {
        Self::Canonical {
            plane,
            offset: Some(Box::new(offset)),
        }
    }

    /// The ground XY plane through the origin
    pub fn xy() -> Self {
        Self::canonical(PlaneName::Xy)
    }

    /// The ground XY plane offset along +Z
    pub fn xy_offset(offset: Formula) -> Self {
        Self::canonical_offset(PlaneName::Xy, offset)
    }

    /// A plane through `origin` facing `normal`, using Z-up sketch orientation
    pub fn facing(origin: [Formula; 3], normal: PlannedDirection) -> Self {
        Self::Facing(Box::new(FacingPlane {
            origin,
            normal,
            x: None,
        }))
    }

    /// The same plane with sketch x aligned along `x`
    pub fn with_x(self, x: PlannedDirection) -> Self {
        match self {
            Self::Axial { origin, normal } => Self::facing(*origin, *normal).with_x(x),
            Self::Facing(mut facing) => {
                facing.x = Some(x);
                Self::Facing(facing)
            }
            Self::Canonical { plane, offset } => {
                let normal_axis = canonical_normal(plane);
                let dist = offset.map(|b| *b).unwrap_or_else(|| Formula::mm(0.));
                let zero = Formula::mm(0.);
                let origin = match normal_axis {
                    CardinalAxis::PosX => [dist, zero.clone(), zero],
                    CardinalAxis::NegX => [-dist, zero.clone(), zero],
                    CardinalAxis::PosY => [zero.clone(), dist, zero],
                    CardinalAxis::NegY => [zero.clone(), -dist, zero],
                    CardinalAxis::PosZ => [zero.clone(), zero, dist],
                    CardinalAxis::NegZ => [zero.clone(), zero, -dist],
                };
                Self::Facing(Box::new(FacingPlane {
                    origin,
                    normal: PlannedDirection::Cardinal(normal_axis),
                    x: Some(x),
                }))
            }
        }
    }

    /// Returns the canonical plane name and optional offset when this plane uses the canonical fast path
    pub fn canonical_plane(&self) -> Option<(PlaneName, Option<&Formula>)> {
        match self {
            Self::Canonical { plane, offset } => Some((*plane, offset.as_deref())),
            Self::Axial { .. } | Self::Facing(_) => None,
        }
    }

    /// Whether this plane is the unoffset ground XY plane
    pub fn is_canonical_xy(&self) -> bool {
        matches!(
            self,
            Self::Canonical {
                plane: PlaneName::Xy,
                offset: None,
            }
        )
    }

    /// Signed normal offset for canonical planes, or None for arbitrary facing planes
    pub fn offset(&self) -> Option<&Formula> {
        match self {
            Self::Canonical { offset, .. } => offset.as_deref(),
            Self::Axial { .. } | Self::Facing(_) => None,
        }
    }

    pub(crate) fn has_zero_offset(&self, parameters: &Parameters) -> bool {
        matches!(
            self,
            Self::Canonical {
                offset: Some(offset),
                ..
            } if parameters.is_zero(offset)
        )
    }

    pub(crate) fn clear_offset(&mut self) {
        if let Self::Canonical { offset, .. } = self {
            *offset = None;
        }
    }

    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Canonical { offset, .. } => offset
                .as_deref()
                .into_iter()
                .map(|f| Sized::length("offset", f))
                .collect(),
            Self::Axial { origin, normal } => {
                let [x, y, z] = origin.as_ref();
                let mut all = vec![
                    Sized::length("origin_x", x),
                    Sized::length("origin_y", y),
                    Sized::length("origin_z", z),
                ];
                all.extend(normal.sizes());
                all
            }
            Self::Facing(facing) => {
                let mut all = vec![
                    Sized::length("origin_x", &facing.origin[0]),
                    Sized::length("origin_y", &facing.origin[1]),
                    Sized::length("origin_z", &facing.origin[2]),
                ];
                all.extend(facing.normal.sizes());
                if let Some(x) = &facing.x {
                    all.extend(x.sizes());
                }
                all
            }
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Canonical { offset, .. } => offset.as_deref_mut().into_iter().collect(),
            Self::Axial { origin, normal } => {
                let mut all: Vec<_> = origin.iter_mut().collect();
                all.extend(normal.formulas_mut());
                all
            }
            Self::Facing(facing) => {
                let [ox, oy, oz] = &mut facing.origin;
                let mut all = vec![ox, oy, oz];
                all.extend(facing.normal.formulas_mut());
                if let Some(x) = &mut facing.x {
                    all.extend(x.formulas_mut());
                }
                all
            }
        }
    }

    pub(crate) fn resolve(&self, parameters: &Parameters) -> Result<Plane, FrameError> {
        match self {
            Self::Canonical { plane, offset } => {
                let dist = match offset.as_deref() {
                    Some(f) => parameters.as_kind(f, Dimension::LENGTH)?,
                    None => 0.0,
                };
                Ok(Plane::named(*plane, dist)?)
            }
            Self::Axial { origin, normal } => {
                let [x, y, z] = origin.as_ref();
                let at = v3(
                    parameters.as_kind(x, Dimension::LENGTH)?,
                    parameters.as_kind(y, Dimension::LENGTH)?,
                    parameters.as_kind(z, Dimension::LENGTH)?,
                );
                let axis = normal.resolve(parameters)?;
                Ok(if axis.vector().z == 1. {
                    Plane::new(at, Direction::X, Direction::Z)?
                } else {
                    Plane::facing(at, axis)?
                })
            }
            Self::Facing(facing) => {
                let ox = parameters.as_kind(&facing.origin[0], Dimension::LENGTH)?;
                let oy = parameters.as_kind(&facing.origin[1], Dimension::LENGTH)?;
                let oz = parameters.as_kind(&facing.origin[2], Dimension::LENGTH)?;
                let normal = facing.normal.resolve(parameters)?;
                let x_dir = match &facing.x {
                    Some(x) => x.resolve(parameters)?,
                    None => {
                        let right = Direction::Z.vector().cross(normal.vector());
                        if right.len() < LEVEL {
                            Direction::X
                        } else {
                            Direction::new(right)?
                        }
                    }
                };
                Ok(Plane::new(v3(ox, oy, oz), x_dir, normal)?)
            }
        }
    }
}

fn canonical_normal(plane: PlaneName) -> CardinalAxis {
    match plane {
        PlaneName::Xy => CardinalAxis::PosZ,
        PlaneName::Yz => CardinalAxis::PosX,
        PlaneName::Zx => CardinalAxis::PosY,
        PlaneName::Xz => CardinalAxis::NegY,
        PlaneName::Yx => CardinalAxis::NegZ,
        PlaneName::Zy => CardinalAxis::NegX,
    }
}
