//! Where parts are, and how they move with one another

use feruscad_files::parametric::{
    CouplingRule, NestedOccurrence, Occurrence, OccurrenceFace, OccurrencePath, OccurrenceTarget,
    PlannedCoupling, PlannedMate, PlannedMateRule, PlannedPlacement, Subassembly, SubassemblyError,
};
use feruscad_kernel::{Affine, Placement, v3};

use super::*;
use crate::model::words::LimitKindWord;

archived! {
    struct MateText for PlannedMate {
        name: Name,
        stays: OccurrenceFaceText,
        moves: OccurrenceFaceText,
        rule: MateRuleText,
    }

    struct OccurrenceFaceText for OccurrenceFace {
        of: Name,
        face: FaceText,
    }

    enum MateRuleText for PlannedMateRule {
        Coincident,
        Concentric,
        Distance(own: FormulaText),
        Angle(own: FormulaText),
    }

    struct DefinitionText for Subassembly {
        name: Name,
        occurrences: Vec<NestedText>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mates: Vec<MateText>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        couplings: Vec<CouplingText>,
    }

    struct CouplingText for PlannedCoupling {
        name: Name,
        rule: RuleText,
    }

    enum RuleText for CouplingRule {
        GearRatio { driver: WayText, driven: WayText, ratio: FormulaText, reversed: bool },
        RackAndPinion { pinion: WayText, rack: WayText, pitch_radius: FormulaText, reversed: bool },
        Screw { shaft: WayText, nut: WayText, lead: FormulaText, left_handed: bool },
        RigidGroup { members: Vec<WayText> },
        MotionLimit {
            occurrence: WayText,
            kind: LimitKindWord,
            min: FormulaText,
            max: FormulaText,
        },
    }
}

/// The way to an occurrence through the definitions around it
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct WayText(String);

impl Text for WayText {
    type Own = OccurrencePath;

    fn of(own: &OccurrencePath, _: Room) -> Written<Self> {
        Ok(Self(own.to_string()))
    }
    fn own(self, _: Room) -> Read<OccurrencePath> {
        Ok(self.0.parse().map_err(ModelError::from)?)
    }
}

/// Where the x, y and z directions go, and then the move
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
struct FixedText([Number; 12]);

impl FixedText {
    fn of(own: &Placement) -> Self {
        Self(own.numbers().map(Number))
    }

    fn placement(self, occurrence: &Key) -> Read<Placement> {
        let [xx, xy, xz, yx, yy, yz, zx, zy, zz, x, y, z] = self.0.map(|own| own.0);
        let map = Affine {
            x: v3(xx, xy, xz),
            y: v3(yx, yy, yz),
            z: v3(zx, zy, zz),
            origin: v3(x, y, z),
        };
        Placement::new(map).map_err(|why| ModelReadError::Place {
            occurrence: occurrence.clone(),
            why,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OccurrenceText {
    name: Name,
    part: Name,
    place: FixedText,
    is_held: bool,
}

impl Text for OccurrenceText {
    type Own = Occurrence;

    fn of(own: &Occurrence, _: Room) -> Written<Self> {
        Ok(Self {
            name: (&own.name).into(),
            part: (&own.part).into(),
            place: FixedText::of(&own.place),
            is_held: own.is_held,
        })
    }
    fn own(self, _: Room) -> Read<Occurrence> {
        Ok(Occurrence {
            place: self.place.placement(&self.name.0)?,
            name: self.name.0,
            part: self.part.0,
            is_held: self.is_held,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NestedText {
    name: Name,
    target: TargetText,
    place: PlacementText,
    is_held: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TargetText {
    Part(Name),
    Subassembly(Name),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum PlacementText {
    Static(FixedText),
    Driven {
        translation: [FormulaText; 3],
        #[serde(skip_serializing_if = "Option::is_none")]
        rotation: Option<(AxisWord, FormulaText)>,
    },
}

impl Text for NestedText {
    type Own = NestedOccurrence;

    fn of(own: &NestedOccurrence, room: Room) -> Written<Self> {
        let (target, is_held) = match &own.target {
            OccurrenceTarget::Part(key) => (TargetText::Part(key.into()), true),
            OccurrenceTarget::MovingPart(key) => (TargetText::Part(key.into()), false),
            OccurrenceTarget::Subassembly(key) => (TargetText::Subassembly(key.into()), true),
        };
        Ok(Self {
            name: (&own.name).into(),
            target,
            place: match &own.place {
                PlannedPlacement::Static(place) => PlacementText::Static(FixedText::of(place)),
                PlannedPlacement::Driven {
                    translation,
                    rotation,
                } => PlacementText::Driven {
                    translation: Text::of(translation, room)?,
                    rotation: Text::of(rotation, room)?,
                },
            },
            is_held,
        })
    }
    fn own(self, room: Room) -> Read<NestedOccurrence> {
        let name = self.name.0;
        let target = match (self.target, self.is_held) {
            (TargetText::Part(part), true) => OccurrenceTarget::Part(part.0),
            (TargetText::Part(part), false) => OccurrenceTarget::MovingPart(part.0),
            (TargetText::Subassembly(own), true) => OccurrenceTarget::Subassembly(own.0),
            (TargetText::Subassembly(_), false) => {
                return Err(ModelError::Assembly(SubassemblyError::Unmated(name)).into());
            }
        };
        let place = match self.place {
            PlacementText::Static(place) => PlannedPlacement::Static(place.placement(&name)?),
            PlacementText::Driven {
                translation,
                rotation,
            } => PlannedPlacement::Driven {
                translation: translation.own(room)?,
                rotation: rotation.own(room)?,
            },
        };
        Ok(NestedOccurrence {
            name,
            target,
            place,
        })
    }
}
