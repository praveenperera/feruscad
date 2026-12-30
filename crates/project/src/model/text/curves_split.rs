//! Curved outlines, composite wires, tool lists and split seams.
use super::shapes::{point, point_text};
use super::surfaces::SolidText;
use super::*;
use crate::model::words::AxisWord;
use feruscad_files::parametric::{
    CompositeWire, ControlRings, CurvedOutline, CurvedSolid, ListBoolean, PathStroke, Picked,
    PlannedJoint, PlannedSeam, PlannedSeams, PlannedSplit, PrinterDerived, RecipeFault, SeamJoint,
    SeamSpan, StationChange, StationSweep, StationWall, SurfaceFinish, SurfaceSolid, SweepOutline,
    SweepStation, ToolList, WireLoft, WireStroke,
};

fn sound<T>(made: Result<T, RecipeFault>) -> Read<T> {
    made.map_err(|why| ModelReadError::Text(why.to_string()))
}

pub(super) fn printer_rule_text(rule: &PrinterDerived) -> Written<PrinterRuleText> {
    match rule {
        PrinterDerived::Hole { nominal } => Ok(PrinterRuleText::Hole {
            nominal: FormulaText::of(nominal)?,
        }),
        PrinterDerived::Gap { fit } => Err(NotPortable::Text(format!("{fit:?} has no name"))),
        PrinterDerived::FirstLayer => Ok(PrinterRuleText::FirstLayer),
        PrinterDerived::BedRoom => Ok(PrinterRuleText::BedRoom),
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OutlineText {
    start: [FormulaText; 2],
    strokes: Vec<PathStroke<FormulaText>>,
}
impl OutlineText {
    fn of(own: &CurvedOutline) -> Written<Self> {
        Ok(Self {
            start: pair(own.start().each_ref(), FormulaText::of)?,
            strokes: each(own.strokes(), |s| s.try_map(FormulaText::of))?,
        })
    }
    fn outline(self) -> Read<CurvedOutline> {
        let start = pair(self.start, |f| f.formula())?;
        let strokes = each(self.strokes, |s| s.try_map(FormulaText::formula))?;
        sound(CurvedOutline::new(start, strokes))
    }
}

type StrokeText = WireStroke<FormulaText, DirectionText>;

fn wire_text(own: &CompositeWire) -> Written<Vec<StrokeText>> {
    each(own.strokes(), |s| {
        s.try_map(|f| Ok(FormulaText::of(f)?), DirectionText::of)
    })
}

fn wire(own: Vec<StrokeText>) -> Read<CompositeWire> {
    let strokes = each(own, |s| {
        s.try_map(|f| Ok(f.formula()?), |d| d.clone().direction())
    })?;
    sound(CompositeWire::new(strokes))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum StationOutline {
    Sketch(SketchText),
    Curved(OutlineText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StationText {
    share: FormulaText,
    run: FormulaText,
    outline: StationOutline,
}
impl StationText {
    fn of(own: &SweepStation) -> Written<Self> {
        Ok(Self {
            share: FormulaText::of(&own.share)?,
            run: FormulaText::of(&own.run)?,
            outline: match &own.outline {
                SweepOutline::Sketch(s) => StationOutline::Sketch(SketchText::of(s)?),
                SweepOutline::Curved(c) => StationOutline::Curved(OutlineText::of(c)?),
            },
        })
    }
    fn station(self) -> Read<SweepStation> {
        Ok(SweepStation {
            share: self.share.formula()?,
            run: self.run.formula()?,
            outline: match self.outline {
                StationOutline::Sketch(s) => {
                    let (sketch, offset) = s.sketch()?;
                    if offset.is_some() {
                        return Err(ModelReadError::Text(
                            "a sweep stop has no plane of its own".into(),
                        ));
                    }
                    SweepOutline::Sketch(sketch)
                }
                StationOutline::Curved(c) => SweepOutline::Curved(c.outline()?),
            },
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PickedText<T> {
    index: FormulaText,
    options: Vec<T>,
}
impl<T> PickedText<T> {
    fn of<A>(own: &Picked<A>, with: impl Fn(&A) -> Written<T>) -> Written<Self> {
        Ok(Self {
            index: FormulaText::of(&own.index)?,
            options: each(own.options(), with)?,
        })
    }
    fn picked<A>(self, with: impl Fn(T) -> Read<A>) -> Read<Picked<A>> {
        sound(Picked::new(
            self.index.formula()?,
            each(self.options, with)?,
        ))
    }
}

type JointText = SeamJoint<FormulaText, DirectionText>;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SeamText {
    plane: PlaneText,
    joint: PickedText<JointText>,
}
impl SeamText {
    fn of(own: &PlannedSeam) -> Written<Self> {
        Ok(Self {
            plane: PlaneText::of(&own.plane)?,
            joint: PickedText::of(&own.joint, |j: &PlannedJoint| {
                j.try_map(|f| Ok(FormulaText::of(f)?), DirectionText::of)
            })?,
        })
    }
    fn seam(self) -> Read<PlannedSeam> {
        Ok(PlannedSeam {
            plane: self.plane.plane(None)?,
            joint: self
                .joint
                .picked(|j| j.try_map(|f| Ok(f.formula()?), |d| d.clone().direction()))?,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum SpanText {
    Turned {
        axis: AxisWord,
        angles: [FormulaText; 2],
    },
    Shifted([[FormulaText; 3]; 2]),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum SeamsText {
    Listed(Vec<SeamText>),
    Even {
        pieces: FormulaText,
        seam: Box<SeamText>,
        span: SpanText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SplitText {
    seams: SeamsText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    most_reach: Option<PickedText<Option<FormulaText>>>,
}
impl SplitText {
    fn of(own: &PlannedSplit) -> Written<Self> {
        Ok(Self {
            seams: match own.seams() {
                PlannedSeams::Listed(all) => SeamsText::Listed(each(all, SeamText::of)?),
                PlannedSeams::Even { pieces, seam, span } => SeamsText::Even {
                    pieces: FormulaText::of(pieces)?,
                    seam: Box::new(SeamText::of(seam)?),
                    span: match span.as_ref() {
                        SeamSpan::Turned { axis, angles } => SpanText::Turned {
                            axis: (*axis).into(),
                            angles: pair(angles.each_ref(), FormulaText::of)?,
                        },
                        SeamSpan::Shifted(ends) => {
                            SpanText::Shifted(pair(ends.each_ref(), point_text)?)
                        }
                    },
                },
            },
            most_reach: own
                .most_reach
                .as_ref()
                .map(|reach| {
                    PickedText::of(reach, |f| {
                        Ok(f.as_ref().map(FormulaText::of).transpose()?)
                    })
                })
                .transpose()?,
        })
    }
    fn split(self) -> Read<PlannedSplit> {
        let seams = match self.seams {
            SeamsText::Listed(all) => PlannedSeams::Listed(each(all, SeamText::seam)?),
            SeamsText::Even { pieces, seam, span } => PlannedSeams::Even {
                pieces: pieces.formula()?,
                seam: Box::new(seam.seam()?),
                span: Box::new(match span {
                    SpanText::Turned { axis, angles } => SeamSpan::Turned {
                        axis: axis.into(),
                        angles: pair(angles, |f| f.formula())?,
                    },
                    SpanText::Shifted(ends) => SeamSpan::Shifted(pair(ends, point)?),
                }),
            },
        };
        let mut split = sound(PlannedSplit::new(seams))?;
        split.most_reach = self
            .most_reach
            .map(|reach| reach.picked(|f| Ok(f.map(|f| f.formula()).transpose()?)))
            .transpose()?;
        Ok(split)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum CurvedText {
    Revolve {
        on: PlaneText,
        outline: OutlineText,
        axis_origin: [FormulaText; 2],
        axis_dir: [FormulaText; 2],
        angle: FormulaText,
    },
    Extrude {
        on: PlaneText,
        outline: OutlineText,
        height: FormulaText,
    },
    Sweep {
        stations: Vec<StationText>,
        path: Vec<StrokeText>,
        change: StationChange<FormulaText>,
        up: Option<DirectionText>,
        wall: StationWall<FormulaText>,
    },
    Loft(Vec<Vec<StrokeText>>),
    Controls {
        rows: Vec<Vec<[FormulaText; 3]>>,
        degrees: [u8; 2],
    },
    Ridge {
        radius: FormulaText,
        pitch: FormulaText,
        height: FormulaText,
        depth: Option<FormulaText>,
        half_width: Option<FormulaText>,
        crest: FormulaText,
        is_left: bool,
        is_inward: bool,
    },
    Tools {
        base: Box<RawValue>,
        op: ListBoolean,
        tools: Vec<Box<RawValue>>,
    },
    FinishWithin {
        base: Box<RawValue>,
        corners: [[FormulaText; 3]; 2],
        finish: SurfaceFinish,
        size: FormulaText,
    },
    Split {
        whole: Box<RawValue>,
        split: Box<SplitText>,
    },
}

impl CurvedText {
    pub(super) fn of(own: &CurvedSolid, remaining: usize) -> Written<Self> {
        let sub = |solid: &SurfaceSolid| -> Written<_> {
            let next = remaining.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
            to_raw_value(&SolidText::of(solid, next)?).map_err(|e| NotPortable::Text(e.to_string()))
        };
        Ok(match own {
            CurvedSolid::Revolve {
                on,
                outline,
                axis_origin,
                axis_dir,
                angle,
            } => Self::Revolve {
                on: PlaneText::of(on)?,
                outline: OutlineText::of(outline)?,
                axis_origin: pair(axis_origin.each_ref(), FormulaText::of)?,
                axis_dir: pair(axis_dir.each_ref(), FormulaText::of)?,
                angle: FormulaText::of(angle)?,
            },
            CurvedSolid::Extrude {
                on,
                outline,
                height,
            } => Self::Extrude {
                on: PlaneText::of(on)?,
                outline: OutlineText::of(outline)?,
                height: FormulaText::of(height)?,
            },
            CurvedSolid::Sweep(sweep) => Self::Sweep {
                stations: each(sweep.stations(), StationText::of)?,
                path: wire_text(&sweep.path)?,
                change: match &sweep.change {
                    StationChange::Smooth(bulge) => {
                        StationChange::Smooth(bulge.as_ref().map(FormulaText::of).transpose()?)
                    }
                    StationChange::Straight => StationChange::Straight,
                    StationChange::Eased => StationChange::Eased,
                },
                up: sweep.up.as_ref().map(DirectionText::of).transpose()?,
                wall: match &sweep.wall {
                    StationWall::Solid => StationWall::Solid,
                    StationWall::Inside(f) => StationWall::Inside(FormulaText::of(f)?),
                    StationWall::Outside(f) => StationWall::Outside(FormulaText::of(f)?),
                },
            },
            CurvedSolid::Loft(loft) => Self::Loft(each(loft.wires(), wire_text)?),
            CurvedSolid::Controls(grid) => Self::Controls {
                rows: each(grid.rows(), |row| each(row, point_text))?,
                degrees: grid.degrees(),
            },
            CurvedSolid::Ridge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
                is_left,
                is_inward,
            } => Self::Ridge {
                radius: FormulaText::of(radius)?,
                pitch: FormulaText::of(pitch)?,
                height: FormulaText::of(height)?,
                depth: depth.as_ref().map(FormulaText::of).transpose()?,
                half_width: half_width.as_ref().map(FormulaText::of).transpose()?,
                crest: FormulaText::of(crest)?,
                is_left: *is_left,
                is_inward: *is_inward,
            },
            CurvedSolid::Tools(list) => Self::Tools {
                base: sub(list.base())?,
                op: list.op(),
                tools: each(list.tools(), sub)?,
            },
            CurvedSolid::FinishWithin {
                base,
                corners,
                finish,
                size,
            } => Self::FinishWithin {
                base: sub(base)?,
                corners: pair(corners.each_ref(), point_text)?,
                finish: *finish,
                size: FormulaText::of(size)?,
            },
            CurvedSolid::Split { whole, split } => Self::Split {
                whole: sub(whole)?,
                split: Box::new(SplitText::of(split)?),
            },
        })
    }

    pub(super) fn solid(self, remaining: usize) -> Read<CurvedSolid> {
        let sub = |raw: Box<RawValue>| -> Read<SurfaceSolid> {
            let next = remaining
                .checked_sub(1)
                .ok_or(ModelReadError::ToolNesting)?;
            let own: SolidText =
                serde_json::from_str(raw.get()).map_err(|e| ModelReadError::Text(e.to_string()))?;
            own.solid(next)
        };
        Ok(match self {
            Self::Revolve {
                on,
                outline,
                axis_origin,
                axis_dir,
                angle,
            } => CurvedSolid::Revolve {
                on: on.plane(None)?,
                outline: outline.outline()?,
                axis_origin: pair(axis_origin, |f| f.formula())?,
                axis_dir: pair(axis_dir, |f| f.formula())?,
                angle: angle.formula()?,
            },
            Self::Extrude {
                on,
                outline,
                height,
            } => CurvedSolid::Extrude {
                on: on.plane(None)?,
                outline: outline.outline()?,
                height: height.formula()?,
            },
            Self::Sweep {
                stations,
                path,
                change,
                up,
                wall,
            } => {
                let stations = each(stations, StationText::station)?;
                let mut sweep = sound(StationSweep::new(stations, wire(path)?))?;
                sweep.change = match change {
                    StationChange::Smooth(bulge) => {
                        StationChange::Smooth(bulge.map(|f| f.formula()).transpose()?)
                    }
                    StationChange::Straight => StationChange::Straight,
                    StationChange::Eased => StationChange::Eased,
                };
                sweep.up = up.map(DirectionText::direction).transpose()?;
                sweep.wall = match wall {
                    StationWall::Solid => StationWall::Solid,
                    StationWall::Inside(f) => StationWall::Inside(f.formula()?),
                    StationWall::Outside(f) => StationWall::Outside(f.formula()?),
                };
                CurvedSolid::Sweep(Box::new(sweep))
            }
            Self::Loft(wires) => CurvedSolid::Loft(sound(WireLoft::new(each(wires, wire)?))?),
            Self::Controls {
                rows,
                degrees: [along, up],
            } => {
                let rows = each(rows, |row| each(row, point))?;
                CurvedSolid::Controls(sound(ControlRings::new(rows, along, up))?)
            }
            Self::Ridge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
                is_left,
                is_inward,
            } => CurvedSolid::Ridge {
                radius: radius.formula()?,
                pitch: pitch.formula()?,
                height: height.formula()?,
                depth: depth.map(|f| f.formula()).transpose()?,
                half_width: half_width.map(|f| f.formula()).transpose()?,
                crest: crest.formula()?,
                is_left,
                is_inward,
            },
            Self::Tools { base, op, tools } => CurvedSolid::Tools(Box::new(sound(ToolList::new(
                sub(base)?,
                op,
                each(tools, sub)?,
            ))?)),
            Self::FinishWithin {
                base,
                corners,
                finish,
                size,
            } => CurvedSolid::FinishWithin {
                base: Box::new(sub(base)?),
                corners: pair(corners, point)?,
                finish,
                size: size.formula()?,
            },
            Self::Split { whole, split } => CurvedSolid::Split {
                whole: Box::new(sub(whole)?),
                split: Box::new(split.split()?),
            },
        })
    }
}
