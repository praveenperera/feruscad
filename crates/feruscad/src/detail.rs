//! Drawings, grips and textures on the faces of a solid

mod fault;
mod free;
mod grip;
mod inlay;
mod nozzle;
mod texture;

use std::sync::Arc;

use feruscad_files::parametric::surface_detail::DetailSide;
use feruscad_kernel::{self as kernel, DetailErrorKind, MOST_STRETCH, Tolerance};
use feruscad_units::{Length, Quantity};

use crate::digest::{Digested, Digester};
use crate::drawing::{Drawing, Loop};
use crate::fault::{Fault, FaultCode, Result};
use crate::operation::{Dependencies, Transform};
use crate::parametric::{DetailPlace, DetailWork, SkinOrigin};
use crate::path::Path;
use crate::place::{Direction, Plane};
use crate::point::{Point2, Point3};
use crate::solid::Solid;
use crate::wire::Wire;
use fault::{Made, Step};

pub use free::FreeSkin;
pub use grip::{Grip, GripEnd, GripPattern, Gripped};
pub use inlay::{Inlaid, Inlay, InlayFit, InlayLip};
pub use kernel::{PrintedFace, ReliefPrint};
pub use nozzle::{DrawnWidth, GripPrint, Legibility, Nozzle, TexturePrint};
pub use texture::{HeightMap, OpenEnds, Texture, TextureSpan, Textured, WholeSkin};

/// A place on a face where a flat drawing lies
///
/// The origin of the drawing is at the place, its x runs to the right for a reader in front of the
/// face, and its y runs up. A cylinder and a cone bend the drawing like a sheet of paper, so all
/// lengths stay. A ball keeps the distance and the direction of each point from the place, and any
/// other face that turns around an axis keeps lengths along its side and around the place. It fits
/// the solid that it was made from and everything made from that one, so several drawings can share
/// it
#[derive(Clone, Debug)]
pub struct Skin(Arc<kernel::Skin>, Option<SkinOrigin>);

impl PartialEq for Skin {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Digested for Skin {
    fn digest_into(&self, d: &mut Digester) {
        // the frame on the parent fixes the place and orientation of the drawing
        d.text("skin");
        for p in [kernel::v2(0., 0.), kernel::v2(1., 0.), kernel::v2(0., 1.)] {
            self.0.place(p, 0.).digest_into(d);
        }
        self.0.place(kernel::v2(0., 0.), 1.).digest_into(d);
    }
}

impl Digested for Projection {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            plane,
            most_stretch,
        } = self;
        plane.digest_into(d);
        d.number(*most_stretch);
    }
}

impl Skin {
    fn record(
        &self,
        made: Solid,
        base: &Solid,
        drawing: &Drawing,
        kind: crate::OperationKind,
        depth: Option<Length>,
    ) -> Solid {
        let drawn = drawing.1.clone();
        let side = match (kind, depth) {
            (crate::OperationKind::Raised, Some(depth)) => Some((DetailSide::Raised, depth)),
            (crate::OperationKind::Engraved, Some(depth)) => Some((DetailSide::Engraved, depth)),
            _ => None,
        };
        match &self.1 {
            Some(own) if own.is_face_of(base) && drawing.1.is_plain_text() => {
                let edit = crate::parametric::Edit::Letters(drawn, own.at, own.up, kind, depth);
                made.wave_edit(base, edit)
            }
            _ => made.detailed(
                base,
                DetailPlace::on(self, base),
                match side {
                    Some((side, depth)) => DetailWork::Drawn(drawn, side, depth),
                    None => DetailWork::Pierced(drawn),
                },
            ),
        }
    }

    pub(crate) fn origin(&self) -> Option<&SkinOrigin> {
        self.1.as_ref()
    }

    pub(crate) fn of_kernel(skin: &kernel::Skin) -> Self {
        Self(Arc::new(skin.clone()), None)
    }

    /// The place on the part for a point of the drawing, at a height over the surface
    pub fn place(&self, at: impl Into<Point2>, height: Length) -> Point3 {
        self.0.place(at.into().into(), height.in_mm()).into()
    }

    /// The point of the drawing for a place, straight under it on the surface
    pub fn point(&self, place: impl Into<Point3>) -> Point2 {
        self.0.point(place.into().into()).into()
    }

