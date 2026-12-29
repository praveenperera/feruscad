//! Parts that get longer or shorter where they run straight

use feruscad_kernel::{InspectError, StretchError, StretchErrorKind};
use feruscad_units::Length;

use crate::face::Faces;
use crate::fault::{Fault, FaultCode, FaultPlace, InStep, Result, coded};
use crate::operation::Transform;
use crate::parametric::{AdvancedOp, Dim, ShapeOpRecipe};
use crate::place::{Direction, Plane};
use crate::solid::Solid;

impl Solid {
    /// Moves everything in front of a plane by a distance and fills the gap, so that a part gets
    /// longer and its holes and rounds keep their size
    ///
    /// A distance below zero takes a slab of that thickness out behind the plane. The part has to
    /// run straight there. A plane in the open air between two bodies is refused for both, as
    /// nothing would get longer or shorter. Faces keep their names
    pub fn stretched(&self, at: Plane, by: Length) -> Result<Self> {
        self.stretched_dim(at, by)
    }

    /// Stretch at a plane by a formula-driven distance.
    pub fn stretched_dim(&self, at: Plane, by: impl Into<Dim<Length>>) -> Result<Self> {
        let offset = Length::mm(at.0.origin().dot(at.0.normal().vector()));
        self.stretch_plane(at, offset.into(), by.into())
    }

    /// Stretch across a section at a signed distance along the axis.
    pub fn stretch_dim(
        &self,
        axis: Direction,
        at: impl Into<Dim<Length>>,
        delta: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let at = at.into();
        let plane = Plane(
            feruscad_kernel::Plane::facing(axis.0.vector() * at.value().in_mm(), axis.0)
                .step(STEP)?,
        );
        self.stretch_plane(plane, at, delta.into())
    }

    fn stretch_plane(&self, plane: Plane, at: Dim<Length>, by: Dim<Length>) -> Result<Self> {
        at.tag().with(by.tag()).unmixed().step(STEP)?;
        let made = self
            .0
            .stretched(plane.0, by.value().in_mm())
            .map_err(|e| of_stretch(e, by.value()))?;
        let solid = Transform::Stretch
            .on(self, [])
            .with(&plane)
            .with(&by.value())
            .finish(made);
        Ok(solid.with_shape_op(
            self,
            ShapeOpRecipe::advanced(AdvancedOp::Stretch(plane.normal(), at, by)),
        ))
    }

    /// Moves a flat face along the way it looks, together with the rounds and holes beside it, up
    /// to the nearest place behind it where the part runs straight
    ///
    /// For a distance below zero, the fault says how much can go away at most
    pub fn stretched_at(&self, face: impl Into<Faces>, by: Length) -> Result<Self> {
        let face = face.into();
        let made = self.0.stretched_at(&face.0, by.in_mm());
        made.map(|s| {
            Transform::Stretch
                .on(self, [])
                .faces(self, &face)
                .with(&by)
                .finish(s)
        })
        .map_err(|e| of_stretch(e, by))
    }
}

fn of_stretch(e: StretchError, by: Length) -> Fault {
    use StretchErrorKind as Kind;
    let plain = |code: FaultCode| Fault::new(code, STEP, e.kind.to_string());
    let fault = match e.kind {
        Kind::BadSize => plain(FaultCode::BadSize),
        Kind::Missed => plain(FaultCode::Missed).hint("move the plane into the part"),
        Kind::NotStraight => {
            plain(FaultCode::NotStraight).hint("choose a plane between the holes, rounds and steps")
        }
        Kind::NotFlat => plain(FaultCode::NotFlat),
        // the slab goes away as a whole, so the numbers are both below zero
        Kind::TooLarge { most } => plain(FaultCode::NotStraight).at_least(by, Length::mm(-most)),
        Kind::Faces(kind) => Fault::of_inspect(STEP, InspectError { kind, place: None }),
        Kind::Shape(kind) => {
            let (code, hint) = coded(kind);
            hint.into_iter().fold(plain(code), Fault::hint)
        }
    };
    match e.place {
        Some(p) => fault.at(FaultPlace::Space(p.into())),
        None => fault,
    }
}

const STEP: &str = "stretch";
