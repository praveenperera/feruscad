//! Skins, drawings, grips, textures and inlays on the faces of a rebuilt solid.
use super::surfaces::SurfaceSolid;
use super::*;
use crate::history::parametric::rebuild::Stage;
use crate::parametric::{Boolean, PlannedDirection};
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

/// The solid that a skin is found on.
#[derive(Clone, Debug, PartialEq)]
pub enum SkinSource {
    /// The one that the detail goes onto.
    Current,
    /// The same body after an earlier feature.
    Feature(Key),
    /// A solid of its own, such as the blank without its holes.
    Solid(Box<SurfaceSolid>),
}

/// How far a skin reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkinReach {
    /// Around a place on one face.
    Face,
    /// From end to end of a turned side, with the origin in its middle.
    Whole,
}

/// A place on a face, found again on every rebuild.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedSkin {
    /// Where the face is.
    pub of: SkinSource,
    /// A point on it.
    pub at: [Formula; 3],
    /// Where the y axis of a drawing points.
    pub up: PlannedDirection,
    /// One place, or a whole side.
    pub reach: SkinReach,
}

/// How a drawing falls onto a part of any shape.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedProjection {
    /// Where the drawing lies. It falls against the normal.
    pub from: PlannedPlane,
    /// How many times as long a line may get, from 1 on.
    pub stretch: Formula,
}

/// Lines of text in a font.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedText {
    /// The letters.
    pub text: String,
    /// The bytes of the font file.
    pub font: Arc<[u8]>,
    /// The height of a line.
    pub size: Formula,
    /// Which part of a line stands at the origin.
    pub align: k::TextAlign,
}

/// Areas that go onto a face in one step.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedDrawing {
    /// One outline with its holes.
    Sketch(Box<PlannedSketch>),
    /// The areas of some letters.
    Text(PlannedText),
    /// The first drawing with each other one put to it in turn.
    Combined {
        /// What every other one does.
        op: Boolean,
        /// At least two.
        drawings: Vec<Self>,
    },
    /// Shifted in its own plane.
    Moved {
        /// What moves.
        drawing: Box<Self>,
        /// How far.
        by: [Formula; 2],
    },
    /// With the middle of its bounds at the origin.
    Centered(Box<Self>),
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
pub struct PlannedHeightMap(Heights);

#[derive(Clone, Debug, PartialEq)]
enum Heights {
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

/// Where the drawing of an inlay lies.
#[derive(Clone, Debug, PartialEq)]
pub enum InlayPlace {
    /// On a skin.
    On(Box<PlannedSkin>),
    /// On a plane, from where it falls onto the part.
    Along(PlannedProjection),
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

/// A detail on the surface of the solid before it.
#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceDetail {
    /// A drawing that follows a face, everywhere by the same depth.
    Drawn {
        /// Its areas.
        drawing: PlannedDrawing,
        /// Where it lies.
        on: PlannedSkin,
        /// Out or in.
        side: DetailSide,
        /// Square to the surface.
        depth: Formula,
    },
    /// A drawing cut through the wall behind a face.
    Pierced {
        /// Its areas.
        drawing: PlannedDrawing,
        /// Where it lies.
        on: PlannedSkin,
    },
    /// A drawing that falls onto the part.
    Along {
        /// Its areas.
        drawing: PlannedDrawing,
        /// How it falls.
        by: PlannedProjection,
        /// Out or in.
        side: DetailSide,
        /// Along the fall.
        depth: Formula,
    },
    /// Grooves around a turned face.
    Grip {
        /// The middle of the band.
        on: PlannedSkin,
        /// Its sizes.
        grip: Box<GripSpec<Formula>>,
    },
    /// A height map on a face.
    Texture {
        /// The heights.
        map: PlannedHeightMap,
        /// The middle of the texture.
        on: PlannedSkin,
        /// Out or in.
        side: TextureSide,
        /// Its sizes.
        texture: Box<TextureSpec<Formula>>,
    },
    /// One piece of a part with an inlay.
    Inlay {
        /// Its areas.
        drawing: PlannedDrawing,
        /// Where it lies.
        place: InlayPlace,
        /// Square to the surface.
        depth: Formula,
        /// How it stays in the body.
        hold: InlayHold<Formula>,
        /// Which solid goes on.
        piece: InlayPiece,
    },
}

impl PlannedHeightMap {
    /// Takes rows of plain numbers.
    pub fn fixed(rows: &[Vec<f64>], scale: HeightScale) -> Result<Self, HeightMapError> {
        let map = scale.map(rows)?;
        Ok(Self(Heights::Fixed(Arc::new(map))))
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
        Ok(Self(Heights::Driven { rows, scale }))
    }

