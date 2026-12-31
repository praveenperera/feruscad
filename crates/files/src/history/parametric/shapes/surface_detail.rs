//! Skins, drawings, grips, textures and inlays on the faces of a rebuilt solid.
use super::freeform_topo::at;
use super::rebuild::Stage;
use super::terms::*;
use super::*;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

pub use k::HeightMapError;

/// The leans that a groove can have, in degrees.
const LEANS: RangeInclusive<f64> = 5.0..=85.0;

/// A size that can follow the length of the skin it is measured on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AlongSkin<F> {
    /// A length of its own.
    Length(F),
    /// A share of the rebuilt skin from end to end, plus a length. Needs [`SkinReach::Whole`].
    OfSkin {
        /// Times the length of the skin.
        share: F,
        /// Added to that, or taken away when negative.
        plus: F,
    },
}

/// The way that the grooves of a grip run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum GripLean<F> {
    /// Along the axis.
    Straight,
    /// One way, to the left for a negative angle.
    Diagonal(F),
    /// Both ways.
    Diamond(F),
}

/// How a grip ends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum GripStop<F> {
    /// The grooves get shallower over this length.
    RunOut(F),
    /// Full depth to the end of the band.
    Open,
}

/// The sizes of a grip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GripSpec<F> {
    /// The way of the grooves.
    pub lean: GripLean<F>,
    /// From one groove to the next.
    pub pitch: F,
    /// Square to the surface.
    pub depth: F,
    /// Of the band, with the place in its middle.
    pub length: AlongSkin<F>,
    /// The end that the skin points away from.
    pub low: GripStop<F>,
    /// The end that the skin points to.
    pub high: GripStop<F>,
}

/// How far a texture reaches around its place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TextureReach<F> {
    /// This wide.
    Width(F),
    /// All the way around, with so many copies of the map.
    Around(F),
}

/// The sizes of a texture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureSpec<F> {
    /// Across the map.
    pub span: TextureReach<F>,
    /// Along the surface.
    pub height: AlongSkin<F>,
    /// Between the lowest and the highest point of the map.
    pub relief: F,
    /// The largest cell.
    pub cell: F,
    /// Over which the texture runs out at its edges.
    pub fade: F,
    /// The most triangles of the textured face.
    pub most_triangles: F,
}

/// How an inlay meets its body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum InlayHold<F> {
    /// Straight sides without a gap.
    Bonded,
    /// Held by a lip under the surface.
    Lip {
        /// Beyond the drawing.
        width: F,
        /// Under the surface.
        below: F,
    },
    /// Room at the sides and at the floor.
    Gap(F),
}

macro_rules! mapped {
    ($name:ident, $own:ident, $f:ident => $mapped:expr, $all:ident => $visit:expr) => {
        impl<F> $name<F> {
            /// The same with every size converted.
            pub fn try_map<R, E>(
                &self,
                $f: &mut impl FnMut(&F) -> Result<R, E>,
            ) -> Result<$name<R>, E> {
                let $own = self;
                Ok($mapped)
            }

            fn visit<'a>(&'a mut self, $all: &mut Vec<&'a mut F>) {
                let $own = self;
                $visit
            }
        }
    };
}

