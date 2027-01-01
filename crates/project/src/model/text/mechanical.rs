//! Threads, springs and gears, and how a part is printed

use feruscad_files::parametric::{
    Manufacturing, PlannedFilament, PlannedGear, PlannedGearKind, PlannedLean, PlannedMechanical,
    PlannedPrintSettings, PlannedSupports, PlannedThreadProfile, PlannedTooth, PlannedTrain,
    PlannedTrainMember,
};

use super::*;
use crate::model::words::{GivesWayWord, HandWord, ToothPlaneWord, UndercutWord};

archived! {
    enum MechanicalText for PlannedMechanical {
        ThreadedRod {
            on: PlaneText,
            diameter: FormulaText,
            pitch: FormulaText,
            length: FormulaText,
            clearance: FormulaText,
            left_hand: bool,
            #[serde(default, skip_serializing_if = "Usual::is_usual")]
            profile: Usual<ThreadProfileText>,
        },
        ThreadCutter {
            on: PlaneText,
            diameter: FormulaText,
            pitch: FormulaText,
            length: FormulaText,
            clearance: FormulaText,
            left_hand: bool,
            #[serde(default, skip_serializing_if = "Usual::is_usual")]
            profile: Usual<ThreadProfileText>,
        },
        Spring {
            on: PlaneText,
            wire_diameter: FormulaText,
            coil_diameter: FormulaText,
            turns: FormulaText,
            pitch: FormulaText,
        },
        Gear(gear: Box<GearText>),
    }

    struct ThreadProfileText for PlannedThreadProfile {
        crest: FormulaText,
        root: FormulaText,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        depth: Option<FormulaText>,
        lead_in: bool,
    }

    struct GearText for PlannedGear {
        on: PlaneText,
        thickness: FormulaText,
        tooth: ToothText,
        kind: KindText,
    }

    struct ToothText for PlannedTooth {
        module: FormulaText,
        pressure_angle: FormulaText,
        backlash: FormulaText,
        clearance: FormulaText,
        tip_cut: FormulaText,
        lean: LeanText,
        measured: ToothPlaneWord,
        undercut: UndercutWord,
    }

    enum LeanText for PlannedLean {
        Straight,
        Helical { by: FormulaText, hand: HandWord },
        Herringbone { by: FormulaText, hand: HandWord },
    }

    struct TrainText for PlannedTrain {
        sun_teeth: FormulaText,
        planet_teeth: FormulaText,
        planets: FormulaText,
        sun_shift: FormulaText,
        planet_shift: FormulaText,
        gives_way: GivesWayWord,
    }

    struct PrintText for PlannedPrintSettings {
        #[serde(skip_serializing_if = "Option::is_none")]
        supports: Option<PlannedSupports>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pieces: Option<FormulaText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        brim: Option<FormulaText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        first_layer_relief: Option<FormulaText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        walls: Option<FormulaText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        infill: Option<FormulaText>,
    }

    struct ManufacturingText for Manufacturing {
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        filaments: BTreeMap<Name, PlannedFilament>,
        #[serde(skip_serializing_if = "Option::is_none")]
        least_width: Option<FormulaText>,
        auto_supports: bool,
        auto_brim: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        brim: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        plate: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        spot: Option<[FormulaText; 2]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        most_overhang: Option<FormulaText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        least_contact: Option<FormulaText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        most_reach: Option<FormulaText>,
        #[serde(skip_serializing_if = "Option::is_none")]
        body_gap: Option<FormulaText>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        auto_relief: bool,
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum KindText {
    External {
        teeth: FormulaText,
        shift: FormulaText,
    },
    Internal {
        teeth: FormulaText,
        shift: FormulaText,
        rim: FormulaText,
    },
    Planetary {
        train: TrainText,
        member: MemberText,
        /// The hole along the axis of a sun or a planet
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bore: Option<FormulaText>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum MemberText {
    Sun,
    Planet,
    Ring { rim: FormulaText },
}

impl Text for KindText {
    type Own = PlannedGearKind;

    fn of(own: &PlannedGearKind, room: Room) -> Written<Self> {
        Ok(match own {
            PlannedGearKind::External { teeth, shift } => Self::External {
                teeth: Text::of(teeth, room)?,
                shift: Text::of(shift, room)?,
            },
            PlannedGearKind::Internal { teeth, shift, rim } => Self::Internal {
                teeth: Text::of(teeth, room)?,
                shift: Text::of(shift, room)?,
                rim: Text::of(rim, room)?,
            },
            PlannedGearKind::Planetary { train, member } => {
                let (member, bore) = match member {
                    PlannedTrainMember::Sun { bore } => (MemberText::Sun, Text::of(bore, room)?),
                    PlannedTrainMember::Planet { bore } => {
                        (MemberText::Planet, Text::of(bore, room)?)
                    }
                    PlannedTrainMember::Ring { rim } => {
                        let rim = Text::of(rim, room)?;
                        (MemberText::Ring { rim }, None)
                    }
                };
                let train = Text::of(train, room)?;
                Self::Planetary {
                    train,
                    member,
                    bore,
                }
            }
        })
    }
    fn own(self, room: Room) -> Read<PlannedGearKind> {
        Ok(match self {
            Self::External { teeth, shift } => PlannedGearKind::External {
                teeth: teeth.own(room)?,
                shift: shift.own(room)?,
            },
            Self::Internal { teeth, shift, rim } => PlannedGearKind::Internal {
                teeth: teeth.own(room)?,
                shift: shift.own(room)?,
                rim: rim.own(room)?,
            },
            Self::Planetary {
                train,
                member,
                bore,
            } => {
                let member = match (member, bore.own(room)?) {
                    (MemberText::Sun, bore) => PlannedTrainMember::Sun { bore },
                    (MemberText::Planet, bore) => PlannedTrainMember::Planet { bore },
                    (MemberText::Ring { rim }, None) => PlannedTrainMember::Ring {
                        rim: rim.own(room)?,
                    },
                    (MemberText::Ring { .. }, Some(_)) => {
                        return Err(ModelReadError::Text("a ring gear has no bore".into()));
                    }
                };
                let train = train.own(room)?;
                PlannedGearKind::Planetary { train, member }
            }
        })
    }
}
