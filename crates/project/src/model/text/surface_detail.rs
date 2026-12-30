//! Archive forms of skins, drawings, grips, textures and inlays.
use super::super::words::BooleanWord;
use super::shapes::{point, point_text};
use super::surfaces::SolidText;
use super::*;
use feruscad_files::parametric::surface_detail::{
    DetailSide, GripSpec, HeightRows, HeightScale, InlayHold, InlayPiece, InlayPlace,
    PlannedDrawing, PlannedHeightMap, PlannedProjection, PlannedSkin, PlannedText, SkinReach,
    SkinSource, SurfaceDetail, TextureSide, TextureSpec,
};
use feruscad_kernel::TextAlign;

/// Most drawings inside of one another
const MOST_NESTED: usize = 16;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum DetailText {
    Drawn {
        drawing: DrawingText,
        on: SkinText,
        side: DetailSide,
        depth: FormulaText,
    },
    Pierced {
        drawing: DrawingText,
        on: SkinText,
    },
    Along {
        drawing: DrawingText,
        by: ProjectionText,
        side: DetailSide,
        depth: FormulaText,
    },
    Grip {
        on: SkinText,
        grip: Box<GripSpec<FormulaText>>,
    },
    Texture {
        map: HeightMapText,
        on: SkinText,
        side: TextureSide,
        texture: Box<TextureSpec<FormulaText>>,
    },
    Inlay {
        drawing: DrawingText,
        place: PlaceText,
        depth: FormulaText,
        hold: InlayHold<FormulaText>,
        piece: InlayPiece,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum PlaceText {
    On(SkinText),
    Along(ProjectionText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SkinText {
    of: SourceText,
    at: [FormulaText; 3],
    up: DirectionText,
    reach: SkinReach,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum SourceText {
    Current,
    Feature(Name),
    Solid(Box<RawValue>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProjectionText {
    from: PlaneText,
    stretch: FormulaText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum DrawingText {
    Sketch(SketchText),
    Text {
        text: String,
        font: Box<RawValue>,
        size: FormulaText,
        align: AlignWord,
    },
    Combined {
        op: BooleanWord,
        drawings: Vec<Self>,
    },
    Moved {
        drawing: Box<Self>,
        by: [FormulaText; 2],
    },
    Centered(Box<Self>),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum AlignWord {
    Left,
    Center,
    Right,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum HeightMapText {
    /// Rows of plain numbers, all on one line as a picture has very many
    Fixed(Box<RawValue>),
    Driven {
        rows: Vec<Vec<FormulaText>>,
        scale: HeightScale,
    },
}

impl From<TextAlign> for AlignWord {
    fn from(own: TextAlign) -> Self {
        match own {
            TextAlign::Left => Self::Left,
            TextAlign::Center => Self::Center,
            TextAlign::Right => Self::Right,
        }
    }
}

impl From<AlignWord> for TextAlign {
    fn from(own: AlignWord) -> Self {
        match own {
            AlignWord::Left => Self::Left,
            AlignWord::Center => Self::Center,
            AlignWord::Right => Self::Right,
        }
    }
}

fn packed(value: &impl Serialize) -> Written<Box<RawValue>> {
    to_raw_value(value).map_err(|e| NotPortable::Text(e.to_string()))
}

fn unpacked<T: serde::de::DeserializeOwned>(raw: &RawValue) -> Read<T> {
    serde_json::from_str(raw.get()).map_err(|e| ModelReadError::Text(e.to_string()))
}

impl DrawingText {
    fn of(own: &PlannedDrawing, remaining: usize) -> Written<Self> {
        let sub = |own| {
            let next = remaining.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
            Self::of(own, next)
        };
        Ok(match own {
            PlannedDrawing::Sketch(sketch) => Self::Sketch(SketchText::of(sketch)?),
            PlannedDrawing::Text(own) => Self::Text {
                text: own.text.clone(),
                font: packed(&own.font.as_ref())?,
                size: FormulaText::of(&own.size)?,
                align: own.align.into(),
            },
            PlannedDrawing::Combined { op, drawings } => Self::Combined {
                op: (*op).into(),
                drawings: each(drawings, sub)?,
            },
            PlannedDrawing::Moved { drawing, by } => Self::Moved {
                drawing: Box::new(sub(drawing)?),
                by: pair(by.each_ref(), FormulaText::of)?,
            },
            PlannedDrawing::Centered(drawing) => Self::Centered(Box::new(sub(drawing)?)),
        })
    }

    fn drawing(self, remaining: usize) -> Read<PlannedDrawing> {
        let sub = |own: Self| {
            let next = remaining
                .checked_sub(1)
                .ok_or(ModelReadError::ToolNesting)?;
            own.drawing(next)
        };
        Ok(match self {
            Self::Sketch(sketch) => {
                let (sketch, offset) = sketch.sketch()?;
                if offset.is_some() {
                    return Err(ModelReadError::Text(
                        "a drawing on a surface has no offset".into(),
                    ));
                }
                PlannedDrawing::Sketch(Box::new(sketch))
            }
            Self::Text {
                text,
                font,
                size,
                align,
            } => PlannedDrawing::Text(PlannedText {
                text,
                font: unpacked::<Vec<u8>>(&font)?.into(),
                size: size.formula()?,
                align: align.into(),
            }),
            Self::Combined { op, drawings } => PlannedDrawing::Combined {
                op: op.into(),
                drawings: each(drawings, sub)?,
            },
            Self::Moved { drawing, by } => PlannedDrawing::Moved {
                drawing: Box::new(sub(*drawing)?),
                by: pair(by, |f| f.formula())?,
            },
            Self::Centered(drawing) => PlannedDrawing::Centered(Box::new(sub(*drawing)?)),
        })
    }
}

impl SkinText {
    fn of(own: &PlannedSkin, remaining: usize) -> Written<Self> {
        Ok(Self {
            of: match &own.of {
                SkinSource::Current => SourceText::Current,
                SkinSource::Feature(name) => SourceText::Feature(name.into()),
                SkinSource::Solid(solid) => {
                    let next = remaining.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
                    SourceText::Solid(packed(&SolidText::of(solid, next)?)?)
                }
            },
            at: point_text(&own.at)?,
            up: DirectionText::of(&own.up)?,
            reach: own.reach,
        })
    }

    fn skin(self, remaining: usize) -> Read<PlannedSkin> {
        Ok(PlannedSkin {
            of: match self.of {
                SourceText::Current => SkinSource::Current,
                SourceText::Feature(name) => SkinSource::Feature(name.0),
                SourceText::Solid(raw) => {
                    let next = remaining
                        .checked_sub(1)
                        .ok_or(ModelReadError::ToolNesting)?;
                    let solid: SolidText = unpacked(&raw)?;
                    SkinSource::Solid(Box::new(solid.solid(next)?))
                }
            },
            at: point(self.at)?,
            up: self.up.direction()?,
            reach: self.reach,
        })
    }
}

impl ProjectionText {
    fn of(own: &PlannedProjection) -> Written<Self> {
        Ok(Self {
            from: PlaneText::of(&own.from)?,
            stretch: FormulaText::of(&own.stretch)?,
        })
    }

    fn projection(self) -> Read<PlannedProjection> {
        Ok(PlannedProjection {
            from: self.from.plane(None)?,
            stretch: self.stretch.formula()?,
        })
    }
}

impl HeightMapText {
    fn of(own: &PlannedHeightMap) -> Written<Self> {
        Ok(match own.rows() {
            HeightRows::Fixed(map) => {
                let rows: Vec<_> = (0..map.rows()).map(|row| map.row(row)).collect();
                Self::Fixed(packed(&rows)?)
            }
            HeightRows::Driven(rows, scale) => Self::Driven {
                rows: each(rows, |row| each(row, FormulaText::of))?,
                scale,
            },
        })
    }

    fn map(self) -> Read<PlannedHeightMap> {
        match self {
            Self::Fixed(raw) => {
                let rows: Vec<Vec<f64>> = unpacked(&raw)?;
                PlannedHeightMap::fixed(&rows, HeightScale::Unit)
            }
            Self::Driven { rows, scale } => {
                let rows = each(rows, |row| each(row, |f| f.formula()))?;
                PlannedHeightMap::driven(rows, scale)
            }
        }
        .map_err(|e| ModelReadError::Text(e.to_string()))
    }
}

impl DetailText {
    pub(super) fn of(own: &SurfaceDetail, remaining: usize) -> Written<Self> {
        let drawn = |own| DrawingText::of(own, MOST_NESTED);
        let skin = |own| SkinText::of(own, remaining);
        let mut size = FormulaText::of;
        Ok(match own {
            SurfaceDetail::Drawn {
                drawing,
                on,
                side,
                depth,
            } => Self::Drawn {
                drawing: drawn(drawing)?,
                on: skin(on)?,
                side: *side,
                depth: size(depth)?,
            },
            SurfaceDetail::Pierced { drawing, on } => Self::Pierced {
                drawing: drawn(drawing)?,
                on: skin(on)?,
            },
            SurfaceDetail::Along {
                drawing,
                by,
                side,
                depth,
            } => Self::Along {
                drawing: drawn(drawing)?,
                by: ProjectionText::of(by)?,
                side: *side,
                depth: size(depth)?,
            },
            SurfaceDetail::Grip { on, grip } => Self::Grip {
                on: skin(on)?,
                grip: Box::new(grip.try_map(&mut size)?),
            },
            SurfaceDetail::Texture {
                map,
                on,
                side,
                texture,
            } => Self::Texture {
                map: HeightMapText::of(map)?,
                on: skin(on)?,
                side: *side,
                texture: Box::new(texture.try_map(&mut size)?),
            },
            SurfaceDetail::Inlay {
                drawing,
                place,
                depth,
                hold,
                piece,
            } => Self::Inlay {
                drawing: drawn(drawing)?,
                place: match place {
                    InlayPlace::On(on) => PlaceText::On(skin(on)?),
                    InlayPlace::Along(by) => PlaceText::Along(ProjectionText::of(by)?),
                },
                depth: size(depth)?,
                hold: hold.try_map(&mut size)?,
                piece: *piece,
            },
        })
    }

    pub(super) fn detail(self, remaining: usize) -> Read<SurfaceDetail> {
        let drawn = |own: DrawingText| own.drawing(MOST_NESTED);
        let skin = |own: SkinText| own.skin(remaining);
        let mut size = FormulaText::formula;
        Ok(match self {
            Self::Drawn {
                drawing,
                on,
                side,
                depth,
            } => SurfaceDetail::Drawn {
                drawing: drawn(drawing)?,
                on: skin(on)?,
                side,
                depth: depth.formula()?,
            },
            Self::Pierced { drawing, on } => SurfaceDetail::Pierced {
                drawing: drawn(drawing)?,
                on: skin(on)?,
            },
            Self::Along {
                drawing,
                by,
                side,
                depth,
            } => SurfaceDetail::Along {
                drawing: drawn(drawing)?,
                by: by.projection()?,
                side,
                depth: depth.formula()?,
            },
            Self::Grip { on, grip } => SurfaceDetail::Grip {
                on: skin(on)?,
                grip: Box::new(grip.try_map(&mut size)?),
            },
            Self::Texture {
                map,
                on,
                side,
                texture,
            } => SurfaceDetail::Texture {
                map: map.map()?,
                on: skin(on)?,
                side,
                texture: Box::new(texture.try_map(&mut size)?),
            },
            Self::Inlay {
                drawing,
                place,
                depth,
                hold,
                piece,
            } => SurfaceDetail::Inlay {
                drawing: drawn(drawing)?,
                place: match place {
                    PlaceText::On(on) => InlayPlace::On(Box::new(skin(on)?)),
                    PlaceText::Along(by) => InlayPlace::Along(by.projection()?),
                },
                depth: depth.formula()?,
                hold: hold.try_map(&mut size)?,
                piece,
            },
        })
    }
}