mapped!(AlongSkin, own, f => match own {
    Self::Length(size) => AlongSkin::Length(f(size)?),
    Self::OfSkin { share, plus } => AlongSkin::OfSkin { share: f(share)?, plus: f(plus)? },
}, all => match own {
    Self::Length(size) => all.push(size),
    Self::OfSkin { share, plus } => all.extend([share, plus]),
});
mapped!(GripLean, own, f => match own {
    Self::Straight => GripLean::Straight,
    Self::Diagonal(angle) => GripLean::Diagonal(f(angle)?),
    Self::Diamond(angle) => GripLean::Diamond(f(angle)?),
}, all => match own {
    Self::Straight => (),
    Self::Diagonal(angle) | Self::Diamond(angle) => all.push(angle),
});
mapped!(GripStop, own, f => match own {
    Self::RunOut(run) => GripStop::RunOut(f(run)?),
    Self::Open => GripStop::Open,
}, all => match own {
    Self::RunOut(run) => all.push(run),
    Self::Open => (),
});
mapped!(GripSpec, own, f => GripSpec {
    lean: own.lean.try_map(f)?,
    pitch: f(&own.pitch)?,
    depth: f(&own.depth)?,
    length: own.length.try_map(f)?,
    low: own.low.try_map(f)?,
    high: own.high.try_map(f)?,
}, all => {
    let Self { lean, pitch, depth, length, low, high } = own;
    lean.visit(all);
    all.extend([pitch, depth]);
    length.visit(all);
    low.visit(all);
    high.visit(all);
});
mapped!(TextureReach, own, f => match own {
    Self::Width(width) => TextureReach::Width(f(width)?),
    Self::Around(copies) => TextureReach::Around(f(copies)?),
}, all => match own {
    Self::Width(size) | Self::Around(size) => all.push(size),
});
mapped!(TextureSpec, own, f => TextureSpec {
    span: own.span.try_map(f)?,
    height: own.height.try_map(f)?,
    relief: f(&own.relief)?,
    cell: f(&own.cell)?,
    fade: f(&own.fade)?,
    most_triangles: f(&own.most_triangles)?,
}, all => {
    let Self { span, height, relief, cell, fade, most_triangles } = own;
    span.visit(all);
    height.visit(all);
    all.extend([relief, cell, fade, most_triangles]);
});
mapped!(InlayHold, own, f => match own {
    Self::Bonded => InlayHold::Bonded,
    Self::Lip { width, below } => InlayHold::Lip { width: f(width)?, below: f(below)? },
    Self::Gap(gap) => InlayHold::Gap(f(gap)?),
}, all => match own {
    Self::Bonded => (),
    Self::Lip { width, below } => all.extend([width, below]),
    Self::Gap(gap) => all.push(gap),
});

/// How far a skin reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkinReach {
    /// Around a place on one face.
    Face,
    /// From end to end of a turned side, with the origin in its middle.
    Whole,
}

/// How the numbers of a map become heights.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeightScale {
    /// They are heights from 0 to 1.
    Unit,
    /// The least becomes 0 and the largest 1.
    Stretched,
}

/// Rows of heights from top to bottom, all of one length.
///
/// A map of plain numbers is checked once and shared by all copies of a plan, as a picture has some
/// hundred thousand of them. A map with formulas keeps each one.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedHeightMap(HeightSource);

#[derive(Clone, Debug, PartialEq)]
enum HeightSource {
    Fixed(Arc<k::HeightMap>),
    Driven {
        rows: Vec<Vec<Formula>>,
        scale: HeightScale,
    },
}

/// The heights of a map, to read them.
#[derive(Clone, Copy, Debug)]
pub enum HeightRows<'a> {
    /// Numbers from 0 to 1.
    Fixed(&'a k::HeightMap),
    /// One formula for each height.
    Driven(&'a [Vec<Formula>], HeightScale),
}

/// Whether a detail stands out or goes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailSide {
    /// Out of the surface.
    Raised,
    /// Into it.
    Engraved,
}

/// Which ends of an engraved texture pass the end of the part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureOpen {
    /// Neither.
    None,
    /// The one that the skin points away from.
    Low,
    /// The one that the skin points to.
    High,
    /// Both.
    Both,
}

/// Whether a texture stands out or goes in. Only an engraved one can have open ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureSide {
    /// Out of the surface.
    Raised,
    /// Into it.
    Engraved(TextureOpen),
}

/// One of the two solids that an inlay makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InlayPiece {
    /// The part with the room.
    Body,
    /// What fills the room.
    Inlay,
}