    /// The radius for [`TextOptions::bend`](crate::TextOptions::bend) that keeps a line of text level
    /// around a cone, where a straight line climbs away from the edge of the part. `None` on other
    /// faces, and where the text does not stand upright on the cone
    ///
    /// Leave the text at its start, which then lies at the place
    pub fn bend(&self) -> Option<Length> {
        self.0.bend().map(Length::mm)
    }

    /// The length of one turn around the part at the origin. `None` on a flat face and on a ball
    ///
    /// A drawing that runs around the part has to be shorter
    pub fn turn_length(&self) -> Option<Length> {
        self.0.turn_length().map(Length::mm)
    }
}

/// Lines on faces
impl Path {
    /// Lays it on a face, where it bends as a drawing does. A slanted line on a cylinder becomes a
    /// screw line, and may go around several times
    pub fn on_skin(&self, on: &Skin) -> Result<Wire> {
        line(self.0.on_skin(&on.0))
    }
}

/// Outlines on faces
impl Loop {
    /// Lays it on a face as a closed wire, where it bends as a drawing does
    pub fn on_skin(&self, on: &Skin) -> Result<Wire> {
        line(self.0.loops()[0].on_skin(&on.0))
    }
}

fn line(made: Made<kernel::Wire>) -> Result<Wire> {
    made.map(Wire::of_kernel).map_err(|e| Step::Line.fault(e))
}

/// How a drawing falls onto a part: straight along the normal of a plane, against its direction
///
/// The fall starts at the plane. Each area lands on the first surface below it, and what lies over
/// the plane does not count, so a plane between a roof and a floor puts the drawing on the floor. A
/// plane inside of the material is refused, and so is an area that would land on two pieces of
/// surface
///
/// A plane does for one, with a stretch of up to 1.25
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    plane: Plane,
    most_stretch: f64,
}

impl From<Plane> for Projection {
    fn from(plane: Plane) -> Self {
        Self {
            plane,
            most_stretch: MOST_STRETCH,
        }
    }
}

impl Projection {
    fn place(self) -> Option<Arc<DetailPlace>> {
        DetailPlace::along(self.plane.0, self.most_stretch)
    }

    /// The same for a surface that leans more. A line of the drawing may get so many times as long,
    /// and the detail so many times as thin
    pub fn with_stretch(self, most: f64) -> Result<Self> {
        let is_stretch = most.is_finite() && most >= 1.0;
        if !is_stretch {
            let reason = format!("a stretch of {most} is not a number from 1 on");
            return Err(Fault::new(FaultCode::OutOfRange, "projection", reason)
                .measured(Quantity::number(most), Quantity::number(1.0)));
        }
        Ok(Self {
            most_stretch: most,
            ..self
        })
    }
}

/// A solid with a drawing that fell onto it
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Projected {
    /// The part with the drawing
    pub solid: Solid,
    /// How many times as long a line gets where the surface leans the most. 1 where it faces the
    /// drawing
    pub longest_stretch: f64,
    /// The least height or depth, measured square to the surface
    pub least_depth: Length,
}

impl Projected {
    fn of_kernel(
        op: Dependencies,
        p: kernel::Projected,
        base: &Solid,
        by: Projection,
        work: DetailWork,
    ) -> Self {
        let made = op.named(p.solid, "projected drawing");
        Self {
            solid: made.detailed(base, by.place(), work),
            longest_stretch: p.longest_stretch,
            least_depth: Length::mm(p.least_depth),
        }
    }
}

/// Drawings on its faces
impl Solid {
    /// Finds the face at a place, up to 0.1 mm away, to lay a drawing onto it. `up` is the direction
    /// where the y of the drawing points, or as near to it as the face allows
    ///
    /// Works on flat faces and on all that turn around an axis: cylinders, cones, balls, rings and
    /// the sides of a vase, from outside and in a hole
    pub fn skin_at(&self, at: impl Into<Point3>, up: Direction) -> Result<Skin> {
        let at = at.into();
        let found = self.0.skin_at(at.into(), up.0);
        let other = "drop the drawing onto the face along a direction instead";
        found
            .map(|s| Skin(Arc::new(s), Some(SkinOrigin::new(self, at, up, None))))
            .map_err(|e| self.skin_fault("place on a face", e, other))
    }

