//! Requirements, and the checks of moving and finished assemblies

use feruscad_files::parametric::{
    AssemblyCheck, Check, Drive, DriverInstall, Engagement, FitClass, FormulaExpr, GripRunOut,
    HeldFit, Insertion, MotionCheck, MotionStock, MotionTest, NozzleTest, PlannedDriver,
    PlannedGrip, PlannedGripPattern, PlannedHandle, PlannedInsertStep, PlannedInstall, PlannedMesh,
    PlannedNozzle, PlannedProcedure, PlannedRequirement, PlannedScrew, PlannedTrainMesh, PlayLimit,
    ProcedureStep, ScrewHold, ScrewRules, ScrewThread, ScrewTool, SolidCompare, SolidMeasure,
    SolidTerm, Travel, WallMeasure, WallTarget,
};

use super::drawing::DrawingText;
use super::features::TransformText;
use super::mechanical::{GearText, ToothText, TrainText};
use super::*;
use crate::model::words::{
    BoxAxisWord, FaceWord, KindWord, LimitWord, MeasurementWord, MeshWord, PurposeWord, SizeWord,
};

/// A requirement in the archive, which is also what a verdict about it is bound to
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RequirementText {
    name: Name,
    purpose: PurposeWord,
    reason: String,
    check: CheckText,
}

/// A check as its author asked for it. The model has the same kind of check for all three forms of
/// a clearance, and its parameters know which one was meant
pub(super) enum Asked {
    Plain(Check),
    FitOf {
        between: [Key; 2],
        fit_gap: Key,
        pulled: Option<[Formula; 3]>,
    },
    KeepsClear {
        between: [Key; 2],
        travel: [Formula; 3],
        gap: Formula,
    },
}

impl RequirementText {
    pub(crate) fn of(own: &PlannedRequirement, p: &Parameters) -> Written<Self> {
        let asked = match own.check.clone() {
            Check::Clearance {
                between,
                gap,
                pulled,
                ..
            } if p.is_fit_of(&own.name) => {
                let FormulaExpr::Parameter(fit_gap) = gap.view() else {
                    let why = ModelReadError::Text("fit needs a printer gap".into());
                    return Err(NotPortable::NotBack(why.into()));
                };
                Asked::FitOf {
                    between,
                    fit_gap: fit_gap.clone(),
                    pulled,
                }
            }
            Check::Clearance {
                between,
                gap,
                pulled: Some(travel),
                ..
            } if p.is_keeps_clear(&own.name) => Asked::KeepsClear {
                between,
                travel,
                gap,
            },
            check => Asked::Plain(check),
        };
        Ok(Self {
            name: (&own.name).into(),
            purpose: own.purpose.into(),
            reason: own.reason.clone(),
            check: Text::of(&asked, Room::ALL)?,
        })
    }

    pub(super) fn requirement(self, p: &mut Parameters) -> Read<PlannedRequirement> {
        let name = self.name.0;
        let check = match self.check.own(Room::ALL)? {
            Asked::Plain(check) => check,
            Asked::FitOf {
                between,
                fit_gap,
                pulled,
            } => p.fit_of(name.clone(), between, fit_gap, pulled)?.check,
            Asked::KeepsClear {
                between,
                travel,
                gap,
            } => p.keeps_clear(name.clone(), between, travel, gap)?.check,
        };
        Ok(PlannedRequirement {
            name,
            purpose: self.purpose.into(),
            reason: self.reason,
            check,
        })
    }
}

