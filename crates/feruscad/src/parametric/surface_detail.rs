//! Skins, projected drawings, grips, textures and inlays.
use super::wave::{Edit, applies};
use super::*;
use crate::parametric::{DrawingRecipe, Outline, RecipeNode, ScopeTag};
use crate::{
    Direction as Way, Grip, GripEnd, GripPattern, HeightMap, Inlay, InlayFit, OpenEnds, Skin,
    Solid, Texture, TextureSpan,
};
use feruscad_files::parametric::SurfaceSolid;
use feruscad_files::parametric::surface_detail::{
    AlongSkin, DetailSide, GripLean, GripSpec, GripStop, HeightScale, InlayHold, InlayPiece,
    InlayPlace, PlannedDrawing, PlannedHeightMap, PlannedProjection, PlannedSkin, PlannedText,
    SkinReach, SkinSource, SurfaceDetail, TextureOpen, TextureReach, TextureSide, TextureSpec,
};

/// How a skin was found, to find it again
#[derive(Clone, Debug)]
pub(crate) struct SkinOrigin {
    of: RecipeNode,
    pub at: Point3,
    pub up: Way,
    /// From end to end, for a skin over a whole side
    whole: Option<Length>,
}

impl SkinOrigin {
    pub fn new(of: &Solid, at: Point3, up: Way, whole: Option<Length>) -> Self {
        Self {
            of: RecipeNode::new(of.recipe().clone()),
            at,
            up,
            whole,
        }
    }

    /// Whether it is a place on the solid itself
    pub fn is_face_of(&self, solid: &Solid) -> bool {
        self.whole.is_none() && steps_back(solid.recipe(), self.of.root()) == Some(0)
    }
}

/// How many edits lie between a construction and an earlier state of it. `None` for any other solid,
/// also for one that the steps below the first edit began with
fn steps_back(from: &Arc<Recipe>, to: &Arc<Recipe>) -> Option<usize> {
    let mut own = from;
    let mut edits = 0;
    loop {
        if Arc::ptr_eq(own, to) {
            return Some(edits);
        }
        own = match &**own {
            Recipe::Named { base, .. } => base,
            Recipe::Edit { base, .. } => {
                edits += 1;
                base
            }
            _ => return None,
        };
    }
}

#[derive(Debug)]
pub(crate) struct SkinRecipe {
    of: Arc<Recipe>,
    /// The scope behind a solid that the detail does not go onto
    tag: ScopeTag,
    at: Point3,
    up: Way,
    whole: Option<Length>,
}

#[derive(Debug)]
pub(crate) struct ProjectionRecipe {
    from: Plane,
    stretch: f64,
}

#[derive(Debug)]
pub(crate) enum DetailPlace {
    On(SkinRecipe),
    Along(ProjectionRecipe),
}

#[derive(Debug)]
pub(crate) enum DetailWork {
    Drawn(Arc<DrawingRecipe>, DetailSide, Length),
    Pierced(Arc<DrawingRecipe>),
    Grip(Grip),
    Texture(HeightMap, Texture, TextureSide),
    Inlay(Arc<DrawingRecipe>, Arc<Inlay>, InlayPiece),
}

#[derive(Debug)]
pub(crate) struct DetailRecipe {
    /// Both pieces of an inlay share it, and so their parameters
    pub place: Arc<DetailPlace>,
    pub work: DetailWork,
}

impl DetailRecipe {
    pub(super) fn tag(&self) -> ScopeTag {
        let place = match &*self.place {
            DetailPlace::On(skin) => skin.tag,
            DetailPlace::Along(_) => ScopeTag::Literal,
        };
        match &self.work {
            DetailWork::Drawn(d, ..) | DetailWork::Pierced(d) | DetailWork::Inlay(d, ..) => {
                place.with(d.tag())
            }
            DetailWork::Grip(_) | DetailWork::Texture(..) => place,
        }
    }