plain! { SkinReach, DetailSide, TextureSide, InlayPiece }

macro_rules! sizes_of {
    ($( $(#[$doc:meta])* $name:ident($spec:ident); )+) => { $(
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(transparent, bound = "T: WrittenTerms")]
        pub struct $name<T: Terms>(pub Box<$spec<T::Size>>);

        impl<A: Terms, B: Terms> Term<A, B> for $name<A> {
            type Out = $name<B>;
            fn translate<L: Translate<A, B>>(
                self,
                label: &'static str,
                by: &mut L,
            ) -> Result<$name<B>, L::Error> {
                let mut size = |own: &A::Size| by.size(Measure::Owned, label, own.clone());
                Ok($name(Box::new(self.0.try_map(&mut size)?)))
            }
        }

        impl Walk for $name<Planned> {
            fn leaves<'a>(&'a self, _: &mut Vec<Leaf<'a>>) {}
            fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
                self.0.visit(out);
            }
        }

        impl From<$spec<Formula>> for $name<Planned> {
            fn from(own: $spec<Formula>) -> Self {
                Self(Box::new(own))
            }
        }
    )+ };
}

sizes_of! {
    /// The sizes of a grip.
    Grip(GripSpec);
    /// The sizes of a texture.
    Texture(TextureSpec);
    /// How an inlay stays in its body.
    Hold(InlayHold);
}

/// A place on a face whose sizes follow parameters.
pub type PlannedSkin = Skin<Planned>;

choices! {
    /// The solid that a skin is found on: the one that the detail goes onto, the same body after an
    /// earlier step, or a solid of its own such as the blank without its holes.
    SkinSource {
        Current {},
        Feature { name: Named<T> },
        Solid { solid: Inner<T> },
    }

    /// Where the drawing of an inlay lies.
    InlayPlace {
        On { on: Skin<T> },
        Along { by: Projection<T> },
    }

    /// A detail on the surface of the solid before it.
    ///
    /// A drawing follows a face, goes through the wall behind it, or falls onto the part. Grips and
    /// textures cover a band or an area of a face. An inlay gives one of its two solids.
    SurfaceDetail {
        Drawn { drawing: Outline<T>, on: Skin<T>, side: DetailSide, depth: Positive<T> },
        Pierced { drawing: Outline<T>, on: Skin<T> },
        Along {
            drawing: Outline<T>,
            by: Projection<T>,
            side: DetailSide,
            depth: Positive<T>,
        },
        Grip { on: Skin<T>, grip: Grip<T> },
        Texture { map: Heights<T>, on: Skin<T>, side: TextureSide, texture: Texture<T> },
        Inlay {
            drawing: Outline<T>,
            place: InlayPlace<T>,
            depth: Positive<T>,
            hold: Hold<T>,
            piece: InlayPiece,
        },
    }
}

records! {
    /// A place on a face, found again on every rebuild. The y axis of a drawing points `up` there.
    Skin { of: SkinSource<T>, at: Point<T>, up: Way<T>, reach: SkinReach }

    /// How a drawing falls onto a part of any shape. It lies on a plane and falls against the
    /// normal, and no line gets longer than `stretch` times its length.
    Projection { from: On<T>, stretch: Number<T> }
}

impl PlannedHeightMap {
    /// Takes rows of plain numbers.
    pub fn fixed(rows: &[Vec<f64>], scale: HeightScale) -> Result<Self, HeightMapError> {
        let map = scale.map(rows)?;
        Ok(Self(HeightSource::Fixed(Arc::new(map))))
    }

    /// Takes rows of formulas. Their values are checked with the parameters of the model.
    pub fn driven(rows: Vec<Vec<Formula>>, scale: HeightScale) -> Result<Self, HeightMapError> {
        let columns = rows.first().map_or(0, Vec::len);
        if rows.len() < 2 || columns < 2 {
            return Err(HeightMapError::TooSmall);
        }
        if let Some(row) = rows.iter().position(|row| row.len() != columns) {
            return Err(HeightMapError::Uneven { row });
        }
        Ok(Self(HeightSource::Driven { rows, scale }))
    }