    /// Its heights.
    pub fn rows(&self) -> HeightRows<'_> {
        match &self.0 {
            Heights::Fixed(map) => HeightRows::Fixed(map),
            Heights::Driven { rows, scale } => HeightRows::Driven(rows, *scale),
        }
    }

    fn resolve(&self, p: &Parameters, name: &Key) -> Result<Arc<k::HeightMap>, ModelError> {
        let (rows, scale) = match &self.0 {
            Heights::Fixed(map) => return Ok(Arc::clone(map)),
            Heights::Driven { rows, scale } => (rows, scale),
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

impl PlannedDrawing {
    fn sketches<'a>(&'a self, all: &mut Vec<&'a PlannedSketch>) {
        match self {
            Self::Sketch(sketch) => all.push(sketch),
            Self::Text(_) => (),
            Self::Combined { drawings, .. } => drawings.iter().for_each(|own| own.sketches(all)),
            Self::Moved { drawing, .. } | Self::Centered(drawing) => drawing.sketches(all),
        }
    }

    fn visit<'a>(&'a mut self, all: &mut Vec<&'a mut Formula>) {
        match self {
            Self::Sketch(sketch) => all.extend(sketch.formulas_mut()),
            Self::Text(text) => all.push(&mut text.size),
            Self::Combined { drawings, .. } => drawings.iter_mut().for_each(|own| own.visit(all)),
            Self::Moved { drawing, by } => {
                drawing.visit(all);
                all.extend(by);
            }
            Self::Centered(drawing) => drawing.visit(all),
        }
    }

    fn check(&self, model: &ModelParts, name: &Key) -> Result<(), ModelError> {
        let bad = |why| ModelError::InvalidShape {
            feature: name.clone(),
            why,
        };
        let size = |sizes| model.check_sizes(name.as_str(), sizes);
        match self {
            Self::Sketch(sketch) => size(sketch.sizes()),
            Self::Text(own) => {
                if own.text.trim().is_empty() || k::Font::parse(&*own.font).is_err() {
                    return Err(bad("empty text or invalid font"));
                }
                size(vec![Sized::positive("text size", &own.size)])
            }
            Self::Combined { drawings, .. } => {
                if drawings.len() < 2 {
                    return Err(bad("a combined drawing needs two drawings"));
                }
                drawings.iter().try_for_each(|own| own.check(model, name))
            }
            Self::Moved { drawing, by } => {
                size(lengths("shift", by).collect())?;
                drawing.check(model, name)
            }
            Self::Centered(drawing) => drawing.check(model, name),
        }
    }
}

impl PlannedSkin {
    fn visit<'a>(&'a mut self, all: &mut Vec<&'a mut Formula>) {
        if let SkinSource::Solid(solid) = &mut self.of {
            all.extend(solid.formulas_mut());
        }
        all.extend(&mut self.at);
        all.extend(self.up.formulas_mut());
    }
}

impl PlannedProjection {
    fn visit<'a>(&'a mut self, all: &mut Vec<&'a mut Formula>) {
        all.extend(self.from.formulas_mut());
        all.push(&mut self.stretch);
    }
}

impl SurfaceDetail {
    fn drawing(&self) -> Option<&PlannedDrawing> {
        match self {
            Self::Drawn { drawing, .. }
            | Self::Pierced { drawing, .. }
            | Self::Along { drawing, .. }
            | Self::Inlay { drawing, .. } => Some(drawing),
            Self::Grip { .. } | Self::Texture { .. } => None,
        }
    }

    fn skin(&self) -> Option<&PlannedSkin> {
        match self {
            Self::Drawn { on, .. }
            | Self::Pierced { on, .. }
            | Self::Grip { on, .. }
            | Self::Texture { on, .. } => Some(on),
            Self::Inlay {
                place: InlayPlace::On(on),
                ..
            } => Some(on),
            Self::Along { .. } | Self::Inlay { .. } => None,
        }
    }