    fn source(&self) -> Option<&Arc<Recipe>> {
        match &*self.place {
            DetailPlace::On(skin) => Some(&skin.of),
            DetailPlace::Along(_) => None,
        }
    }
}

impl Edit {
    /// The solid that a detail found its skin on, unless it is a state of the one it goes onto
    pub(super) fn other_solid(&self, base: &Arc<Recipe>) -> Option<&Arc<Recipe>> {
        let Self::Detail(detail) = self else {
            return None;
        };
        detail.source().filter(|of| steps_back(base, of).is_none())
    }

    /// Lets go of the solid behind a skin, whose own steps can be many
    pub(in crate::parametric) fn into_source(self) -> Option<Arc<Recipe>> {
        match self {
            Self::Detail(detail) => match Arc::into_inner(detail.place)? {
                DetailPlace::On(skin) => Some(skin.of),
                DetailPlace::Along(_) => None,
            },
            _ => None,
        }
    }
}

impl DetailPlace {
    /// `None` for a skin that no solid in the construction has
    pub fn on(skin: &Skin, base: &Solid) -> Option<Arc<Self>> {
        let origin = skin.origin()?;
        let of = origin.of.root().clone();
        let tag = if steps_back(base.recipe(), &of).is_some() {
            ScopeTag::Literal
        } else {
            of.tag()
        };
        Some(Arc::new(Self::On(SkinRecipe {
            of,
            tag,
            at: origin.at,
            up: origin.up,
            whole: origin.whole,
        })))
    }

    pub fn along(from: Plane, stretch: f64) -> Option<Arc<Self>> {
        Some(Arc::new(Self::Along(ProjectionRecipe { from, stretch })))
    }
}

impl Solid {
    /// Keeps how a detail was made. Without a place it has no editable construction, which a
    /// capture tells
    pub(crate) fn detailed(
        self,
        base: &Solid,
        place: Option<Arc<DetailPlace>>,
        work: DetailWork,
    ) -> Self {
        match place {
            Some(place) => {
                self.wave_edit(base, Edit::Detail(Box::new(DetailRecipe { place, work })))
            }
            None => self,
        }
    }
}

fn mm(owner: &impl std::any::Any, label: &str, size: Length, sizes: &mut Dimensions) -> Formula {
    sizes.size(owner, label, &Dim::fixed(size))
}

fn many(count: usize) -> Result<Formula> {
    if i32::try_from(count).is_err() {
        return Err(Error::unsupported(
            "a count of a texture is beyond the counts that a model can hold",
        ));
    }
    Ok(Formula::number(count as f64))
}

fn planned_drawing(own: &DrawingRecipe, sizes: &mut Dimensions) -> Result<PlannedDrawing> {
    let (shift, drawing) = match &*own.outer.outline {
        Outline::Text(text, font, size) if own.holes.is_empty() => {
            let text = PlannedDrawing::Text(PlannedText {
                text: text.clone(),
                font: font.bytes().into(),
                size: sizes.size(&*own.outer.outline, "text_size", size),
                align: Default::default(),
            });
            (own.outer.shift.clone(), text)
        }
        _ => {
            let (shift, drawing) = own.anchored()?;
            let sketch = drawing.sketch(sizes)?;
            (shift, PlannedDrawing::Sketch(Box::new(sketch)))
        }
    };
    if shift == Point2::ORIGIN.into() {
        return Ok(drawing);
    }
    Ok(PlannedDrawing::Moved {
        drawing: Box::new(drawing),
        by: [exact(&shift.x), exact(&shift.y)],
    })
}

/// The length of a band or a texture. One as long as its whole skin follows that
fn along(size: Length, skin: &SkinRecipe, formula: Formula) -> AlongSkin<Formula> {
    if skin.whole == Some(size) {
        AlongSkin::OfSkin {
            share: Formula::number(1.),
            plus: Formula::mm(0.),
        }
    } else {
        AlongSkin::Length(formula)
    }
}

