//! Gears and members of planetary trains, with every option of the teeth written out.

use feruscad_files::parametric::{
    PlannedGear, PlannedGearKind, PlannedLean, PlannedTooth, PlannedTrain, PlannedTrainMember,
};
use serde::{Deserialize, Serialize};

use super::super::words::{GivesWayWord, HandWord, ToothPlaneWord, UndercutWord};
use super::{FormulaText, PlaneText, Read, Written};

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
struct ToothText {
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
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrainText {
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
    fn of(own: &PlannedTooth) -> Written<Self> {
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

    fn tooth(self) -> Read<PlannedTooth> {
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
                    PlannedTrainMember::Sun => MemberText::Sun,
                    PlannedTrainMember::Planet => MemberText::Planet,
                    PlannedTrainMember::Ring { rim } => MemberText::Ring {
                        rim: FormulaText::of(rim)?,
                    },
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
            Self::Planetary { train, member } => PlannedGearKind::Planetary {
                train: train.train()?,
                member: match member {
                    MemberText::Sun => PlannedTrainMember::Sun,
                    MemberText::Planet => PlannedTrainMember::Planet,
                    MemberText::Ring { rim } => PlannedTrainMember::Ring {
                        rim: rim.formula()?,
                    },
                },
            },
        })
    }
}

impl TrainText {
    fn of(own: &PlannedTrain) -> Written<Self> {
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

    fn train(self) -> Read<PlannedTrain> {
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
