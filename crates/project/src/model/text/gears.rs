//! Gears and members of planetary trains, with every option of the teeth written out.

use feruscad_files::parametric::{
    PlannedGear, PlannedGearKind, PlannedLean, PlannedTooth, PlannedTrain, PlannedTrainMember,
};
use serde::{Deserialize, Serialize};

use super::super::words::{GivesWayWord, HandWord, ToothPlaneWord, UndercutWord};
use super::{FormulaText, ModelReadError, PlaneText, Read, Written};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GearText {
    on: PlaneText,
    thickness: FormulaText,
    tooth: ToothText,
    kind: KindText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ToothText {
    module: FormulaText,
    pressure_angle: FormulaText,
    backlash: FormulaText,
    clearance: FormulaText,
    tip_cut: FormulaText,
    lean: LeanText,
    measured: ToothPlaneWord,
    undercut: UndercutWord,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum LeanText {
    Straight,
    Helical { by: FormulaText, hand: HandWord },
    Herringbone { by: FormulaText, hand: HandWord },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum KindText {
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
#[serde(deny_unknown_fields)]
pub(super) struct TrainText {
    sun_teeth: FormulaText,
    planet_teeth: FormulaText,
    planets: FormulaText,
    sun_shift: FormulaText,
    planet_shift: FormulaText,
    gives_way: GivesWayWord,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum MemberText {
    Sun,
    Planet,
    Ring { rim: FormulaText },
}

impl GearText {
    pub(super) fn of(own: &PlannedGear) -> Written<Self> {
        let PlannedGear {
            on,
            thickness,
            tooth,
            kind,
        } = own;
        Ok(Self {
            on: PlaneText::of(on)?,
            thickness: FormulaText::of(thickness)?,
            tooth: ToothText::of(tooth)?,
            kind: KindText::of(kind)?,
        })
    }

    pub(super) fn gear(self) -> Read<PlannedGear> {
        Ok(PlannedGear {
            on: self.on.plane(None)?,
            thickness: self.thickness.formula()?,
            tooth: self.tooth.tooth()?,
            kind: self.kind.kind()?,
        })
    }
}

impl ToothText {
    pub(super) fn of(own: &PlannedTooth) -> Written<Self> {
        let PlannedTooth {
            module,
            pressure_angle,
            backlash,
            clearance,
            tip_cut,
            lean,
            measured,
            undercut,
        } = own;
        Ok(Self {
            module: FormulaText::of(module)?,
            pressure_angle: FormulaText::of(pressure_angle)?,
            backlash: FormulaText::of(backlash)?,
            clearance: FormulaText::of(clearance)?,
            tip_cut: FormulaText::of(tip_cut)?,
            lean: match lean {
                PlannedLean::Straight => LeanText::Straight,
                PlannedLean::Helical { by, hand } => LeanText::Helical {
                    by: FormulaText::of(by)?,
                    hand: (*hand).into(),
                },
                PlannedLean::Herringbone { by, hand } => LeanText::Herringbone {
                    by: FormulaText::of(by)?,
                    hand: (*hand).into(),
                },
            },
            measured: (*measured).into(),
            undercut: (*undercut).into(),
        })
    }

    pub(super) fn tooth(self) -> Read<PlannedTooth> {
        Ok(PlannedTooth {
            module: self.module.formula()?,
            pressure_angle: self.pressure_angle.formula()?,
            backlash: self.backlash.formula()?,
            clearance: self.clearance.formula()?,
            tip_cut: self.tip_cut.formula()?,
            lean: match self.lean {
                LeanText::Straight => PlannedLean::Straight,
                LeanText::Helical { by, hand } => PlannedLean::Helical {
                    by: by.formula()?,
                    hand: hand.into(),
                },
                LeanText::Herringbone { by, hand } => PlannedLean::Herringbone {
                    by: by.formula()?,
                    hand: hand.into(),
                },
            },
            measured: self.measured.into(),
            undercut: self.undercut.into(),
        })
    }
}

impl KindText {
    fn of(own: &PlannedGearKind) -> Written<Self> {
        Ok(match own {
            PlannedGearKind::External { teeth, shift } => Self::External {
                teeth: FormulaText::of(teeth)?,
                shift: FormulaText::of(shift)?,
            },
            PlannedGearKind::Internal { teeth, shift, rim } => Self::Internal {
                teeth: FormulaText::of(teeth)?,
                shift: FormulaText::of(shift)?,
                rim: FormulaText::of(rim)?,
            },
            PlannedGearKind::Planetary { train, member } => Self::Planetary {
                train: TrainText::of(train)?,
                member: match member {
                    PlannedTrainMember::Sun { .. } => MemberText::Sun,
                    PlannedTrainMember::Planet { .. } => MemberText::Planet,
                    PlannedTrainMember::Ring { rim } => MemberText::Ring {
                        rim: FormulaText::of(rim)?,
                    },
                },
                bore: match member {
                    PlannedTrainMember::Sun { bore } | PlannedTrainMember::Planet { bore } => {
                        bore.as_ref().map(FormulaText::of).transpose()?
                    }
                    PlannedTrainMember::Ring { .. } => None,
                },
            },
        })
    }

    fn kind(self) -> Read<PlannedGearKind> {
        Ok(match self {
            Self::External { teeth, shift } => PlannedGearKind::External {
                teeth: teeth.formula()?,
                shift: shift.formula()?,
            },
            Self::Internal { teeth, shift, rim } => PlannedGearKind::Internal {
                teeth: teeth.formula()?,
                shift: shift.formula()?,
                rim: rim.formula()?,
            },
            Self::Planetary {
                train,
                member,
                bore,
            } => {
                let bore = bore.map(|own| own.formula()).transpose()?;
                let member = match (member, bore) {
                    (MemberText::Sun, bore) => PlannedTrainMember::Sun { bore },
                    (MemberText::Planet, bore) => PlannedTrainMember::Planet { bore },
                    (MemberText::Ring { rim }, None) => PlannedTrainMember::Ring {
                        rim: rim.formula()?,
                    },
                    (MemberText::Ring { .. }, Some(_)) => {
                        return Err(ModelReadError::Text("a ring gear has no bore".into()));
                    }
                };
                PlannedGearKind::Planetary {
                    train: train.train()?,
                    member,
                }
            }
        })
    }
}

impl TrainText {
    pub(super) fn of(own: &PlannedTrain) -> Written<Self> {
        let PlannedTrain {
            sun_teeth,
            planet_teeth,
            planets,
            sun_shift,
            planet_shift,
            gives_way,
        } = own;
        Ok(Self {
            sun_teeth: FormulaText::of(sun_teeth)?,
            planet_teeth: FormulaText::of(planet_teeth)?,
            planets: FormulaText::of(planets)?,
            sun_shift: FormulaText::of(sun_shift)?,
            planet_shift: FormulaText::of(planet_shift)?,
            gives_way: (*gives_way).into(),
        })
    }

    pub(super) fn train(self) -> Read<PlannedTrain> {
        Ok(PlannedTrain {
            sun_teeth: self.sun_teeth.formula()?,
            planet_teeth: self.planet_teeth.formula()?,
            planets: self.planets.formula()?,
            sun_shift: self.sun_shift.formula()?,
            planet_shift: self.planet_shift.formula()?,
            gives_way: self.gives_way.into(),
        })
    }
}