impl Plan<'_> {
    /// `earlier` has the names of the stock and of all edits before this one
    pub(super) fn surface_detail(
        &mut self,
        own: &DetailRecipe,
        base: &Arc<Recipe>,
        earlier: &[Key],
        name: &Key,
    ) -> Result<SurfaceDetail> {
        match &*own.place {
            DetailPlace::On(skin) => {
                let on = self.skin(skin, base, earlier, name)?;
                let sizes = &mut *self.sizes;
                Ok(match &own.work {
                    DetailWork::Drawn(drawing, side, depth) => SurfaceDetail::Drawn {
                        drawing: planned_drawing(drawing, sizes)?,
                        on,
                        side: *side,
                        depth: mm(&own.work, "depth", *depth, sizes),
                    },
                    DetailWork::Pierced(drawing) => SurfaceDetail::Pierced {
                        drawing: planned_drawing(drawing, sizes)?,
                        on,
                    },
                    DetailWork::Grip(grip) => SurfaceDetail::Grip {
                        on,
                        grip: Box::new(planned_grip(grip, skin, sizes)),
                    },
                    DetailWork::Texture(map, texture, side) => SurfaceDetail::Texture {
                        map: planned_map(map)?,
                        on,
                        side: *side,
                        texture: Box::new(planned_texture(texture, skin, sizes)?),
                    },
                    DetailWork::Inlay(drawing, inlay, piece) => {
                        planned_inlay(drawing, InlayPlace::On(Box::new(on)), inlay, *piece, sizes)?
                    }
                })
            }
            DetailPlace::Along(by) => {
                let sizes = &mut *self.sizes;
                let still = [Formula::mm(0.), Formula::mm(0.)];
                let by = PlannedProjection {
                    from: shapes::section_plane(&by.from, None, still, sizes),
                    stretch: sizes.size(by, "stretch", &Dim::fixed(by.stretch)),
                };
                match &own.work {
                    DetailWork::Drawn(drawing, side, depth) => Ok(SurfaceDetail::Along {
                        drawing: planned_drawing(drawing, sizes)?,
                        by,
                        side: *side,
                        depth: mm(&own.work, "depth", *depth, sizes),
                    }),
                    DetailWork::Inlay(drawing, inlay, piece) => {
                        planned_inlay(drawing, InlayPlace::Along(by), inlay, *piece, sizes)
                    }
                    DetailWork::Pierced(_) | DetailWork::Grip(_) | DetailWork::Texture(..) => {
                        Err(Error::unsupported("this detail needs a skin"))
                    }
                }
            }
        }
    }

    fn skin(
        &mut self,
        own: &SkinRecipe,
        base: &Arc<Recipe>,
        earlier: &[Key],
        name: &Key,
    ) -> Result<PlannedSkin> {
        let stage = steps_back(base, &own.of).map(|back| (back, earlier.iter().rev().nth(back)));
        let of = match stage {
            Some((0, _)) => SkinSource::Current,
            Some((_, Some(feature))) => SkinSource::Feature(feature.clone()),
            Some((_, None)) => {
                return Err(Error::unsupported("the solid of a skin is not a feature"));
            }
            None => SkinSource::Solid(Box::new(self.apart(&own.of, name)?)),
        };
        let at = [
            ("skin_x", own.at.x),
            ("skin_y", own.at.y),
            ("skin_z", own.at.z),
        ]
        .map(|(label, at)| {
            if at == Length::ZERO {
                Formula::mm(0.)
            } else {
                mm(own, label, at, self.sizes)
            }
        });
        Ok(PlannedSkin {
            of,
            at,
            up: direction(own.up),
            reach: match own.whole {
                Some(_) => SkinReach::Whole,
                None => SkinReach::Face,
            },
        })
    }

    /// A solid that only shows where a skin is. None of its faces are in the part, so a name that
    /// repeats one of the part loses nothing
    fn apart(&mut self, own: &Recipe, name: &Key) -> Result<SurfaceSolid> {
        let known = self.omissions.len();
        let solid = if applies(own) {
            let part = self.wave(own, name.clone(), &mut Names::default())?;
            let body = part
                .wave2e_body()
                .ok_or_else(|| Error::unsupported("the solid of a skin has no body"))?;
            SurfaceSolid::Body(Box::new(body.clone()))
        } else {
            SurfaceSolid::Stock(Box::new(self.operand(own, name)?))
        };
        self.omissions.truncate(known);
        Ok(solid)
    }
}