    /// Its heights.
    pub fn rows(&self) -> HeightRows<'_> {
        match &self.0 {
            HeightSource::Fixed(map) => HeightRows::Fixed(map),
            HeightSource::Driven { rows, scale } => HeightRows::Driven(rows, *scale),
        }
    }

    pub(super) fn formulas_mut(&mut self) -> impl Iterator<Item = &mut Formula> {
        let rows = match &mut self.0 {
            HeightSource::Fixed(_) => None,
            HeightSource::Driven { rows, .. } => Some(rows),
        };
        rows.into_iter().flatten().flatten()
    }

    pub(super) fn resolve(
        &self,
        p: &Parameters,
        name: &Key,
    ) -> Result<Arc<k::HeightMap>, ModelError> {
        let (rows, scale) = match &self.0 {
            HeightSource::Fixed(map) => return Ok(Arc::clone(map)),
            HeightSource::Driven { rows, scale } => (rows, scale),
        };
        let rows = rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|height| p.as_kind(height, Dimension::NONE))
                    .collect()
            })
            .collect::<Result<Vec<Vec<f64>>, _>>()
            .map_err(|why| formula_error(&format!("height map of {name}"), why))?;
        let map = scale.map(&rows).map_err(|why| ModelError::InvalidShape {
            feature: name.clone(),
            why: match why {
                HeightMapError::TooSmall | HeightMapError::Uneven { .. } => {
                    "a height map needs at least two rows of the same two or more columns"
                }
                HeightMapError::OutOfRange { .. } => "a height map takes numbers from 0 to 1",
                HeightMapError::Even => "a stretched height map needs two different heights",
            },
        })?;
        Ok(Arc::new(map))
    }
}

impl HeightScale {
    fn map(self, rows: &[Vec<f64>]) -> Result<k::HeightMap, HeightMapError> {
        match self {
            Self::Unit => k::HeightMap::new(rows),
            Self::Stretched => k::HeightMap::stretched(rows),
        }
    }
}

