//! Checks of finished assemblies in JSON

use feruscad_files::parametric::{
    AssemblyCheck, BoxAxis, DriverInstall, Engagement, FitClass, Formula, GripRunOut, HeldFit,
    Insertion, MeshMeasure, NozzleTest, PlannedDriver, PlannedGrip, PlannedGripPattern,
    PlannedHandle, PlannedInstall, PlannedMesh, PlannedNozzle, PlannedPrintedFace,
    PlannedProcedure, PlannedScrew, PlayLimit, ProcedureStep, ScrewHold, ScrewKind, ScrewRules,
    ScrewSize, ScrewThread, ScrewTool, SolidCompare, SolidMeasure, SolidTerm, WallMeasure,
    WallTarget,
};

use super::gears::GearText;
use super::motion::{MotionText, TravelText};
use super::shapes::{point, point_text};
use super::*;

/// Writes the cases of an enum without any data as words, with the way back
macro_rules! words {
    ($($word:ident for $own:ident { $($case:ident),* $(,)? })*) => {$(
        #[derive(Clone, Copy, Debug, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub(super) enum $word { $($case),* }

        impl From<$own> for $word {
            fn from(own: $own) -> Self {
                match own { $($own::$case => Self::$case),* }
            }
        }

        impl From<$word> for $own {
            fn from(own: $word) -> Self {
                match own { $($word::$case => Self::$case),* }
            }
        }
    )*};
}

