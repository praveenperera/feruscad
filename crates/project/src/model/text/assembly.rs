//! Optional assembly fields in model.json.

use super::{
    AxisWord, FormulaText, MateText, ModelError, Name, Number, Read, Written, each, read_placement,
    triple,
};
use feruscad_files::parametric::{
    CouplingRule, MotionLimitKind, NestedOccurrence, OccurrencePath, OccurrenceTarget,
    PlannedCoupling, PlannedPlacement, Subassembly, SubassemblyError,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DefinitionText {
    name: Name,
    occurrences: Vec<NestedText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mates: Vec<MateText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    couplings: Vec<CouplingText>,
}

impl DefinitionText {
    pub(super) fn of(def: &Subassembly) -> Written<Self> {
        Ok(Self {
            name: (&def.name).into(),
            occurrences: each(&def.occurrences, NestedText::of)?,
            mates: each(&def.mates, MateText::of)?,
            couplings: each(&def.couplings, CouplingText::of)?,
        })
    }
    pub(super) fn definition(self) -> Read<Subassembly> {
        Ok(Subassembly {
            name: self.name.0,
            occurrences: each(self.occurrences, NestedText::occurrence)?,
            mates: each(self.mates, MateText::mate)?,
            couplings: each(self.couplings, CouplingText::coupling)?,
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
    Static([Number; 12]),
    Driven {
        translation: [FormulaText; 3],
        #[serde(skip_serializing_if = "Option::is_none")]
        rotation: Option<(AxisWord, FormulaText)>,
    },
}

impl NestedText {
    pub(super) fn of(own: &NestedOccurrence) -> Written<Self> {
        let target = match &own.target {
            OccurrenceTarget::Part(key) | OccurrenceTarget::MovingPart(key) => {
                TargetText::Part(key.into())
            }
            OccurrenceTarget::Subassembly(key) => TargetText::Subassembly(key.into()),
        };
        let place = match &own.place {
            PlannedPlacement::Static(place) => PlacementText::Static(place.numbers().map(Number)),
            PlannedPlacement::Driven {
                translation,
                rotation,
            } => PlacementText::Driven {
                translation: triple(translation.each_ref(), FormulaText::of)?,
                rotation: match rotation {
                    Some((axis, angle)) => Some(((*axis).into(), FormulaText::of(angle)?)),
                    None => None,
                },
            },
        };
        Ok(Self {
            name: (&own.name).into(),
            target,
            place,
            is_held: !matches!(own.target, OccurrenceTarget::MovingPart(_)),
        })
    }
    pub(super) fn occurrence(self) -> Read<NestedOccurrence> {
        let target = match self.target {
            TargetText::Part(name) if !self.is_held => OccurrenceTarget::MovingPart(name.0),
            TargetText::Subassembly(_) if !self.is_held => {
                return Err(ModelError::Assembly(SubassemblyError::Unmated(self.name.0)).into());
            }
            TargetText::Part(name) => OccurrenceTarget::Part(name.0),
            TargetText::Subassembly(name) => OccurrenceTarget::Subassembly(name.0),
        };
        let place = match self.place {
            PlacementText::Static(values) => {
                PlannedPlacement::Static(read_placement(&self.name.0, values)?)
            }
            PlacementText::Driven {
                translation,
                rotation,
            } => PlannedPlacement::Driven {
                translation: triple(translation, |f| f.formula())?,
                rotation: match rotation {
                    Some((axis, angle)) => Some((axis.into(), angle.formula()?)),
                    None => None,
                },
            },
        };
        Ok(NestedOccurrence {
            name: self.name.0,
            target,
            place,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CouplingText {
    name: Name,
    rule: RuleText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum KindText {
    Linear,
    Angular,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RuleText {
    GearRatio {
        driver: String,
        driven: String,
        ratio: FormulaText,
        reversed: bool,
    },
    RackAndPinion {
        pinion: String,
        rack: String,
        pitch_radius: FormulaText,
        reversed: bool,
    },
    Screw {
        shaft: String,
        nut: String,
        lead: FormulaText,
        left_handed: bool,
    },
    RigidGroup {
        members: Vec<String>,
    },
    MotionLimit {
        occurrence: String,
        kind: KindText,
        min: FormulaText,
        max: FormulaText,
    },
}

fn path(text: String) -> Read<OccurrencePath> {
    Ok(text.parse::<OccurrencePath>().map_err(ModelError::from)?)
}

impl CouplingText {
    pub(super) fn of(own: &PlannedCoupling) -> Written<Self> {
        let rule = match &own.rule {
            CouplingRule::GearRatio {
                driver,
                driven,
                ratio,
                reversed,
            } => RuleText::GearRatio {
                driver: driver.to_string(),
                driven: driven.to_string(),
                ratio: FormulaText::of(ratio)?,
                reversed: *reversed,
            },
            CouplingRule::RackAndPinion {
                pinion,
                rack,
                pitch_radius,
                reversed,
            } => RuleText::RackAndPinion {
                pinion: pinion.to_string(),
                rack: rack.to_string(),
                pitch_radius: FormulaText::of(pitch_radius)?,
                reversed: *reversed,
            },
            CouplingRule::Screw {
                shaft,
                nut,
                lead,
                left_handed,
            } => RuleText::Screw {
                shaft: shaft.to_string(),
                nut: nut.to_string(),
                lead: FormulaText::of(lead)?,
                left_handed: *left_handed,
            },
            CouplingRule::RigidGroup { members } => RuleText::RigidGroup {
                members: members.iter().map(ToString::to_string).collect(),
            },
            CouplingRule::MotionLimit {
                occurrence,
                kind,
                min,
                max,
            } => RuleText::MotionLimit {
                occurrence: occurrence.to_string(),
                kind: match kind {
                    MotionLimitKind::Linear => KindText::Linear,
                    MotionLimitKind::Angular => KindText::Angular,
                },
                min: FormulaText::of(min)?,
                max: FormulaText::of(max)?,
            },
        };
        Ok(Self {
            name: (&own.name).into(),
            rule,
        })
    }
    pub(super) fn coupling(self) -> Read<PlannedCoupling> {
        let rule = match self.rule {
            RuleText::GearRatio {
                driver,
                driven,
                ratio,
                reversed,
            } => CouplingRule::GearRatio {
                driver: path(driver)?,
                driven: path(driven)?,
                ratio: ratio.formula()?,
                reversed,
            },
            RuleText::RackAndPinion {
                pinion,
                rack,
                pitch_radius,
                reversed,
            } => CouplingRule::RackAndPinion {
                pinion: path(pinion)?,
                rack: path(rack)?,
                pitch_radius: pitch_radius.formula()?,
                reversed,
            },
            RuleText::Screw {
                shaft,
                nut,
                lead,
                left_handed,
            } => CouplingRule::Screw {
                shaft: path(shaft)?,
                nut: path(nut)?,
                lead: lead.formula()?,
                left_handed,
            },
            RuleText::RigidGroup { members } => CouplingRule::RigidGroup {
                members: each(members, path)?,
            },
            RuleText::MotionLimit {
                occurrence,
                kind,
                min,
                max,
            } => CouplingRule::MotionLimit {
                occurrence: path(occurrence)?,
                kind: match kind {
                    KindText::Linear => MotionLimitKind::Linear,
                    KindText::Angular => MotionLimitKind::Angular,
                },
                min: min.formula()?,
                max: max.formula()?,
            },
        };
        Ok(PlannedCoupling {
            name: self.name.0,
            rule,
        })
    }
}