archived! {
    enum CheckText for Asked {
        Motion(own: Box<MotionText>) = (Asked::Plain(Check::Motion(own))),
        FitOf { between: [Name; 2], fit_gap: Name, pulled: Option<[FormulaText; 3]> },
        KeepsClear { between: [Name; 2], travel: [FormulaText; 3], gap: FormulaText },
        Measured { part: Name, measurement: MeasurementWord, limit: LimitWord, size: FormulaText }
            = (Asked::Plain(Check::Measured { part, measurement, limit, size })),
        Formula { left: FormulaText, limit: LimitWord, right: FormulaText }
            = (Asked::Plain(Check::Formula { left, limit, right })),
        Diameter { part: Name, face: FaceText, limit: LimitWord, size: FormulaText }
            = (Asked::Plain(Check::Diameter { part, face, limit, size })),
        Distance { part: Name, between: [FaceText; 2], limit: LimitWord, size: FormulaText }
            = (Asked::Plain(Check::Distance { part, between, limit, size })),
        Clearance {
            between: [Name; 2],
            gap: FormulaText,
            within: FormulaText,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pulled: Option<[FormulaText; 3]>,
        } = (Asked::Plain(Check::Clearance { between, gap, within, pulled })),
        RestsOn { upper: Name, lower: Name, down: DirectionText, within: FormulaText }
            = (Asked::Plain(Check::RestsOn { upper, lower, down, within })),
        AssemblyOrder { base: Vec<Name>, steps: Vec<InsertStepText> }
            = (Asked::Plain(Check::AssemblyOrder { base, steps })),
        IndependentParts = (Asked::Plain(Check::IndependentParts)),
        Outside = (Asked::Plain(Check::Outside)),
    }

    struct InsertStepText for PlannedInsertStep {
        part: Name,
        approach: DirectionText,
        distance: FormulaText,
    }

    enum MotionText for MotionCheck {
        Sweep {
            drive: Drive,
            range: [FormulaText; 2],
            tracks: Vec<(StockText, Vec<(TravelText, FormulaText)>)>,
            touching: Vec<([Name; 2], FormulaText)>,
            test: TestText,
        },
        StopsAt {
            moving: Vec<Name>,
            obstacles: Vec<Name>,
            way: TravelText,
            limit: FormulaText,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            deeper_than: Option<FormulaText>,
        },
        GearGap {
            tooth: ToothText,
            train: TrainText,
            thickness: FormulaText,
            limit: LimitWord,
            size: FormulaText,
        } = (MotionCheck::GearGap { mesh, limit, size })
            where mesh = (PlannedTrainMesh { tooth, train, thickness }),
        Assembly(own: Box<AssemblyText>),
    }

    enum TravelText for Travel {
        Along(way: DirectionText),
        Around(at: [FormulaText; 3], way: DirectionText),
    }

    enum StockText for MotionStock {
        Placed(name: Name),
        Cylinder { name: Name, ends: Box<[[FormulaText; 3]; 2]>, radius: FormulaText },
    }

    enum TestText for MotionTest {
        KeepsClear(gap: FormulaText),
        StaysDown { held: Vec<Name>, ways: Vec<(String, DirectionText)>, climb: FormulaText },
    }

    enum AssemblyText for AssemblyCheck {
        Press { between: [Name; 2], overlap: FormulaText, within: FormulaText }
            = (AssemblyCheck::Held { between, fit: HeldFit::Press { overlap, within } }),
        Seats { between: [Name; 2] } = (AssemblyCheck::Held { between, fit: HeldFit::Seat }),
        LineToLine {
            #[serde(default, skip_serializing_if = "Usual::is_usual")]
            measure: Usual<WallMeasureText>,
            #[serde(default, skip_serializing_if = "Usual::is_usual")]
            targets: Usual<[TargetText; 2]>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            allowance: Option<FormulaText>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            joint_gaps: Vec<(FitClass, bool, FormulaText)>,
            between: [Name; 2],
            within: FormulaText,
        } = (AssemblyCheck::Held {
            between,
            fit: HeldFit::LineToLine { measure, targets, allowance, joint_gaps, within },
        }),
        Play {
            moving: Vec<Name>,
            obstacles: Vec<Name>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            pressed: Vec<[Name; 2]>,
            way: TravelText,
            limit: PlayText,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            deeper_than: Option<FormulaText>,
        },
        Joined { motion: Box<MotionText>, pressed: Vec<[Name; 2]> },
        Procedure {
            base: Vec<Name>,
            steps: Vec<ProcedureStepText>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            removal: Option<Vec<Name>>,
        } = (AssemblyCheck::Procedure(own)) where own = (PlannedProcedure { base, steps, removal }),
        Fastener(own: Box<InstallText>),
        ClearanceAll {
            members: Vec<Name>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            tools: Vec<BodyText>,
            least: FormulaText,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            touching: Vec<[Name; 2]>,
        },
        MassAtMost { part: Name, limit: FormulaText, density: FormulaText },
        Solids(all: Vec<CompareText>),
        Mesh { gears: MeshText, measure: MeshWord, limit: LimitWord, size: FormulaText }
            = (AssemblyCheck::Mesh { mesh: gears, measure, limit, size }),
        MeshClearance { between: [Name; 2], gears: MeshText, within: FormulaText }
            = (AssemblyCheck::MeshClearance { between, mesh: gears, within }),
        Nozzle { line: FormulaText, layer: FormulaText, test: NozzleText }
            = (AssemblyCheck::Nozzle { nozzle: PlannedNozzle { line, layer }, test }),
    }

    enum WallMeasureText for WallMeasure {
        Closest,
        Along(way: DirectionText),
        Around(way: DirectionText),
    }

    enum TargetText for WallTarget {
        Whole,
        Body(at: Box<[FormulaText; 3]>),
        Piece(n: usize),
        Pin(n: usize),
    }

    enum PlayText for PlayLimit {
        AtMost(play: FormulaText),
        AtLeast(play: FormulaText),
        Locked(play: FormulaText),
        Free,
    }

    struct CompareText for SolidCompare {
        left: MeasureText,
        limit: LimitWord,
        right: MeasureText,
    }

    enum MeasureText for SolidMeasure {
        Size(size: FormulaText),
        Volume(of: TermText),
        Low(of: TermText, axis: BoxAxisWord),
        High(of: TermText, axis: BoxAxisWord),
        Sum(both: Box<[Self; 2]>),
        Difference(both: Box<[Self; 2]>),
    }

    enum TermText for SolidTerm {
        Part(name: Name),
        Tool(body: Box<BodyText>),
        Common(both: Box<[Self; 2]>),
        Moved(own: Box<Self>, by: TransformText),
    }

    enum NozzleText for NozzleTest {
        Drawing(own: DrawingText),
        Relief { depth: FormulaText, face: FaceWord },
        Grip(own: Box<GripText>),
    }

    struct GripText for PlannedGrip {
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

    enum PatternText for PlannedGripPattern {
        Straight,
        Diagonal(angle: FormulaText),
        Diamond(angle: FormulaText),
    }

    enum RunOutText for GripRunOut {
        Over(length: FormulaText),
        Open,
    }

    struct ProcedureStepText for ProcedureStep {
        part: Name,
        distance: FormulaText,
        insertion: InsertionText,
    }

    enum ThreadText for ScrewThread {
        Usual,
        Whole,
        Length(length: FormulaText),
    }

    /// What holds a screw. Only a screw that is driven in a step can cut its own thread
    enum HoldText for Engagement {
        ThreadedPlastic = (Engagement::Plastic),
        ThreadedMetal = (Engagement::Metal),
        ThreadedWood = (Engagement::Wood),
        Plastic = (Engagement::Clear(ScrewHold::Plastic)),
        Metal = (Engagement::Clear(ScrewHold::Metal)),
        Wood = (Engagement::Clear(ScrewHold::Wood)),
        Anchor { hole: FormulaText, depth: FormulaText }
            = (Engagement::Clear(ScrewHold::Anchor { hole, depth })),
        Insert { grip: FormulaText } = (Engagement::Clear(ScrewHold::Insert { grip })),
        Nut { grip: FormulaText } = (Engagement::Clear(ScrewHold::Nut { grip })),
    }

    #[derive(Default, PartialEq)]
    struct RulesText for ScrewRules {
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

    #[derive(PartialEq)]
    enum ToolText for ScrewTool {
        HexKey,
        Socket,
        Round(diameter: FormulaText),
    }

    struct HandleText for PlannedHandle {
        shape: BodyText,
        turn: FormulaText,
    }
}

impl RulesText {
    fn is_usual(&self) -> bool {
        *self == Self::default()
    }
}

/// Two gears that turn each other
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct MeshText(Box<[GearText; 2]>);

impl Text for MeshText {
    type Own = PlannedMesh;

    fn of(own: &PlannedMesh, room: Room) -> Written<Self> {
        let gears = own.gears().map(|gear| Text::of(gear, room));
        let gears = gears.collect::<Written<Vec<_>>>()?.try_into();
        let gears = gears.map_err(|_| NotPortable::Text("a mesh has two gears".into()))?;
        Ok(Self(Box::new(gears)))
    }
    fn own(self, room: Room) -> Read<PlannedMesh> {
        PlannedMesh::new((*self.0).own(room)?).ok_or_else(|| {
            ModelReadError::Text(
                "a mesh has two gears on the xy plane, and none of them is of a planetary train"
                    .into(),
            )
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum InsertionText {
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

impl Text for InsertionText {
    type Own = Insertion;

    fn of(own: &Insertion, room: Room) -> Written<Self> {
        Ok(match own {
            Insertion::Slide { way, pressed } if pressed.is_empty() => {
                Self::Slide(Text::of(way, room)?)
            }
            Insertion::Slide { way, pressed } => Self::PressedSlide {
                way: Text::of(way, room)?,
                pressed: Text::of(pressed, room)?,
            },
            Insertion::Driven(own) => Self::Driven {
                install: Box::new(InstallText::of_driver(&own.install, None, room)?),
                handle: Option::<HandleText>::of(&own.handle, room)?.map(Box::new),
            },
        })
    }
    fn own(self, room: Room) -> Read<Insertion> {
        Ok(match self {
            Self::Slide(way) => Insertion::Slide {
                way: way.own(room)?,
                pressed: Vec::new(),
            },
            Self::PressedSlide { way, pressed } => Insertion::Slide {
                way: way.own(room)?,
                pressed: pressed.own(room)?,
            },
            Self::Driven { install, handle } => Insertion::Driven(Box::new(PlannedDriver {
                install: install.driver(room)?,
                handle: handle.map(|own| (*own).own(room)).transpose()?,
            })),
        })
    }
}

/// A screw and the parts that it holds together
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
    /// What can be in the way. For a screw that is driven in a step, the order alone tells that
    #[serde(skip_serializing_if = "Option::is_none")]
    around: Option<Vec<Name>>,
    hold: HoldText,
    #[serde(default, skip_serializing_if = "RulesText::is_usual")]
    rules: RulesText,
}

impl InstallText {
    fn of_driver(own: &DriverInstall, around: Option<&[Key]>, room: Room) -> Written<Self> {
        let PlannedScrew {
            kind,
            size,
            length,
            thread,
        } = &own.screw;
        Ok(Self {
            kind: (*kind).into(),
            size: (*size).into(),
            length: Text::of(length, room)?,
            thread: Text::of(thread, room)?,
            at: Text::of(&own.at, room)?,
            into: Text::of(&own.into, room)?,
            stack: Text::of(&own.stack, room)?,
            around: around.map(|all| each(all, room)).transpose()?,
            hold: Text::of(&own.engagement, room)?,
            rules: Text::of(&own.rules, room)?,
        })
    }

    fn driver(self, room: Room) -> Read<DriverInstall> {
        if self.around.is_some() {
            return Err(ModelReadError::Text(
                "the order alone supplies obstacles".into(),
            ));
        }
        Ok(DriverInstall {
            screw: PlannedScrew {
                kind: self.kind.into(),
                size: self.size.into(),
                length: self.length.own(room)?,
                thread: self.thread.own(room)?,
            },
            at: self.at.own(room)?,
            into: self.into.own(room)?,
            stack: self.stack.own(room)?,
            engagement: self.hold.own(room)?,
            rules: self.rules.own(room)?,
        })
    }
}

/// A screw on its own, which needs what is around it and no step that drives it
impl Text for InstallText {
    type Own = PlannedInstall;

    fn of(own: &PlannedInstall, room: Room) -> Written<Self> {
        let PlannedInstall {
            screw,
            at,
            into,
            stack,
            around,
            hold,
            rules,
        } = own.clone();
        let own = DriverInstall {
            screw,
            at,
            into,
            stack,
            engagement: Engagement::Clear(hold),
            rules,
        };
        Self::of_driver(&own, Some(&around), room)
    }
    fn own(mut self, room: Room) -> Read<PlannedInstall> {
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
        } = self.driver(room)?;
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
            around: around.own(room)?,
            hold,
            rules,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use feruscad_files::parametric::{CardinalAxis, ScrewKind, ScrewSize};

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
        let mut json =
            serde_json::to_value(<InstallText as Text>::of(&install, Room::ALL).unwrap()).unwrap();
        let parse = |value| serde_json::from_value::<InstallText>(value).unwrap();
        assert_eq!(parse(json.clone()).own(Room::ALL).unwrap(), install);
        assert_eq!(
            json.as_object_mut().unwrap().remove("around"),
            Some(serde_json::json!([]))
        );
        assert!(
            matches!(parse(json.clone()).own(Room::ALL), Err(ModelReadError::Text(why)) if why.contains("around"))
        );
        assert_eq!(
            parse(json.clone()).driver(Room::ALL).unwrap().standalone(),
            install
        );
        let legacy = serde_json::json!({"driven": {"install": json, "threaded": true}});
        assert!(
            serde_json::from_value::<InsertionText>(legacy)
                .unwrap_err()
                .to_string()
                .contains("threaded")
        );
    }
}