    /// Raises a drawing from a face. The height is the same everywhere, square to the face
    ///
    /// All areas that belong together go into one call, which keeps them apart
    pub fn raised(&self, drawing: &Drawing, on: &Skin, height: Length) -> Result<Self> {
        let areas = drawing.0.profiles();
        Step::Raise
            .at_depth(height, |mm| {
                self.0.raised(areas, &on.0, mm, Tolerance::STANDARD)
            })
            .map(|s| {
                let made = Transform::Raised
                    .on(self, [])
                    .with(drawing)
                    .with(on)
                    .with(&height)
                    .finish(s);
                on.record(
                    made,
                    self,
                    drawing,
                    crate::OperationKind::Raised,
                    Some(height),
                )
            })
    }

    /// Engraves a drawing into a face. The depth is the same everywhere, square to the face
    ///
    /// The floor has to stay whole. A cut that comes out on another side is refused with the
    /// deepest one that does not
    pub fn engraved(&self, drawing: &Drawing, on: &Skin, depth: Length) -> Result<Self> {
        let areas = drawing.0.profiles();
        Step::Engrave
            .at_depth(depth, |mm| {
                self.0.engraved(areas, &on.0, mm, Tolerance::STANDARD)
            })
            .map(|s| {
                let made = Transform::Engraved
                    .on(self, [])
                    .with(drawing)
                    .with(on)
                    .with(&depth)
                    .finish(s);
                on.record(
                    made,
                    self,
                    drawing,
                    crate::OperationKind::Engraved,
                    Some(depth),
                )
            })
    }

    /// Cuts a drawing through the wall below a face, such as a slot into a tube
    ///
    /// It goes in square to the face and ends in the first space behind the wall, so the far side
    /// of a tube stays whole
    pub fn pierced(&self, drawing: &Drawing, on: &Skin) -> Result<Self> {
        let made = self
            .0
            .pierced(drawing.0.profiles(), &on.0, Tolerance::STANDARD);
        made.map(|s| {
            let made = Transform::Pierced
                .on(self, [])
                .with(drawing)
                .with(on)
                .finish(s);
            on.record(made, self, drawing, crate::OperationKind::Pierced, None)
        })
        .map_err(|e| {
            let fault = Step::Pierce.fault(e);
            match e.kind {
                DetailErrorKind::TooDeep => fault
                    .hint("there is no space behind it. Cut a long solid out of the part instead"),
                _ => fault,
            }
        })
    }

    /// Raises a drawing that falls onto a part of any shape. The height is along the fall
    ///
    /// Seen from the plane the drawing keeps its outline
    pub fn raised_along(
        &self,
        drawing: &Drawing,
        by: impl Into<Projection>,
        height: Length,
    ) -> Result<Projected> {
        let by = by.into();
        let areas = drawing.0.profiles();
        Step::RaiseAlong
            .at_depth(height, |mm| {
                self.0
                    .raised_along(areas, by.plane.0, mm, by.most_stretch, Tolerance::STANDARD)
            })
            .map(|p| {
                Projected::of_kernel(
                    Transform::RaisedAlong
                        .on(self, [])
                        .with(drawing)
                        .with(&by)
                        .with(&height),
                    p,
                    self,
                    by,
                    DetailWork::Drawn(drawing.1.clone(), DetailSide::Raised, height),
                )
            })
    }

    /// Engraves a drawing that falls onto a part of any shape. The depth is along the fall
    ///
    /// Seen from the plane the drawing keeps its outline
    pub fn engraved_along(
        &self,
        drawing: &Drawing,
        by: impl Into<Projection>,
        depth: Length,
    ) -> Result<Projected> {
        let by = by.into();
        let areas = drawing.0.profiles();
        Step::EngraveAlong
            .at_depth(depth, |mm| {
                self.0
                    .engraved_along(areas, by.plane.0, mm, by.most_stretch, Tolerance::STANDARD)
            })
            .map(|p| {
                Projected::of_kernel(
                    Transform::EngravedAlong
                        .on(self, [])
                        .with(drawing)
                        .with(&by)
                        .with(&depth),
                    p,
                    self,
                    by,
                    DetailWork::Drawn(drawing.1.clone(), DetailSide::Engraved, depth),
                )
            })
    }
}
