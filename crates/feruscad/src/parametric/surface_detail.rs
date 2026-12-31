//! Skins, projected drawings, grips, textures and inlays.
use feruscad_files::parametric::SolidEdit;
use feruscad_files::parametric::surface_detail::{
    self as detail, AlongSkin, DetailSide, GripLean, GripSpec, GripStop, Hold, InlayHold,
    InlayPiece, InlayPlace, Projection as PlacedProjection, Skin as PlacedSkin, SkinReach,
    SkinSource, SurfaceDetail, TextureOpen, TextureReach, TextureSide, TextureSpec,
};
use feruscad_files::parametric::terms::{Heights, Measure, Named, Outline, Point, Positive};

use super::recorded::*;
use super::*;
use crate::parametric::{DrawingRecipe, RecipeNode};
use crate::{
    Angle, Direction as Way, Grip, GripEnd, GripPattern, HeightMap, Inlay, InlayFit, OpenEnds,
    Skin, Solid, Texture, TextureSpan,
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

/// Where a detail goes
#[derive(Clone, Debug)]
pub(crate) enum DetailPlace {
    On(DetailSkin),
    Along(PlacedProjection<Recorded>),
}

#[derive(Clone, Debug)]
pub(crate) struct DetailSkin {
    skin: PlacedSkin<Recorded>,
    /// From end to end, for a skin over a whole side
    whole: Option<Length>,
    /// The solid with the skin, unless it is a state of the one that the detail goes onto
    apart: Option<Arc<Recipe>>,
}

impl DetailPlace {
    /// `None` for a skin that no solid in the construction has
    pub fn on(skin: &Skin, base: &Solid) -> Option<Self> {
        let origin = skin.origin()?;
        let of = origin.of.root();
        let steps = steps_back(base.recipe(), of);
        let source = match steps {
            Some(0) => SkinSource::Current {},
            Some(steps) => SkinSource::Feature { name: Named(steps) },
            None => SkinSource::Solid { solid: tool(0) },
        };
        let size = |at: f64| {
            if at == 0. {
                Given::Fixed(0.)
            } else {
                given(at)
            }
        };
        let V3 { x, y, z } = origin.at.into();
        Some(Self::On(DetailSkin {
            skin: PlacedSkin {
                of: source,
                at: Point([x, y, z].map(size)),
                up: terms::Way(origin.up),
                reach: match origin.whole {
                    Some(_) => SkinReach::Whole,
                    None => SkinReach::Face,
                },
            },
            whole: origin.whole,
            apart: steps.is_none().then(|| of.clone()),
        }))
    }

    pub fn along(from: crate::Plane, stretch: f64) -> Option<Self> {
        Some(Self::Along(PlacedProjection {
            from: on(from),
            stretch: number(stretch),
        }))
    }
}

/// What a detail does at its place
#[derive(Clone, Debug)]
pub(crate) enum DetailWork {
    Drawn(Outline<Recorded>, DetailSide, Positive<Recorded>),
    Pierced(Outline<Recorded>),
    Grip(Grip),
    Texture(HeightMap, Texture, TextureSide),
    Inlay {
        drawing: Outline<Recorded>,
        depth: Positive<Recorded>,
        hold: Hold<Recorded>,
        piece: InlayPiece,
    },
}

impl DetailWork {
    pub fn drawn(drawing: &Arc<DrawingRecipe>, side: DetailSide, depth: Length) -> Self {
        Self::Drawn(outline(drawing), side, long(depth))
    }

    pub fn pierced(drawing: &Arc<DrawingRecipe>) -> Self {
        Self::Pierced(outline(drawing))
    }

    /// Both pieces of an inlay, which share their sizes
    pub fn inlaid(drawing: &Arc<DrawingRecipe>, own: &Inlay) -> [Self; 2] {
        let hold = match own.fit {
            InlayFit::Bonded => InlayHold::Bonded,
            InlayFit::Lip(lip) => InlayHold::Lip {
                width: size("lip_width", lip.width),
                below: size("lip_below", lip.below),
            },
            InlayFit::Gap(gap) => InlayHold::Gap(size("gap", gap)),
        };
        let (drawing, depth) = (outline(drawing), long(own.depth));
        let hold = Hold(Box::new(hold));
        [InlayPiece::Body, InlayPiece::Inlay].map(|piece| Self::Inlay {
            drawing: drawing.clone(),
            depth: depth.clone(),
            hold: hold.clone(),
            piece,
        })
    }

    fn at(self, place: DetailPlace) -> Record<SurfaceDetail<Recorded>> {
        Ok(match (self, place) {
            (Self::Drawn(drawing, side, depth), DetailPlace::On(own)) => SurfaceDetail::Drawn {
                drawing,
                on: own.skin,
                side,
                depth,
            },
            (Self::Drawn(drawing, side, depth), DetailPlace::Along(by)) => SurfaceDetail::Along {
                drawing,
                by,
                side,
                depth,
            },
            (Self::Pierced(drawing), DetailPlace::On(own)) => SurfaceDetail::Pierced {
                drawing,
                on: own.skin,
            },
            (Self::Grip(own), DetailPlace::On(on)) => SurfaceDetail::Grip {
                grip: grip(&own, &on),
                on: on.skin,
            },
            (Self::Texture(map, own, side), DetailPlace::On(on)) => SurfaceDetail::Texture {
                map: Heights(map),
                texture: texture(&own, &on)?,
                on: on.skin,
                side,
            },
            (
                Self::Inlay {
                    drawing,
                    depth,
                    hold,
                    piece,
                },
                place,
            ) => SurfaceDetail::Inlay {
                drawing,
                place: match place {
                    DetailPlace::On(own) => InlayPlace::On { on: own.skin },
                    DetailPlace::Along(by) => InlayPlace::Along { by },
                },
                depth,
                hold,
                piece,
            },
            (Self::Pierced(_) | Self::Grip(_) | Self::Texture(..), DetailPlace::Along(_)) => {
                return Err("this detail needs a skin");
            }
        })
    }
}

impl Solid {
    /// Keeps how a detail was made. Without a place it has no editable construction, which a
    /// capture tells
    pub(crate) fn detailed(
        self,
        base: &Solid,
        place: Option<DetailPlace>,
        work: DetailWork,
    ) -> Self {
        let Some(place) = place else {
            return self;
        };
        let apart = match &place {
            DetailPlace::On(own) => own.apart.clone(),
            DetailPlace::Along(_) => None,
        };
        let detail = work.at(place).map(|detail| SolidEdit::Detail { detail });
        self.of_edit_with(base, Recording::new(detail), apart.into_iter().collect())
    }
}

fn size(label: &'static str, size: Length) -> Given {
    Given::Named(label, Measure::Length, Arc::new(size.in_mm()))
}

fn many(count: usize) -> Record<Given> {
    if i32::try_from(count).is_err() {
        return Err("a count of a texture is beyond the counts that a model can hold");
    }
    Ok(Given::Number(Dim::fixed(count as f64)))
}

/// The length of a band or a texture. One as long as its whole skin follows that
fn along(label: &'static str, own: Length, skin: &DetailSkin) -> AlongSkin<Given> {
    if skin.whole == Some(own) {
        AlongSkin::OfSkin {
            share: Given::Number(Dim::fixed(1.)),
            plus: Given::Length(Dim::fixed(Length::ZERO)),
        }
    } else {
        AlongSkin::Length(size(label, own))
    }
}

fn grip(own: &Grip, skin: &DetailSkin) -> detail::Grip<Recorded> {
    let lean = |angle: Angle| Given::Named("lean", Measure::Angle, Arc::new(angle.in_degrees()));
    let stop = |label, end| match end {
        GripEnd::RunOut(run) => GripStop::RunOut(size(label, run)),
        GripEnd::Open => GripStop::Open,
    };
    detail::Grip(Box::new(GripSpec {
        lean: match own.pattern {
            GripPattern::Straight => GripLean::Straight,
            GripPattern::Diagonal(angle) => GripLean::Diagonal(lean(angle)),
            GripPattern::Diamond(angle) => GripLean::Diamond(lean(angle)),
        },
        pitch: size("pitch", own.pitch),
        depth: size("depth", own.depth),
        length: along("length", own.length, skin),
        low: stop("low_run", own.low),
        high: stop("high_run", own.high),
    }))
}

fn texture(own: &Texture, skin: &DetailSkin) -> Record<detail::Texture<Recorded>> {
    Ok(detail::Texture(Box::new(TextureSpec {
        span: match own.span {
            TextureSpan::Width(width) => TextureReach::Width(size("width", width)),
            TextureSpan::Around(copies) => TextureReach::Around(many(copies)?),
        },
        height: along("height", own.height, skin),
        relief: size("relief", own.relief),
        cell: size("cell", own.cell),
        fade: size("fade", own.fade),
        most_triangles: many(own.most_triangles)?,
    })))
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