fn planned_grip(own: &Grip, skin: &SkinRecipe, sizes: &mut Dimensions) -> GripSpec<Formula> {
    let mut stop = |label, end| match end {
        GripEnd::RunOut(run) => GripStop::RunOut(mm(own, label, run, sizes)),
        GripEnd::Open => GripStop::Open,
    };
    let (low, high) = (stop("low_run", own.low), stop("high_run", own.high));
    GripSpec {
        lean: match own.pattern {
            GripPattern::Straight => GripLean::Straight,
            GripPattern::Diagonal(a) => GripLean::Diagonal(sizes.size(own, "lean", &Dim::fixed(a))),
            GripPattern::Diamond(a) => GripLean::Diamond(sizes.size(own, "lean", &Dim::fixed(a))),
        },
        pitch: mm(own, "pitch", own.pitch, sizes),
        depth: mm(own, "depth", own.depth, sizes),
        length: along(own.length, skin, mm(own, "length", own.length, sizes)),
        low,
        high,
    }
}

fn planned_map(own: &HeightMap) -> Result<PlannedHeightMap> {
    let rows: Vec<_> = (0..own.rows()).map(|row| own.0.row(row).to_vec()).collect();
    PlannedHeightMap::fixed(&rows, HeightScale::Unit)
        .map_err(|why| Error::unsupported(why.to_string()))
}

fn planned_texture(
    own: &Texture,
    skin: &SkinRecipe,
    sizes: &mut Dimensions,
) -> Result<TextureSpec<Formula>> {
    Ok(TextureSpec {
        span: match own.span {
            TextureSpan::Width(width) => TextureReach::Width(mm(own, "width", width, sizes)),
            TextureSpan::Around(copies) => TextureReach::Around(many(copies)?),
        },
        height: along(own.height, skin, mm(own, "height", own.height, sizes)),
        relief: mm(own, "relief", own.relief, sizes),
        cell: mm(own, "cell", own.cell, sizes),
        fade: mm(own, "fade", own.fade, sizes),
        most_triangles: many(own.most_triangles)?,
    })
}

fn planned_inlay(
    drawing: &DrawingRecipe,
    place: InlayPlace,
    own: &Inlay,
    piece: InlayPiece,
    sizes: &mut Dimensions,
) -> Result<SurfaceDetail> {
    Ok(SurfaceDetail::Inlay {
        drawing: planned_drawing(drawing, sizes)?,
        place,
        depth: mm(own, "depth", own.depth, sizes),
        hold: match own.fit {
            InlayFit::Bonded => InlayHold::Bonded,
            InlayFit::Lip(lip) => InlayHold::Lip {
                width: mm(own, "lip_width", lip.width, sizes),
                below: mm(own, "lip_below", lip.below, sizes),
            },
            InlayFit::Gap(gap) => InlayHold::Gap(mm(own, "gap", gap, sizes)),
        },
        piece,
    })
}

impl From<OpenEnds> for TextureOpen {
    fn from(own: OpenEnds) -> Self {
        match own {
            OpenEnds::None => Self::None,
            OpenEnds::Low => Self::Low,
            OpenEnds::High => Self::High,
            OpenEnds::Both => Self::Both,
        }
    }
}