impl SurfaceDetail<Planned> {
    /// Whether a size is out of the range of its detail.
    pub(super) fn fault(
        &self,
        p: &Parameters,
        name: &Key,
    ) -> Result<Option<&'static str>, ModelError> {
        let failed = |why| formula_error(name.as_str(), why);
        let value = |f: &Formula, kind| p.as_kind(f, kind).map_err(failed);
        let mm = |f: &Formula| value(f, Dimension::LENGTH);
        let count = |f: &Formula| p.integer(f, 1..=i32::MAX).map_err(failed);
        let positive = |label, f: &Formula| {
            let value = mm(f)?;
            if value > 0. {
                return Ok(());
            }
            Err(ModelError::InvalidSize {
                of: name.to_string(),
                label,
                value,
            })
        };
        if let Self::Along { by, .. }
        | Self::Inlay {
            place: InlayPlace::Along { by },
            ..
        } = self
            && value(&by.stretch.0, Dimension::NONE)? < 1.
        {
            return Ok(Some("the stretch of a projection starts at 1"));
        }
        let along = |size: &AlongSkin<Formula>, on: &PlannedSkin| match size {
            AlongSkin::Length(own) => positive("length", own).map(|()| None),
            AlongSkin::OfSkin { .. } if on.reach != SkinReach::Whole => {
                Ok(Some("only a skin over a whole side has a length"))
            }
            AlongSkin::OfSkin { share, plus } => {
                value(share, Dimension::NONE)?;
                mm(plus).map(|_| None)
            }
        };
        match self {
            Self::Drawn { .. } | Self::Along { .. } | Self::Pierced { .. } => Ok(None),
            Self::Grip { on, grip } => {
                let grip = &grip.0;
                positive("pitch", &grip.pitch)?;
                positive("depth", &grip.depth)?;
                if let GripLean::Diagonal(angle) | GripLean::Diamond(angle) = &grip.lean
                    && !LEANS.contains(&value(angle, Dimension::ANGLE)?.abs())
                {
                    return Ok(Some("grooves lean by 5 to 85 degrees"));
                }
                if let Some(why) = along(&grip.length, on)? {
                    return Ok(Some(why));
                }
                let mut runs = 0.;
                for stop in [&grip.low, &grip.high] {
                    if let GripStop::RunOut(run) = stop {
                        let run = mm(run)?;
                        if run < 0. {
                            return Ok(Some("grooves cannot run out over less than nothing"));
                        }
                        runs += run;
                    }
                }
                let is_short = match &grip.length {
                    AlongSkin::Length(length) => mm(length)? < runs,
                    AlongSkin::OfSkin { .. } => false,
                };
                Ok(is_short.then_some(SHORT_BAND))
            }
            Self::Texture { on, texture, .. } => {
                let texture = &texture.0;
                match &texture.span {
                    TextureReach::Width(width) => positive("width", width)?,
                    TextureReach::Around(copies) => {
                        count(copies)?;
                    }
                }
                positive("relief", &texture.relief)?;
                positive("cell", &texture.cell)?;
                count(&texture.most_triangles)?;
                if let Some(why) = along(&texture.height, on)? {
                    return Ok(Some(why));
                }
                Ok((mm(&texture.fade)? < 0.)
                    .then_some("a texture cannot fade over less than nothing"))
            }
            Self::Inlay { depth, hold, .. } => {
                let under = match hold.0.as_ref() {
                    InlayHold::Bonded => return Ok(None),
                    InlayHold::Lip { width, below } => {
                        positive("lip width", width)?;
                        positive("lip below", below)?;
                        below
                    }
                    InlayHold::Gap(gap) => {
                        positive("gap", gap)?;
                        gap
                    }
                };
                Ok((mm(under)? >= mm(&depth.0)?)
                    .then_some("nothing is left of the inlay above its floor"))
            }
        }
    }
}

const SHORT_BAND: &str = "the grooves need a longer band to run out at both ends";

/// A skin that was found, with its length if it covers a whole side
struct Found {
    skin: k::Skin,
    length: Option<f64>,
}