words! {
    BoxAxisWord for BoxAxis { X, Y, Z }
    MeshWord for MeshMeasure { Gap, Contact }
    FaceWord for PlannedPrintedFace { Up, Upright }
    KindWord for ScrewKind { SocketHeadCap, ButtonHead, Countersunk, HexBolt }
    SizeWord for ScrewSize { M2, M2_5, M3, M4, M5, M6, M8, M10 }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum WallMeasureText {
    Closest,
    Along(DirectionText),
    Around(DirectionText),
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TargetText {
    Whole,
    Body([FormulaText; 3]),
    Piece(usize),
    Pin(usize),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum AssemblyText {
    Press {
        between: [Name; 2],
        overlap: FormulaText,
        within: FormulaText,
    },
    Seats {
        between: [Name; 2],
    },
    LineToLine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        measure: Option<WallMeasureText>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        targets: Option<Box<[TargetText; 2]>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allowance: Option<FormulaText>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        joint_gaps: Vec<(FitClass, bool, FormulaText)>,
        between: [Name; 2],
        within: FormulaText,
    },
    Play {
        moving: Vec<Name>,
        obstacles: Vec<Name>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pressed: Vec<[Name; 2]>,
        way: TravelText,
        limit: PlayText,
    },
    Joined {
        motion: Box<MotionText>,
        pressed: Vec<[Name; 2]>,
    },
    Procedure {
        base: Vec<Name>,
        steps: Vec<ProcedureStepText>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removal: Option<Vec<Name>>,
    },
    Fastener(Box<InstallText>),
    ClearanceAll {
        members: Vec<Name>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tools: Vec<BodyText>,
        least: FormulaText,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        touching: Vec<[Name; 2]>,
    },
    MassAtMost {
        part: Name,
        limit: FormulaText,
        density: FormulaText,
    },
    Solids(Vec<CompareText>),
    Mesh {
        gears: Box<[GearText; 2]>,
        measure: MeshWord,
        limit: LimitWord,
        size: FormulaText,
    },
    MeshClearance {
        between: [Name; 2],
        gears: Box<[GearText; 2]>,
        within: FormulaText,
    },
    Nozzle {
        line: FormulaText,
        layer: FormulaText,
        test: NozzleText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum PlayText {
    AtMost(FormulaText),
    AtLeast(FormulaText),
    Locked(FormulaText),
    Free,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InstallText {
    kind: KindWord,
    size: SizeWord,
    length: FormulaText,
    thread: ThreadText,
    at: [FormulaText; 3],
    into: DirectionText,
    stack: Vec<Name>,
    #[serde(skip_serializing_if = "Option::is_none")]
    around: Option<Vec<Name>>,
    hold: HoldText,
    #[serde(default, skip_serializing_if = "RulesText::is_usual")]
    rules: RulesText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum ThreadText {
    Usual,
    Whole,
    Length(FormulaText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum HoldText {
    ThreadedPlastic,
    ThreadedMetal,
    ThreadedWood,
    Plastic,
    Metal,
    Wood,
    Anchor {
        hole: FormulaText,
        depth: FormulaText,
    },
    Insert {
        grip: FormulaText,
    },
    Nut {
        grip: FormulaText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum ToolText {
    HexKey,
    Socket,
    Round(FormulaText),
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread: Option<FormulaText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wall: Option<FormulaText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tip_room: Option<FormulaText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool: Option<ToolText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    access: Option<FormulaText>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    may_stand_out: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CompareText {
    left: MeasureText,
    limit: LimitWord,
    right: MeasureText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum MeasureText {
    Size(FormulaText),
    Volume(TermText),
    Low(TermText, BoxAxisWord),
    High(TermText, BoxAxisWord),
    Sum(Box<[Self; 2]>),
    Difference(Box<[Self; 2]>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum TermText {
    Part(Name),
    Tool(Box<BodyText>),
    Common(Box<[Self; 2]>),
    Moved(Box<Self>, TransformText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum NozzleText {
    Drawing(SketchText),
    Relief { depth: FormulaText, face: FaceWord },
    Grip(Box<GripText>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GripText {
    blank: BodyText,
    at: [FormulaText; 3],
    up: DirectionText,
    pattern: PatternText,
    pitch: FormulaText,
    depth: FormulaText,
    length: FormulaText,
    low: RunOutText,
    high: RunOutText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum PatternText {
    Straight,
    Diagonal(FormulaText),
    Diamond(FormulaText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RunOutText {
    Over(FormulaText),
    Open,
}

fn names(all: &[Key]) -> Vec<Name> {
    all.iter().map(Name::from).collect()
}

fn keys(all: Vec<Name>) -> Vec<Key> {
    all.into_iter().map(|own| own.0).collect()
}

fn names_of_pairs(all: &[[Key; 2]]) -> Vec<[Name; 2]> {
    let names = all.iter().map(|own| own.each_ref().map(Name::from));
    names.collect()
}

fn pairs_of_keys(all: Vec<[Name; 2]>) -> Vec<[Key; 2]> {
    all.into_iter().map(|own| own.map(|own| own.0)).collect()
}

fn some(own: &Option<Formula>) -> Written<Option<FormulaText>> {
    Ok(own.as_ref().map(FormulaText::of).transpose()?)
}

fn read(own: Option<FormulaText>) -> Read<Option<Formula>> {
    Ok(own.map(|own| own.formula()).transpose()?)
}

fn tool_text(body: &PlannedBody) -> Written<BodyText> {
    BodyText::of(body, None, &mut BTreeMap::new(), MAX_TOOL_DEPTH)
}

fn tool(own: BodyText) -> Read<PlannedBody> {
    own.body(None, &BTreeMap::new(), MAX_TOOL_DEPTH)
}

fn mesh_text(mesh: &PlannedMesh) -> Written<Box<[GearText; 2]>> {
    let gears = mesh
        .gears()
        .map(GearText::of)
        .collect::<Written<Vec<_>>>()?;
    let gears: Result<[GearText; 2], _> = gears.try_into();
    gears
        .map(Box::new)
        .map_err(|_| NotPortable::Text("a mesh has two gears".into()))
}

fn mesh(gears: [GearText; 2]) -> Read<PlannedMesh> {
    let mesh = PlannedMesh::new(pair(gears, GearText::gear)?);
    mesh.ok_or_else(|| {
        ModelReadError::Text(
            "a mesh has two gears on the xy plane, and none of them is of a planetary train".into(),
        )
    })
}

impl AssemblyText {
    pub(super) fn of(check: &AssemblyCheck) -> Written<Self> {
        Ok(match check {
            AssemblyCheck::Held { between, fit } => {
                let between = between.each_ref().map(Name::from);
                match fit {
                    HeldFit::Press { overlap, within } => Self::Press {
                        between,
                        overlap: FormulaText::of(overlap)?,
                        within: FormulaText::of(within)?,
                    },
                    HeldFit::Seat => Self::Seats { between },
                    HeldFit::LineToLine {
                        within,
                        measure,
                        targets,
                        allowance,
                        joint_gaps,
                    } => Self::LineToLine {
                        joint_gaps: joint_gaps
                            .iter()
                            .map(|(fit, up, gap)| Ok((*fit, *up, FormulaText::of(gap)?)))
                            .collect::<Written<_>>()?,
                        allowance: some(allowance)?,
                        measure: match measure {
                            WallMeasure::Closest => None,
                            WallMeasure::Along(d) => {
                                Some(WallMeasureText::Along(DirectionText::of(d)?))
                            }
                            WallMeasure::Around(d) => {
                                Some(WallMeasureText::Around(DirectionText::of(d)?))
                            }
                        },
                        targets: if targets == &[WallTarget::Whole, WallTarget::Whole] {
                            None
                        } else {
                            Some(Box::new(pair(targets.each_ref(), |t| -> Written<_> {
                                Ok(match t {
                                    WallTarget::Whole => TargetText::Whole,
                                    WallTarget::Body(p) => TargetText::Body(point_text(p)?),
                                    WallTarget::Piece(n) => TargetText::Piece(*n),
                                    WallTarget::Pin(n) => TargetText::Pin(*n),
                                })
                            })?))
                        },
                        between,
                        within: FormulaText::of(within)?,
                    },
                }
            }
            AssemblyCheck::Play {
                moving,
                obstacles,
                pressed,
                way,
                limit,
            } => Self::Play {
                moving: names(moving),
                obstacles: names(obstacles),
                pressed: names_of_pairs(pressed),
                way: TravelText::of(way)?,
                limit: match limit {
                    PlayLimit::AtMost(own) => PlayText::AtMost(FormulaText::of(own)?),
                    PlayLimit::AtLeast(own) => PlayText::AtLeast(FormulaText::of(own)?),
                    PlayLimit::Locked(own) => PlayText::Locked(FormulaText::of(own)?),
                    PlayLimit::Free => PlayText::Free,
                },
            },
            AssemblyCheck::Joined { motion, pressed } => Self::Joined {
                motion: Box::new(MotionText::of(motion)?),
                pressed: names_of_pairs(pressed),
            },
            AssemblyCheck::Procedure(own) => Self::Procedure {
                base: own.base.iter().map(Name::from).collect(),
                steps: each(&own.steps, ProcedureStepText::of)?,
                removal: own
                    .removal
                    .as_ref()
                    .map(|names| names.iter().map(Name::from).collect()),
            },
            AssemblyCheck::Fastener(own) => Self::Fastener(Box::new(InstallText::of(own)?)),
            AssemblyCheck::ClearanceAll {
                members,
                tools,
                least,
                touching,
            } => Self::ClearanceAll {
                members: names(members),
                tools: each(tools, tool_text)?,
                least: FormulaText::of(least)?,
                touching: names_of_pairs(touching),
            },
            AssemblyCheck::MassAtMost {
                part,
                limit,
                density,
            } => Self::MassAtMost {
                part: part.into(),
                limit: FormulaText::of(limit)?,
                density: FormulaText::of(density)?,
            },
            AssemblyCheck::Solids(all) => Self::Solids(each(all, CompareText::of)?),
            AssemblyCheck::Mesh {
                mesh,
                measure,
                limit,
                size,
            } => Self::Mesh {
                gears: mesh_text(mesh)?,
                measure: (*measure).into(),
                limit: (*limit).into(),
                size: FormulaText::of(size)?,
            },
            AssemblyCheck::MeshClearance {
                between,
                mesh,
                within,
            } => Self::MeshClearance {
                between: between.each_ref().map(Name::from),
                gears: mesh_text(mesh)?,
                within: FormulaText::of(within)?,
            },
            AssemblyCheck::Nozzle { nozzle, test } => Self::Nozzle {
                line: FormulaText::of(&nozzle.line)?,
                layer: FormulaText::of(&nozzle.layer)?,
                test: NozzleText::of(test)?,
            },
        })
    }

    pub(super) fn check(self) -> Read<AssemblyCheck> {
        Ok(match self {
            Self::Press {
                between,
                overlap,
                within,
            } => AssemblyCheck::Held {
                between: between.map(|own| own.0),
                fit: HeldFit::Press {
                    overlap: overlap.formula()?,
                    within: within.formula()?,
                },
            },
            Self::Seats { between } => AssemblyCheck::Held {
                between: between.map(|own| own.0),
                fit: HeldFit::Seat,
            },
            Self::LineToLine {
                between,
                within,
                measure,
                targets,
                allowance,
                joint_gaps,
            } => AssemblyCheck::Held {
                between: between.map(|own| own.0),
                fit: HeldFit::LineToLine {
                    allowance: read(allowance)?,
                    joint_gaps: joint_gaps
                        .into_iter()
                        .map(|(fit, up, gap)| Ok((fit, up, gap.formula()?)))
                        .collect::<Read<_>>()?,
                    measure: match measure.unwrap_or(WallMeasureText::Closest) {
                        WallMeasureText::Closest => WallMeasure::Closest,
                        WallMeasureText::Around(d) => WallMeasure::Around(d.direction()?),
                        WallMeasureText::Along(d) => WallMeasure::Along(d.direction()?),
                    },
                    targets: match targets {
                        None => Default::default(),
                        Some(t) => pair(*t, |t| -> Read<_> {
                            Ok(match t {
                                TargetText::Whole => WallTarget::Whole,
                                TargetText::Body(p) => WallTarget::Body(Box::new(point(p)?)),
                                TargetText::Piece(n) => WallTarget::Piece(n),
                                TargetText::Pin(n) => WallTarget::Pin(n),
                            })
                        })?,
                    },
                    within: within.formula()?,
                },
            },
            Self::Play {
                moving,
                obstacles,
                pressed,
                way,
                limit,
            } => AssemblyCheck::Play {
                moving: keys(moving),
                obstacles: keys(obstacles),
                pressed: pairs_of_keys(pressed),
                way: way.travel()?,
                limit: match limit {
                    PlayText::AtMost(own) => PlayLimit::AtMost(own.formula()?),
                    PlayText::AtLeast(own) => PlayLimit::AtLeast(own.formula()?),
                    PlayText::Locked(own) => PlayLimit::Locked(own.formula()?),
                    PlayText::Free => PlayLimit::Free,
                },
            },
            Self::Joined { motion, pressed } => AssemblyCheck::Joined {
                motion: Box::new(motion.check()?),
                pressed: pairs_of_keys(pressed),
            },
            Self::Procedure {
                base,
                steps,
                removal,
            } => AssemblyCheck::Procedure(Box::new(PlannedProcedure {
                base: base.into_iter().map(|name| name.0).collect(),
                steps: each(steps, ProcedureStepText::step)?,
                removal: removal.map(|names| names.into_iter().map(|name| name.0).collect()),
            })),
            Self::Fastener(own) => AssemblyCheck::Fastener(Box::new(own.install()?)),
            Self::ClearanceAll {
                members,
                tools,
                least,
                touching,
            } => AssemblyCheck::ClearanceAll {
                members: keys(members),
                tools: each(tools, tool)?,
                least: least.formula()?,
                touching: pairs_of_keys(touching),
            },
            Self::MassAtMost {
                part,
                limit,
                density,
            } => AssemblyCheck::MassAtMost {
                part: part.0,
                limit: limit.formula()?,
                density: density.formula()?,
            },
            Self::Solids(all) => AssemblyCheck::Solids(each(all, CompareText::compare)?),
            Self::Mesh {
                gears,
                measure,
                limit,
                size,
            } => AssemblyCheck::Mesh {
                mesh: mesh(*gears)?,
                measure: measure.into(),
                limit: limit.into(),
                size: size.formula()?,
            },
            Self::MeshClearance {
                between,
                gears,
                within,
            } => AssemblyCheck::MeshClearance {
                between: between.map(|own| own.0),
                mesh: mesh(*gears)?,
                within: within.formula()?,
            },
            Self::Nozzle { line, layer, test } => AssemblyCheck::Nozzle {
                nozzle: PlannedNozzle {
                    line: line.formula()?,
                    layer: layer.formula()?,
                },
                test: test.test()?,
            },
        })
    }
}

impl InstallText {
    fn of(own: &PlannedInstall) -> Written<Self> {
        let PlannedInstall {
            screw:
                PlannedScrew {
                    kind,
                    size,
                    length,
                    thread,
                },
            at,
            into,
            stack,
            around,
            hold,
            rules,
        } = own;
        Ok(Self {
            kind: (*kind).into(),
            size: (*size).into(),
            length: FormulaText::of(length)?,
            thread: match thread {
                ScrewThread::Usual => ThreadText::Usual,
                ScrewThread::Whole => ThreadText::Whole,
                ScrewThread::Length(own) => ThreadText::Length(FormulaText::of(own)?),
            },
            at: point_text(at)?,
            into: DirectionText::of(into)?,
            stack: names(stack),
            around: Some(names(around)),
            hold: match hold {
                ScrewHold::Plastic => HoldText::Plastic,
                ScrewHold::Metal => HoldText::Metal,
                ScrewHold::Wood => HoldText::Wood,
                ScrewHold::Anchor { hole, depth } => HoldText::Anchor {
                    hole: FormulaText::of(hole)?,
                    depth: FormulaText::of(depth)?,
                },
                ScrewHold::Insert { grip } => HoldText::Insert {
                    grip: FormulaText::of(grip)?,
                },
                ScrewHold::Nut { grip } => HoldText::Nut {
                    grip: FormulaText::of(grip)?,
                },
            },
            rules: RulesText::of(rules)?,
        })
    }

    fn of_driver(install: &DriverInstall) -> Written<Self> {
        let mut text = Self::of(&install.standalone())?;
        text.around = None;
        match install.engagement {
            Engagement::Plastic => text.hold = HoldText::ThreadedPlastic,
            Engagement::Wood => text.hold = HoldText::ThreadedWood,
            Engagement::Metal => text.hold = HoldText::ThreadedMetal,
            Engagement::Clear(_) => {}
        }
        Ok(text)
    }

    fn install(mut self) -> Read<PlannedInstall> {
        let around = self.around.take().ok_or_else(|| {
            ModelReadError::Text("a standalone fastener requires an around list".into())
        })?;
        let DriverInstall {
            screw,
            at,
            into,
            stack,
            engagement,
            rules,
        } = self.driver()?;
        let Engagement::Clear(hold) = engagement else {
            return Err(ModelReadError::Text(
                "thread engagement requires a driven step".into(),
            ));
        };
        Ok(PlannedInstall {
            screw,
            at,
            into,
            stack,
            around: keys(around),
            hold,
            rules,
        })
    }

    fn driver(self) -> Read<DriverInstall> {
        if self.around.is_some() {
            return Err(ModelReadError::Text(
                "the order alone supplies obstacles".into(),
            ));
        }
        Ok(DriverInstall {
            screw: PlannedScrew {
                kind: self.kind.into(),
                size: self.size.into(),
                length: self.length.formula()?,
                thread: match self.thread {
                    ThreadText::Usual => ScrewThread::Usual,
                    ThreadText::Whole => ScrewThread::Whole,
                    ThreadText::Length(own) => ScrewThread::Length(own.formula()?),
                },
            },
            at: point(self.at)?,
            into: self.into.direction()?,
            stack: keys(self.stack),
            engagement: match self.hold {
                HoldText::ThreadedPlastic => Engagement::Plastic,
                HoldText::ThreadedWood => Engagement::Wood,
                HoldText::ThreadedMetal => Engagement::Metal,
                HoldText::Plastic => Engagement::Clear(ScrewHold::Plastic),
                HoldText::Metal => Engagement::Clear(ScrewHold::Metal),
                HoldText::Wood => Engagement::Clear(ScrewHold::Wood),
                HoldText::Anchor { hole, depth } => Engagement::Clear(ScrewHold::Anchor {
                    hole: hole.formula()?,
                    depth: depth.formula()?,
                }),
                HoldText::Insert { grip } => Engagement::Clear(ScrewHold::Insert {
                    grip: grip.formula()?,
                }),
                HoldText::Nut { grip } => Engagement::Clear(ScrewHold::Nut {
                    grip: grip.formula()?,
                }),
            },
            rules: self.rules.rules()?,
        })
    }
}

impl ToolText {
    fn of(own: &ScrewTool) -> Written<Self> {
        Ok(match own {
            ScrewTool::HexKey => Self::HexKey,
            ScrewTool::Socket => Self::Socket,
            ScrewTool::Round(own) => Self::Round(FormulaText::of(own)?),
        })
    }

    fn tool(self) -> Read<ScrewTool> {
        Ok(match self {
            Self::HexKey => ScrewTool::HexKey,
            Self::Socket => ScrewTool::Socket,
            Self::Round(own) => ScrewTool::Round(own.formula()?),
        })
    }
}

impl RulesText {
    fn is_usual(&self) -> bool {
        matches!(
            self,
            Self {
                thread: None,
                wall: None,
                tip_room: None,
                tool: None,
                access: None,
                may_stand_out: false,
            }
        )
    }

    fn of(own: &ScrewRules) -> Written<Self> {
        let ScrewRules {
            thread,
            wall,
            tip_room,
            tool,
            access,
            may_stand_out,
        } = own;
        Ok(Self {
            thread: some(thread)?,
            wall: some(wall)?,
            tip_room: some(tip_room)?,
            tool: tool.as_ref().map(ToolText::of).transpose()?,
            access: some(access)?,
            may_stand_out: *may_stand_out,
        })
    }

    fn rules(self) -> Read<ScrewRules> {
        Ok(ScrewRules {
            thread: read(self.thread)?,
            wall: read(self.wall)?,
            tip_room: read(self.tip_room)?,
            tool: self.tool.map(ToolText::tool).transpose()?,
            access: read(self.access)?,
            may_stand_out: self.may_stand_out,
        })
    }
}

impl CompareText {
    fn of(own: &SolidCompare) -> Written<Self> {
        Ok(Self {
            left: MeasureText::of(&own.left)?,
            limit: own.limit.into(),
            right: MeasureText::of(&own.right)?,
        })
    }

    fn compare(self) -> Read<SolidCompare> {
        Ok(SolidCompare {
            left: self.left.measure()?,
            limit: self.limit.into(),
            right: self.right.measure()?,
        })
    }
}

impl MeasureText {
    fn of(own: &SolidMeasure) -> Written<Self> {
        let both = |own: &[SolidMeasure; 2]| pair(own.each_ref(), Self::of).map(Box::new);
        Ok(match own {
            SolidMeasure::Size(own) => Self::Size(FormulaText::of(own)?),
            SolidMeasure::Volume(own) => Self::Volume(TermText::of(own)?),
            SolidMeasure::Low(own, axis) => Self::Low(TermText::of(own)?, (*axis).into()),
            SolidMeasure::High(own, axis) => Self::High(TermText::of(own)?, (*axis).into()),
            SolidMeasure::Sum(own) => Self::Sum(both(own)?),
            SolidMeasure::Difference(own) => Self::Difference(both(own)?),
        })
    }

    fn measure(self) -> Read<SolidMeasure> {
        let both = |own: Box<[Self; 2]>| pair(*own, Self::measure).map(Box::new);
        Ok(match self {
            Self::Size(own) => SolidMeasure::Size(own.formula()?),
            Self::Volume(own) => SolidMeasure::Volume(own.term()?),
            Self::Low(own, axis) => SolidMeasure::Low(own.term()?, axis.into()),
            Self::High(own, axis) => SolidMeasure::High(own.term()?, axis.into()),
            Self::Sum(own) => SolidMeasure::Sum(both(own)?),
            Self::Difference(own) => SolidMeasure::Difference(both(own)?),
        })
    }
}

impl TermText {
    fn of(own: &SolidTerm) -> Written<Self> {
        Ok(match own {
            SolidTerm::Part(own) => Self::Part(own.into()),
            SolidTerm::Tool(own) => Self::Tool(Box::new(tool_text(own)?)),
            SolidTerm::Common(own) => Self::Common(Box::new(pair(own.each_ref(), Self::of)?)),
            SolidTerm::Moved(own, by) => {
                Self::Moved(Box::new(Self::of(own)?), TransformText::of(by)?)
            }
        })
    }

    fn term(self) -> Read<SolidTerm> {
        Ok(match self {
            Self::Part(own) => SolidTerm::Part(own.0),
            Self::Tool(own) => SolidTerm::Tool(Box::new(tool(*own)?)),
            Self::Common(own) => SolidTerm::Common(Box::new(pair(*own, Self::term)?)),
            Self::Moved(own, by) => SolidTerm::Moved(Box::new(own.term()?), by.motion()?),
        })
    }
}

impl NozzleText {
    fn of(own: &NozzleTest) -> Written<Self> {
        Ok(match own {
            NozzleTest::Drawing(own) => Self::Drawing(SketchText::of(own)?),
            NozzleTest::Relief { depth, face } => Self::Relief {
                depth: FormulaText::of(depth)?,
                face: (*face).into(),
            },
            NozzleTest::Grip(own) => Self::Grip(Box::new(GripText::of(own)?)),
        })
    }

    fn test(self) -> Read<NozzleTest> {
        Ok(match self {
            Self::Drawing(own) => match own.sketch()? {
                (own, None) => NozzleTest::Drawing(own),
                (_, Some(_)) => {
                    return Err(ModelReadError::Text(
                        "a drawing for a nozzle has no offset".into(),
                    ));
                }
            },
            Self::Relief { depth, face } => NozzleTest::Relief {
                depth: depth.formula()?,
                face: face.into(),
            },
            Self::Grip(own) => NozzleTest::Grip(Box::new(own.grip()?)),
        })
    }
}

impl GripText {
    fn of(own: &PlannedGrip) -> Written<Self> {
        let PlannedGrip {
            blank,
            at,
            up,
            pattern,
            pitch,
            depth,
            length,
            low,
            high,
        } = own;
        let end = |own: &GripRunOut| -> Written<_> {
            Ok(match own {
                GripRunOut::Over(own) => RunOutText::Over(FormulaText::of(own)?),
                GripRunOut::Open => RunOutText::Open,
            })
        };
        Ok(Self {
            blank: tool_text(blank)?,
            at: point_text(at)?,
            up: DirectionText::of(up)?,
            pattern: match pattern {
                PlannedGripPattern::Straight => PatternText::Straight,
                PlannedGripPattern::Diagonal(own) => PatternText::Diagonal(FormulaText::of(own)?),
                PlannedGripPattern::Diamond(own) => PatternText::Diamond(FormulaText::of(own)?),
            },
            pitch: FormulaText::of(pitch)?,
            depth: FormulaText::of(depth)?,
            length: FormulaText::of(length)?,
            low: end(low)?,
            high: end(high)?,
        })
    }

    fn grip(self) -> Read<PlannedGrip> {
        let end = |own: RunOutText| -> Read<_> {
            Ok(match own {
                RunOutText::Over(own) => GripRunOut::Over(own.formula()?),
                RunOutText::Open => GripRunOut::Open,
            })
        };
        Ok(PlannedGrip {
            blank: tool(self.blank)?,
            at: point(self.at)?,
            up: self.up.direction()?,
            pattern: match self.pattern {
                PatternText::Straight => PlannedGripPattern::Straight,
                PatternText::Diagonal(own) => PlannedGripPattern::Diagonal(own.formula()?),
                PatternText::Diamond(own) => PlannedGripPattern::Diamond(own.formula()?),
            },
            pitch: self.pitch.formula()?,
            depth: self.depth.formula()?,
            length: self.length.formula()?,
            low: end(self.low)?,
            high: end(self.high)?,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProcedureStepText {
    part: Name,
    distance: FormulaText,
    insertion: InsertionText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum InsertionText {
    Slide(DirectionText),
    PressedSlide {
        way: DirectionText,
        pressed: Vec<Name>,
    },
    Driven {
        install: Box<InstallText>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        handle: Option<Box<HandleText>>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HandleText {
    shape: BodyText,
    turn: FormulaText,
}

impl ProcedureStepText {
    fn of(step: &ProcedureStep) -> Written<Self> {
        Ok(Self {
            part: (&step.part).into(),
            distance: FormulaText::of(&step.distance)?,
            insertion: match &step.insertion {
                Insertion::Slide { way, pressed } if pressed.is_empty() => {
                    InsertionText::Slide(DirectionText::of(way)?)
                }
                Insertion::Slide { way, pressed } => InsertionText::PressedSlide {
                    way: DirectionText::of(way)?,
                    pressed: names(pressed),
                },
                Insertion::Driven(driver) => InsertionText::Driven {
                    install: Box::new(InstallText::of_driver(&driver.install)?),
                    handle: match &driver.handle {
                        Some(h) => Some(Box::new(HandleText {
                            shape: tool_text(&h.shape)?,
                            turn: FormulaText::of(&h.turn)?,
                        })),
                        None => None,
                    },
                },
            },
        })
    }

    fn step(self) -> Read<ProcedureStep> {
        Ok(ProcedureStep {
            part: self.part.0,
            distance: self.distance.formula()?,
            insertion: match self.insertion {
                InsertionText::Slide(way) => Insertion::Slide {
                    way: way.direction()?,
                    pressed: Vec::new(),
                },
                InsertionText::PressedSlide { way, pressed } => Insertion::Slide {
                    way: way.direction()?,
                    pressed: keys(pressed),
                },
                InsertionText::Driven { install, handle } => {
                    Insertion::Driven(Box::new(PlannedDriver {
                        install: install.driver()?,
                        handle: match handle {
                            Some(h) => Some(PlannedHandle {
                                shape: tool(h.shape)?,
                                turn: h.turn.formula()?,
                            }),
                            None => None,
                        },
                    }))
                }
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use feruscad_files::parametric::CardinalAxis;

    #[test]
    fn only_a_standalone_fastener_supplies_its_own_obstacles() {
        let install = PlannedInstall {
            screw: PlannedScrew {
                kind: ScrewKind::SocketHeadCap,
                size: ScrewSize::M3,
                length: Formula::mm(12.),
                thread: ScrewThread::Usual,
            },
            at: std::array::from_fn(|_| Formula::mm(0.)),
            into: PlannedDirection::Cardinal(CardinalAxis::NegZ),
            stack: vec!["plate".parse().unwrap()],
            around: Vec::new(),
            hold: ScrewHold::Plastic,
            rules: ScrewRules::default(),
        };
        let mut json = serde_json::to_value(InstallText::of(&install).unwrap()).unwrap();
        let parse = |value| serde_json::from_value::<InstallText>(value).unwrap();
        assert_eq!(parse(json.clone()).install().unwrap(), install);
        assert_eq!(
            json.as_object_mut().unwrap().remove("around"),
            Some(serde_json::json!([]))
        );
        assert!(
            matches!(parse(json.clone()).install(), Err(ModelReadError::Text(why)) if why.contains("around"))
        );
        assert_eq!(parse(json.clone()).driver().unwrap().standalone(), install);
        let legacy = serde_json::json!({"driven": {"install": json, "threaded": true}});
        assert!(
            serde_json::from_value::<InsertionText>(legacy)
                .unwrap_err()
                .to_string()
                .contains("threaded")
        );
    }
}