    pub(super) fn inputs<'a>(
        &'a self,
        name: &'a Key,
        rules: &mut Vec<Constraint<'a>>,
        inputs: &mut Vec<&'a Operand>,
    ) {
        let mut sketches = vec![];
        if let Some(drawing) = self.drawing() {
            drawing.sketches(&mut sketches);
        }
        for sketch in sketches {
            rules.extend(sketch.rules().iter().map(|r| (name, Origin::Authored, r)));
        }
        if let Some(SkinSource::Solid(solid)) = self.skin().map(|skin| &skin.of) {
            solid.inputs(name, rules, inputs);
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = vec![];
        match self {
            Self::Drawn {
                drawing, on, depth, ..
            } => {
                drawing.visit(&mut all);
                on.visit(&mut all);
                all.push(depth);
            }
            Self::Pierced { drawing, on } => {
                drawing.visit(&mut all);
                on.visit(&mut all);
            }
            Self::Along {
                drawing, by, depth, ..
            } => {
                drawing.visit(&mut all);
                by.visit(&mut all);
                all.push(depth);
            }
            Self::Grip { on, grip } => {
                on.visit(&mut all);
                grip.visit(&mut all);
            }
            Self::Texture {
                map, on, texture, ..
            } => {
                if let Heights::Driven { rows, .. } = &mut map.0 {
                    all.extend(rows.iter_mut().flatten());
                }
                on.visit(&mut all);
                texture.visit(&mut all);
            }
            Self::Inlay {
                drawing,
                place,
                depth,
                hold,
                ..
            } => {
                drawing.visit(&mut all);
                match place {
                    InlayPlace::On(on) => on.visit(&mut all),
                    InlayPlace::Along(by) => by.visit(&mut all),
                }
                all.push(depth);
                hold.visit(&mut all);
            }
        }
        all
    }

    /// `known` tells whether a name is one of an earlier feature.
    pub(super) fn check(
        &self,
        model: &ModelParts,
        name: &Key,
        known: impl Fn(&Key) -> bool,
        input: &impl Fn(&Operand) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        let bad = |why| ModelError::InvalidShape {
            feature: name.clone(),
            why,
        };
        let size = |sizes| model.check_sizes(name.as_str(), sizes);
        let value = |f: &Formula, dimension| {
            let found = model.parameters.as_kind(f, dimension);
            found.map_err(|why| formula_error(name.as_str(), why))
        };
        let mm = |f: &Formula| value(f, Dimension::LENGTH);
        let count = |f| {
            let found = model.parameters.integer(f, 1..=i32::MAX);
            found.map_err(|why| formula_error(name.as_str(), why))
        };
        if let Some(drawing) = self.drawing() {
            drawing.check(model, name)?;
        }
        if let Some(skin) = self.skin() {
            size(lengths("skin", &skin.at).collect())?;
            size(skin.up.sizes())?;
            match &skin.of {
                SkinSource::Current => (),
                SkinSource::Feature(of) if known(of) => (),
                SkinSource::Feature(of) => {
                    return Err(ModelError::Missing {
                        by: name.to_string(),
                        name: of.to_string(),
                    });
                }
                SkinSource::Solid(solid) => solid.check(model, name, input)?,
            }
        }
        if let Self::Along { by, .. }
        | Self::Inlay {
            place: InlayPlace::Along(by),
            ..
        } = self
        {
            size(by.from.sizes())?;
            if value(&by.stretch, Dimension::NONE)? < 1. {
                return Err(bad("the stretch of a projection starts at 1"));
            }
        }
        let along = |size: &AlongSkin<Formula>, on: &PlannedSkin| match size {
            AlongSkin::Length(f) => {
                model.check_sizes(name.as_str(), vec![Sized::positive("length", f)])
            }
            AlongSkin::OfSkin { share, plus } => {
                if on.reach != SkinReach::Whole {
                    return Err(bad("only a skin over a whole side has a length"));
                }
                value(share, Dimension::NONE)?;
                mm(plus).map(drop)
            }
        };
        match self {
            Self::Drawn { depth, .. } | Self::Along { depth, .. } => {
                size(vec![Sized::positive("depth", depth)])?;
            }
            Self::Pierced { .. } => (),
            Self::Grip { on, grip } => {
                size(vec![
                    Sized::positive("pitch", &grip.pitch),
                    Sized::positive("depth", &grip.depth),
                ])?;
                if let GripLean::Diagonal(angle) | GripLean::Diamond(angle) = &grip.lean
                    && !LEANS.contains(&value(angle, Dimension::ANGLE)?.abs())
                {
                    return Err(bad("grooves lean by 5 to 85 degrees"));
                }
                along(&grip.length, on)?;
                let mut runs = 0.;
                for stop in [&grip.low, &grip.high] {
                    if let GripStop::RunOut(run) = stop {
                        let run = mm(run)?;
                        if run < 0. {
                            return Err(bad("grooves cannot run out over less than nothing"));
                        }
                        runs += run;
                    }
                }
                if let AlongSkin::Length(length) = &grip.length
                    && mm(length)? < runs
                {
                    return Err(bad(SHORT_BAND));
                }
            }
            Self::Texture {
                map, on, texture, ..
            } => {
                map.resolve(&model.parameters, name)?;
                match &texture.span {
                    TextureReach::Width(width) => size(vec![Sized::positive("width", width)])?,
                    TextureReach::Around(copies) => {
                        count(copies)?;
                    }
                }
                along(&texture.height, on)?;
                size(vec![
                    Sized::positive("relief", &texture.relief),
                    Sized::positive("cell", &texture.cell),
                ])?;
                if mm(&texture.fade)? < 0. {
                    return Err(bad("a texture cannot fade over less than nothing"));
                }
                count(&texture.most_triangles)?;
            }
            Self::Inlay { depth, hold, .. } => {
                size(vec![Sized::positive("depth", depth)])?;
                let under = match hold {
                    InlayHold::Bonded => return Ok(()),
                    InlayHold::Lip { width, below } => {
                        size(vec![
                            Sized::positive("lip width", width),
                            Sized::positive("lip below", below),
                        ])?;
                        below
                    }
                    InlayHold::Gap(gap) => {
                        size(vec![Sized::positive("gap", gap)])?;
                        gap
                    }
                };
                if mm(under)? >= mm(depth)? {
                    return Err(bad("nothing is left of the inlay above its floor"));
                }
            }
        }
        Ok(())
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
        own: &PlannedSkin,
        current: &Solid,
        past: &Past<'_>,
        states: &mut Vec<SketchState>,
    ) -> Result<Found, RebuildError> {
        let at = self.point(&own.at)?;
        let up = own
            .up
            .resolve(self.parameters)
            .map_err(|e| self.step.frame(e))?;
        let find = |solid: &Solid| match own.reach {
            SkinReach::Face => {
                let skin = solid.skin_at(at, up).map_err(|e| self.failure(e))?;
                Ok(Found { skin, length: None })
            }
            SkinReach::Whole => {
                let whole = solid.whole_skin_at(at, up).map_err(|e| self.failure(e))?;
                Ok(Found {
                    skin: whole.skin,
                    length: Some(whole.length),
                })
            }
        };
        match &own.of {
            SkinSource::Current => find(current),
            SkinSource::Feature(of) => {
                let stage = past.iter().find(|(name, _)| *name == of);
                let (_, stage) = stage.ok_or_else(|| self.failure(format!("there is no {of}")))?;
                find(&stage.solid)
            }
            SkinSource::Solid(solid) => find(&self.surface_solid(solid, states)?),
        }
    }

    fn drawing(
        &self,
        own: &PlannedDrawing,
        plane: Plane,
        states: &mut Vec<SketchState>,
    ) -> Result<k::Drawing, RebuildError> {
        match own {
            PlannedDrawing::Sketch(sketch) => {
                let solved = self.step.solved(self.parameters, sketch)?;
                states.push(SketchState {
                    feature: self.step.name.clone(),
                    plane,
                    places: solved.places,
                    freedom: solved.freedom,
                });
                Ok(solved.drawing)
            }
            PlannedDrawing::Text(own) => {
                let options = k::TextOptions {
                    size: self.value(&own.size)?,
                    align: own.align,
                    ..Default::default()
                };
                k::Font::parse(&*own.font)
                    .map_err(|e| self.failure(e))?
                    .draw(&own.text, &options)
                    .map_err(|e| self.failure(e))
            }
            PlannedDrawing::Combined { op, drawings } => {
                let mut all = drawings.iter();
                let first = all
                    .next()
                    .ok_or_else(|| self.failure("there is no drawing"))?;
                let mut made = self.drawing(first, plane, states)?;
                for other in all {
                    let other = self.drawing(other, plane, states)?;
                    made = match op {
                        Boolean::Join => made.join(&other),
                        Boolean::Cut => made.cut(&other),
                        Boolean::Common => made.common(&other),
                    }
                    .map_err(self.step.shape())?;
                }
                Ok(made)
            }
            PlannedDrawing::Moved {
                drawing,
                by: [x, y],
            } => self
                .drawing(drawing, plane, states)?
                .moved(k::Affine2::shift(self.value(x)?, self.value(y)?))
                .map_err(self.step.shape()),
            PlannedDrawing::Centered(drawing) => self
                .drawing(drawing, plane, states)?
                .centered(v2(0., 0.))
                .map_err(self.step.shape()),
        }
    }

    fn drawing_on(
        &self,
        own: &PlannedDrawing,
        on: &k::Skin,
        states: &mut Vec<SketchState>,
    ) -> Result<k::Drawing, RebuildError> {
        let origin = on.place(v2(0., 0.), 0.);
        let out = Direction::new(on.place(v2(0., 0.), 1.) - origin).map_err(self.step.shape())?;
        let plane = Plane::facing(origin, out).map_err(self.step.shape())?;
        self.drawing(own, plane, states)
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
        own: &SurfaceDetail,
        solid: &Solid,
        past: &Past<'_>,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        let t = Tolerance::STANDARD;
        let mut value = |f: &Formula| self.value(f);
        match own {
            SurfaceDetail::Drawn {
                drawing,
                on,
                side,
                depth,
            } => {
                let skin = self.found(on, solid, past, states)?.skin;
                let drawing = self.drawing_on(drawing, &skin, states)?;
                let depth = self.value(depth)?;
                match side {
                    DetailSide::Raised => solid.raised(drawing.profiles(), &skin, depth, t),
                    DetailSide::Engraved => solid.engraved(drawing.profiles(), &skin, depth, t),
                }
                .map_err(|e| self.failure(e))
            }
            SurfaceDetail::Pierced { drawing, on } => {
                let skin = self.found(on, solid, past, states)?.skin;
                let drawing = self.drawing_on(drawing, &skin, states)?;
                solid
                    .pierced(drawing.profiles(), &skin, t)
                    .map_err(|e| self.failure(e))
            }
            SurfaceDetail::Along {
                drawing,
                by,
                side,
                depth,
            } => {
                let plane = self.plane(&by.from)?;
                let drawing = self.drawing(drawing, plane, states)?;
                let areas = drawing.profiles();
                let (depth, stretch) = (self.value(depth)?, self.value(&by.stretch)?);
                match side {
                    DetailSide::Raised => solid.raised_along(areas, plane, depth, stretch, t),
                    DetailSide::Engraved => solid.engraved_along(areas, plane, depth, stretch, t),
                }
                .map(|made| made.solid)
                .map_err(|e| self.failure(e))
            }
            SurfaceDetail::Grip { on, grip } => {
                let on = self.found(on, solid, past, states)?;
                let grip = grip.try_map(&mut value)?;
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
                let on = self.found(on, solid, past, states)?;
                let map = map
                    .resolve(self.parameters, self.step.name)
                    .map_err(|e| self.failure(e))?;
                let texture = texture.try_map(&mut value)?;
                let end = |is_open| {
                    if is_open {
                        k::TextureEnd::Open
                    } else {
                        k::TextureEnd::Inside
                    }
                };
                let open = match side {
                    TextureSide::Raised => TextureOpen::None,
                    TextureSide::Engraved(open) => *open,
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
                let (place, drawing) = match place {
                    InlayPlace::On(on) => {
                        let skin = self.found(on, solid, past, states)?.skin;
                        let drawing = self.drawing_on(drawing, &skin, states)?;
                        (Place::On(skin), drawing)
                    }
                    InlayPlace::Along(by) => {
                        let plane = self.plane(&by.from)?;
                        let drawing = self.drawing(drawing, plane, states)?;
                        (Place::Along(plane, self.value(&by.stretch)?), drawing)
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
                let depth = self.value(depth)?;
                let made = match (hold.try_map(&mut value)?, piece) {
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

type Grown<'a> = (Growing, Vec<(&'a Key, Stage)>);

impl Wave2EBody {
    /// The body after its last step, and after each one
    pub(in crate::history::parametric) fn grown(
        &self,
        part: &str,
        parameters: &Parameters,
    ) -> Result<Grown<'_>, RebuildError> {
        let named = |name| Step { part, name };
        let mut growing = self.first.build(&named(&self.name), parameters)?;
        let mut past = vec![(&self.name, growing.stage())];
        for (name, op) in &self.then {
            op.apply(&named(name), parameters, &mut growing, &past)?;
            past.push((name, growing.stage()));
        }
        Ok((growing, past))
    }
}

impl Build<'_> {
    /// A body of its own inside of another construction
    pub(in crate::history::parametric) fn grown_solid(
        &self,
        body: &Wave2EBody,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        let (mut growing, _) = body.grown(self.step.part, self.parameters)?;
        states.append(&mut growing.sketches);
        Ok(growing.solid.as_ref().clone())
    }
}
