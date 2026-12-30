use super::curves_split::CurvedText;
use super::motion::TrainText;
use super::shapes::{point, point_text};
use super::text_inputs::DrawnSolidText;
use super::*;
use feruscad_files::parametric::{
    PlannedSection, PlannedSurface, SurfaceEdges, SurfaceEnd, SurfaceFinish, SurfaceSide,
    SurfaceSolid, TrainMember, WireSection, WormMember,
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Section {
    on: PlaneText,
    sketch: SketchText,
}
impl Section {
    pub(super) fn of(s: &PlannedSection) -> Written<Self> {
        Ok(Self {
            on: PlaneText::of(&s.on)?,
            sketch: SketchText::of(&s.sketch)?,
        })
    }
    pub(super) fn section(self) -> Read<PlannedSection> {
        let (sketch, offset) = self.sketch.sketch()?;
        Ok(PlannedSection {
            on: self.on.plane(offset)?,
            sketch,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum End {
    Free,
    Leaning(FormulaText),
    Point([FormulaText; 3]),
    Round([FormulaText; 3]),
}
impl End {
    fn of(e: &SurfaceEnd) -> Written<Self> {
        Ok(match e {
            SurfaceEnd::Free => Self::Free,
            SurfaceEnd::Leaning(f) => Self::Leaning(FormulaText::of(f)?),
            SurfaceEnd::Point(p) => Self::Point(point_text(p)?),
            SurfaceEnd::Round(p) => Self::Round(point_text(p)?),
        })
    }
    fn end(self) -> Read<SurfaceEnd> {
        Ok(match self {
            Self::Free => SurfaceEnd::Free,
            Self::Leaning(f) => SurfaceEnd::Leaning(f.formula()?),
            Self::Point(p) => SurfaceEnd::Point(point(p)?),
            Self::Round(p) => SurfaceEnd::Round(point(p)?),
        })
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Surface {
    Loft {
        sections: Vec<Section>,
        ends: [End; 2],
    },
    Rings(Vec<Vec<[FormulaText; 3]>>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum SolidText {
    Curved(Box<CurvedText>),
    Split {
        base: Box<RawValue>,
        plane: Box<PlaneText>,
        positive: bool,
    },
    ExtrudeTo {
        section: Box<Section>,
        target: Box<RawValue>,
        into: FormulaText,
    },
    Sweep {
        section: Box<Section>,
        path: Vec<WireSection<[FormulaText; 3]>>,
        upright: DirectionText,
        stops: Vec<[FormulaText; 2]>,
    },
    OpenShell {
        base: Box<RawValue>,
        normal: DirectionText,
        wall: FormulaText,
    },
    Drawn(Box<DrawnSolidText>),
    Blend {
        base: Box<RawValue>,
        tool: Box<RawValue>,
        normal: DirectionText,
        radius: FormulaText,
        cell: FormulaText,
    },
    Moved {
        base: Box<RawValue>,
        by: TransformText,
    },
    Worm {
        member: WormMember,
        teeth: FormulaText,
        module: FormulaText,
        backlash: FormulaText,
        diameter: FormulaText,
        length: FormulaText,
        thickness: FormulaText,
    },
    Stock(Box<OperandText>),
    Gear {
        train: TrainText,
        member: TrainMember,
    },
    Bar {
        from: [FormulaText; 3],
        to: [FormulaText; 3],
        radius: FormulaText,
    },
    ShapedExtrude {
        section: Section,
        height: FormulaText,
        twist: FormulaText,
        taper: FormulaText,
    },
    Surface {
        surface: Surface,
        wall: Option<(FormulaText, SurfaceSide)>,
    },
    Boolean {
        base: Box<RawValue>,
        op: super::super::words::BooleanWord,
        tool: Box<RawValue>,
    },
    Pattern {
        base: Box<RawValue>,
        seed: Box<RawValue>,
        layout: Box<LayoutText>,
    },
    Finish {
        base: Box<RawValue>,
        finish: SurfaceFinish,
        edges: SurfaceEdges<DirectionText, [FormulaText; 3]>,
        size: FormulaText,
    },
    Drill {
        base: Box<RawValue>,
        at: [FormulaText; 3],
        way: DirectionText,
        radius: FormulaText,
        depth: Option<FormulaText>,
    },
    Body(Box<RawValue>),
}
impl SolidText {
    pub(super) fn of(body: &SurfaceSolid, remaining: usize) -> Written<Self> {
        let sub = |s: &SurfaceSolid| -> Written<_> {
            let next = remaining.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
            to_raw_value(&Self::of(s, next)?).map_err(|e| NotPortable::Text(e.to_string()))
        };
        Ok(match body {
            SurfaceSolid::Body(own) => {
                let next = remaining.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
                let text = wave2e::BodyRecipe::of(own, None, next)?;
                Self::Body(to_raw_value(&text).map_err(|e| NotPortable::Text(e.to_string()))?)
            }
            SurfaceSolid::Curved(c) => Self::Curved(Box::new(CurvedText::of(c, remaining)?)),
            SurfaceSolid::Stock(o) => Self::Stock(Box::new(OperandText::of(o, MAX_TOOL_DEPTH)?)),
            SurfaceSolid::Split {
                base,
                plane,
                positive,
            } => Self::Split {
                base: sub(base)?,
                plane: Box::new(PlaneText::of(plane)?),
                positive: *positive,
            },
            SurfaceSolid::ExtrudeTo {
                section,
                target,
                into,
            } => Self::ExtrudeTo {
                section: Box::new(Section::of(section)?),
                target: sub(target)?,
                into: FormulaText::of(into)?,
            },
            SurfaceSolid::Sweep {
                section,
                path,
                upright,
                stops,
            } => Self::Sweep {
                section: Box::new(Section::of(section)?),
                path: each(path, |s| s.try_map(point_text))?,
                upright: DirectionText::of(upright)?,
                stops: each(stops, |s| pair(s.each_ref(), FormulaText::of))?,
            },
            SurfaceSolid::OpenShell { base, normal, wall } => Self::OpenShell {
                base: sub(base)?,
                normal: DirectionText::of(normal)?,
                wall: FormulaText::of(wall)?,
            },
            SurfaceSolid::Drawn(own) => Self::Drawn(Box::new(DrawnSolidText::of(own, sub)?)),
            SurfaceSolid::Blend {
                base,
                tool,
                normal,
                radius,
                cell,
            } => Self::Blend {
                base: sub(base)?,
                tool: sub(tool)?,
                normal: DirectionText::of(normal)?,
                radius: FormulaText::of(radius)?,
                cell: FormulaText::of(cell)?,
            },
            SurfaceSolid::Moved { base, by } => Self::Moved {
                base: sub(base)?,
                by: TransformText::of(by)?,
            },
            SurfaceSolid::Worm {
                member,
                teeth,
                module,
                backlash,
                diameter,
                length,
                thickness,
            } => Self::Worm {
                member: *member,
                teeth: FormulaText::of(teeth)?,
                module: FormulaText::of(module)?,
                backlash: FormulaText::of(backlash)?,
                diameter: FormulaText::of(diameter)?,
                length: FormulaText::of(length)?,
                thickness: FormulaText::of(thickness)?,
            },
            SurfaceSolid::Gear { train, member } => Self::Gear {
                train: TrainText::of(train)?,
                member: *member,
            },
            SurfaceSolid::Bar { from, to, radius } => Self::Bar {
                from: point_text(from)?,
                to: point_text(to)?,
                radius: FormulaText::of(radius)?,
            },
            SurfaceSolid::ShapedExtrude {
                section,
                height,
                twist,
                taper,
            } => Self::ShapedExtrude {
                section: Section::of(section)?,
                height: FormulaText::of(height)?,
                twist: FormulaText::of(twist)?,
                taper: FormulaText::of(taper)?,
            },
            SurfaceSolid::Surface { surface, wall } => Self::Surface {
                surface: match surface {
                    PlannedSurface::Loft { sections, ends } => Surface::Loft {
                        sections: each(sections, Section::of)?,
                        ends: pair(ends.each_ref(), End::of)?,
                    },
                    PlannedSurface::Rings(rows) => {
                        Surface::Rings(each(rows, |r| each(r, point_text))?)
                    }
                },
                wall: wall
                    .as_ref()
                    .map(|(w, s)| -> Written<_> { Ok((FormulaText::of(w)?, *s)) })
                    .transpose()?,
            },
            SurfaceSolid::Boolean { base, op, tool } => Self::Boolean {
                base: sub(base)?,
                op: (*op).into(),
                tool: sub(tool)?,
            },
            SurfaceSolid::Pattern { base, seed, layout } => Self::Pattern {
                base: sub(base)?,
                seed: sub(seed)?,
                layout: Box::new(LayoutText::of(layout)?),
            },
            SurfaceSolid::Finish {
                base,
                finish,
                edges,
                size,
            } => Self::Finish {
                base: sub(base)?,
                finish: *finish,
                edges: match edges {
                    SurfaceEdges::Flat => SurfaceEdges::Flat,
                    SurfaceEdges::Facing(d) => SurfaceEdges::Facing(DirectionText::of(d)?),
                    SurfaceEdges::At(p) => SurfaceEdges::At(point_text(p)?),
                },
                size: FormulaText::of(size)?,
            },
            SurfaceSolid::Drill {
                base,
                at,
                way,
                radius,
                depth,
            } => Self::Drill {
                base: sub(base)?,
                at: point_text(at)?,
                way: DirectionText::of(way)?,
                radius: FormulaText::of(radius)?,
                depth: depth.as_ref().map(FormulaText::of).transpose()?,
            },
        })
    }
    pub(super) fn solid(self, remaining: usize) -> Read<SurfaceSolid> {
        let sub = |raw: Box<RawValue>| -> Read<_> {
            let next = remaining
                .checked_sub(1)
                .ok_or(ModelReadError::ToolNesting)?;
            let s: Self =
                serde_json::from_str(raw.get()).map_err(|e| ModelReadError::Text(e.to_string()))?;
            Ok(Box::new(s.solid(next)?))
        };
        Ok(match self {
            Self::Body(raw) => {
                let next = remaining
                    .checked_sub(1)
                    .ok_or(ModelReadError::ToolNesting)?;
                let own: wave2e::BodyRecipe = serde_json::from_str(raw.get())
                    .map_err(|e| ModelReadError::Text(e.to_string()))?;
                SurfaceSolid::Body(Box::new(own.decode(None, next)?))
            }
            Self::Curved(c) => SurfaceSolid::Curved(Box::new(c.solid(remaining)?)),
            Self::Stock(o) => SurfaceSolid::Stock(Box::new(o.operand(MAX_TOOL_DEPTH)?)),
            Self::Split {
                base,
                plane,
                positive,
            } => SurfaceSolid::Split {
                base: sub(base)?,
                plane: plane.plane(None)?,
                positive,
            },
            Self::ExtrudeTo {
                section,
                target,
                into,
            } => SurfaceSolid::ExtrudeTo {
                section: Box::new(section.section()?),
                target: sub(target)?,
                into: into.formula()?,
            },
            Self::Sweep {
                section,
                path,
                upright,
                stops,
            } => SurfaceSolid::Sweep {
                section: Box::new(section.section()?),
                path: each(path, |s| s.try_map(|p| point(p.clone())))?,
                upright: upright.direction()?,
                stops: each(stops, |s| pair(s, |a| a.formula()))?,
            },
            Self::OpenShell { base, normal, wall } => SurfaceSolid::OpenShell {
                base: sub(base)?,
                normal: normal.direction()?,
                wall: wall.formula()?,
            },
            Self::Drawn(own) => SurfaceSolid::Drawn(Box::new(own.solid(sub)?)),
            Self::Blend {
                base,
                tool,
                normal,
                radius,
                cell,
            } => SurfaceSolid::Blend {
                base: sub(base)?,
                tool: sub(tool)?,
                normal: normal.direction()?,
                radius: radius.formula()?,
                cell: cell.formula()?,
            },
            Self::Moved { base, by } => SurfaceSolid::Moved {
                base: sub(base)?,
                by: by.motion()?,
            },
            Self::Worm {
                member,
                teeth,
                module,
                backlash,
                diameter,
                length,
                thickness,
            } => SurfaceSolid::Worm {
                member,
                teeth: teeth.formula()?,
                module: module.formula()?,
                backlash: backlash.formula()?,
                diameter: diameter.formula()?,
                length: length.formula()?,
                thickness: thickness.formula()?,
            },
            Self::Gear { train, member } => SurfaceSolid::Gear {
                train: train.train()?,
                member,
            },
            Self::Bar { from, to, radius } => SurfaceSolid::Bar {
                from: point(from)?,
                to: point(to)?,
                radius: radius.formula()?,
            },
            Self::ShapedExtrude {
                section,
                height,
                twist,
                taper,
            } => SurfaceSolid::ShapedExtrude {
                section: section.section()?,
                height: height.formula()?,
                twist: twist.formula()?,
                taper: taper.formula()?,
            },
            Self::Surface { surface, wall } => SurfaceSolid::Surface {
                surface: match surface {
                    Surface::Loft { sections, ends } => PlannedSurface::Loft {
                        sections: each(sections, Section::section)?,
                        ends: Box::new(pair(ends, End::end)?),
                    },
                    Surface::Rings(rows) => PlannedSurface::Rings(each(rows, |r| each(r, point))?),
                },
                wall: wall
                    .map(|(w, s)| -> Read<_> { Ok((w.formula()?, s)) })
                    .transpose()?,
            },
            Self::Boolean { base, op, tool } => SurfaceSolid::Boolean {
                base: sub(base)?,
                op: op.into(),
                tool: sub(tool)?,
            },
            Self::Pattern { base, seed, layout } => SurfaceSolid::Pattern {
                base: sub(base)?,
                seed: sub(seed)?,
                layout: Box::new(layout.layout()?),
            },
            Self::Finish {
                base,
                finish,
                edges,
                size,
            } => SurfaceSolid::Finish {
                base: sub(base)?,
                finish,
                edges: match edges {
                    SurfaceEdges::Flat => SurfaceEdges::Flat,
                    SurfaceEdges::Facing(d) => SurfaceEdges::Facing(d.direction()?),
                    SurfaceEdges::At(p) => SurfaceEdges::At(point(p)?),
                },
                size: size.formula()?,
            },
            Self::Drill {
                base,
                at,
                way,
                radius,
                depth,
            } => SurfaceSolid::Drill {
                base: sub(base)?,
                at: point(at)?,
                way: way.direction()?,
                radius: radius.formula()?,
                depth: depth.as_ref().map(FormulaText::formula).transpose()?,
            },
        })
    }
}