impl Build<'_> {
    fn found(
        &self,
        own: &Skin<Evaluated>,
        current: &Solid,
        past: &Past<'_>,
    ) -> Result<Found, RebuildError> {
        let (place, up) = (at(&own.at), own.up.0);
        let find = |solid: &Solid| match own.reach {
            SkinReach::Face => {
                let skin = solid.skin_at(place, up).map_err(|e| self.failure(e))?;
                Ok(Found { skin, length: None })
            }
            SkinReach::Whole => {
                let whole = solid.whole_skin_at(place, up);
                let whole = whole.map_err(|e| self.failure(e))?;
                Ok(Found {
                    skin: whole.skin,
                    length: Some(whole.length),
                })
            }
        };
        match &own.of {
            SkinSource::Current {} => find(current),
            SkinSource::Feature { name } => {
                let stage = past.iter().find(|(own, _)| **own == name.0);
                let missing = || self.failure(format!("there is no {}", name.0));
                find(&stage.ok_or_else(missing)?.1.solid)
            }
            SkinSource::Solid { solid } => find(&solid.0),
        }
    }

    /// Puts the sketches of this step on the skin where their drawing lies
    fn show_on(&self, on: &k::Skin, states: &mut [SketchState]) -> Result<(), RebuildError> {
        let origin = on.place(v2(0., 0.), 0.);
        let out = Direction::new(on.place(v2(0., 0.), 1.) - origin).map_err(self.step.shape())?;
        let plane = Plane::facing(origin, out).map_err(self.step.shape())?;
        self.show(plane, states);
        Ok(())
    }

    fn show(&self, plane: Plane, states: &mut [SketchState]) {
        let own = |state: &&mut SketchState| state.feature == *self.step.name;
        for state in states.iter_mut().filter(own) {
            state.plane = plane;
        }
    }

    fn along(&self, size: &AlongSkin<f64>, on: &Found) -> Result<f64, RebuildError> {
        match (size, on.length) {
            (AlongSkin::Length(size), _) => Ok(*size),
            (AlongSkin::OfSkin { share, plus }, Some(length)) => {
                let size = share * length + plus;
                if size > 0. {
                    Ok(size)
                } else {
                    Err(self.failure("nothing is left of the length of the skin"))
                }
            }
            (AlongSkin::OfSkin { .. }, None) => {
                Err(self.failure("only a skin over a whole side has a length"))
            }
        }
    }

    pub(super) fn detail(
        &self,
        own: SurfaceDetail<Evaluated>,
        solid: &Solid,
        past: &Past<'_>,
        states: &mut [SketchState],
    ) -> Result<Solid, RebuildError> {
        let t = Tolerance::STANDARD;
        match own {
            SurfaceDetail::Drawn {
                drawing,
                on,
                side,
                depth,
            } => {
                let skin = self.found(&on, solid, past)?.skin;
                self.show_on(&skin, states)?;
                let areas = drawing.0.profiles();
                match side {
                    DetailSide::Raised => solid.raised(areas, &skin, depth.0, t),
                    DetailSide::Engraved => solid.engraved(areas, &skin, depth.0, t),
                }
                .map_err(|e| self.failure(e))
            }
            SurfaceDetail::Pierced { drawing, on } => {
                let skin = self.found(&on, solid, past)?.skin;
                self.show_on(&skin, states)?;
                solid
                    .pierced(drawing.0.profiles(), &skin, t)
                    .map_err(|e| self.failure(e))
            }
            SurfaceDetail::Along {
                drawing,
                by,
                side,
                depth,
            } => {
                let (plane, stretch) = (by.from.0, by.stretch.0);
                self.show(plane, states);
                let areas = drawing.0.profiles();
                match side {
                    DetailSide::Raised => solid.raised_along(areas, plane, depth.0, stretch, t),
                    DetailSide::Engraved => solid.engraved_along(areas, plane, depth.0, stretch, t),
                }
                .map(|made| made.solid)
                .map_err(|e| self.failure(e))
            }
            SurfaceDetail::Grip { on, grip } => {
                let on = self.found(&on, solid, past)?;
                let grip = *grip.0;
                let length = self.along(&grip.length, &on)?;
                let runs = [&grip.low, &grip.high].map(|stop| match stop {
                    GripStop::RunOut(run) => *run,
                    GripStop::Open => 0.,
                });
                if length < runs[0] + runs[1] {
                    return Err(self.failure(SHORT_BAND));
                }
                let options = k::GripOptions {
                    pattern: match grip.lean {
                        GripLean::Straight => k::GripPattern::Straight,
                        GripLean::Diagonal(angle) => k::GripPattern::Diagonal(angle),
                        GripLean::Diamond(angle) => k::GripPattern::Diamond(angle),
                    },
                    pitch: grip.pitch,
                    depth: grip.depth,
                    length,
                    low: grip.low.into(),
                    high: grip.high.into(),
                };
                solid
                    .gripped(&on.skin, options, t)
                    .map(|made| made.solid)
                    .map_err(|e| self.failure(e))
            }
            SurfaceDetail::Texture {
                map,
                on,
                side,
                texture,
            } => {
                let on = self.found(&on, solid, past)?;
                let (map, texture) = (map.0, *texture.0);
                let end = |is_open| {
                    if is_open {
                        k::TextureEnd::Open
                    } else {
                        k::TextureEnd::Inside
                    }
                };
                let open = match side {
                    TextureSide::Raised => TextureOpen::None,
                    TextureSide::Engraved(open) => open,
                };
                let options = k::TextureOptions {
                    span: match texture.span {
                        TextureReach::Width(width) => k::TextureSpan::Width(width),
                        TextureReach::Around(copies) => k::TextureSpan::Around(copies as usize),
                    },
                    height: self.along(&texture.height, &on)?,
                    relief: texture.relief,
                    cell: texture.cell,
                    fade: texture.fade,
                    low: end(matches!(open, TextureOpen::Low | TextureOpen::Both)),
                    high: end(matches!(open, TextureOpen::High | TextureOpen::Both)),
                    most_triangles: texture.most_triangles as usize,
                };
                match side {
                    TextureSide::Raised => solid.raised_texture(&map, &on.skin, options, t),
                    TextureSide::Engraved(_) => solid.engraved_texture(&map, &on.skin, options, t),
                }
                .map(|made| made.solid)
                .map_err(|e| self.failure(e))
            }
            SurfaceDetail::Inlay {
                drawing,
                place,
                depth,
                hold,
                piece,
            } => {
                enum Place {
                    On(k::Skin),
                    Along(Plane, f64),
                }
                let place = match place {
                    InlayPlace::On { on } => {
                        let skin = self.found(&on, solid, past)?.skin;
                        self.show_on(&skin, states)?;
                        Place::On(skin)
                    }
                    InlayPlace::Along { by } => {
                        self.show(by.from.0, states);
                        Place::Along(by.from.0, by.stretch.0)
                    }
                };
                let make = |drawing: &k::Drawing, depth, lip| {
                    match &place {
                        Place::On(skin) => solid.inlaid(drawing, skin, depth, lip, t),
                        Place::Along(plane, stretch) => {
                            solid.inlaid_along(drawing, *plane, depth, lip, *stretch, t)
                        }
                    }
                    .map_err(|e| self.failure(e))
                };
                let (drawing, depth) = (drawing.0, depth.0);
                let made = match (*hold.0, piece) {
                    (InlayHold::Bonded, _) => make(&drawing, depth, None)?,
                    (InlayHold::Lip { width, below }, _) => {
                        make(&drawing, depth, Some(k::InlayLip { width, below }))?
                    }
                    (InlayHold::Gap(gap), piece) => {
                        let small = self.with_room(&drawing, gap)?;
                        match piece {
                            InlayPiece::Body => make(&drawing, depth, None)?,
                            InlayPiece::Inlay => make(&small, depth - gap, None)?,
                        }
                    }
                };
                Ok(match piece {
                    InlayPiece::Body => made.body,
                    InlayPiece::Inlay => made.inlay,
                })
            }
        }
    }

    /// The drawing of a piece with room at its sides. Refuses one that loses a stroke, as the SDK does
    fn with_room(&self, drawing: &k::Drawing, gap: f64) -> Result<k::Drawing, RebuildError> {
        let widths = drawing
            .widths(Tolerance::STANDARD)
            .map_err(self.step.shape())?;
        let count = |d: &k::Drawing| (d.profiles().len(), d.loops().count());
        if widths.thinnest_stroke.width > 2. * gap {
            let small = drawing
                .offset(-gap, k::CornerJoin::Round)
                .map_err(self.step.shape())?;
            if count(&small) == count(drawing) {
                return Ok(small);
            }
        }
        Err(self.failure("a stroke of the drawing is thinner than the gap at both sides of it"))
    }
}

impl From<GripStop<f64>> for k::GripEnd {
    fn from(stop: GripStop<f64>) -> Self {
        match stop {
            GripStop::RunOut(run) => Self::RunOut(run),
            GripStop::Open => Self::Open,
        }
    }
}

/// The solids after all steps so far, by the names of the steps
pub(super) type Past<'a> = [(&'a Key, Stage)];
