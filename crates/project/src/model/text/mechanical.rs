//! Mechanical features use the same plane and formula encodings as pads.

use feruscad_files::parametric::{
    PlannedMechanical, PlannedPrintSettings, PlannedSupports, PlannedThreadProfile,
};
use serde::{Deserialize, Serialize};

use super::gears::GearText;
use super::{FormulaText, PlaneText, Read, Written};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ThreadProfileText {
    crest: FormulaText,
    root: FormulaText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    depth: Option<FormulaText>,
    lead_in: bool,
}

impl ThreadProfileText {
    fn of(own: &PlannedThreadProfile) -> Written<Option<Self>> {
        if *own == PlannedThreadProfile::default() {
            return Ok(None);
        }
        Ok(Some(Self {
            crest: FormulaText::of(&own.crest)?,
            root: FormulaText::of(&own.root)?,
            depth: own.depth.as_ref().map(FormulaText::of).transpose()?,
            lead_in: own.lead_in,
        }))
    }

    fn profile(text: Option<Self>) -> Read<PlannedThreadProfile> {
        let Some(own) = text else {
            return Ok(PlannedThreadProfile::default());
        };
        Ok(PlannedThreadProfile {
            crest: own.crest.formula()?,
            root: own.root.formula()?,
            depth: own.depth.as_ref().map(FormulaText::formula).transpose()?,
            lead_in: own.lead_in,
        })
    }
}

// One list of fields for both directions, with no defaults for missing dimensions.
macro_rules! mechanical_text {
    ($($kind:ident { $($field:ident),+ $(; $flag:ident, $profile:ident)? })+) => {
        #[derive(Debug, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case", deny_unknown_fields)]
        pub(super) enum MechanicalText {
            $($kind {
                on: PlaneText,
                $($field: FormulaText,)+
                $(
                    $flag: bool,
                    #[serde(default, skip_serializing_if = "Option::is_none")]
                    $profile: Option<ThreadProfileText>,
                )?
            },)+
            Gear(Box<GearText>),
        }

        impl MechanicalText {
            pub(super) fn of(own: &PlannedMechanical) -> Written<Self> {
                Ok(match own {
                    $(PlannedMechanical::$kind { on, $($field,)+ $($flag, $profile,)? } => Self::$kind {
                        on: PlaneText::of(on)?,
                        $($field: FormulaText::of($field)?,)+
                        $($flag: *$flag, $profile: ThreadProfileText::of($profile)?,)?
                    },)+
                    PlannedMechanical::Gear(gear) => Self::Gear(Box::new(GearText::of(gear)?)),
                })
            }

            pub(super) fn mechanical(self) -> Read<PlannedMechanical> {
                Ok(match self {
                    $(Self::$kind { on, $($field,)+ $($flag, $profile,)? } => PlannedMechanical::$kind {
                        on: on.plane(None)?,
                        $($field: $field.formula()?,)+
                        $($flag, $profile: ThreadProfileText::profile($profile)?,)?
                    },)+
                    Self::Gear(gear) => PlannedMechanical::Gear(Box::new(gear.gear()?)),
                })
            }
        }
    };
}

mechanical_text! {
    ThreadedRod { diameter, pitch, length, clearance; left_hand, profile }
    ThreadCutter { diameter, pitch, length, clearance; left_hand, profile }
    Spring { wire_diameter, coil_diameter, turns, pitch }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PrintText {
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

impl PrintText {
    pub(super) fn of(own: &PlannedPrintSettings) -> Written<Self> {
        Ok(Self {
            supports: own.supports,
            pieces: own.pieces.as_ref().map(FormulaText::of).transpose()?,
            brim: own.brim.as_ref().map(FormulaText::of).transpose()?,
            first_layer_relief: own
                .first_layer_relief
                .as_ref()
                .map(FormulaText::of)
                .transpose()?,
            walls: own.walls.as_ref().map(FormulaText::of).transpose()?,
            infill: own.infill.as_ref().map(FormulaText::of).transpose()?,
        })
    }

    pub(super) fn settings(self) -> Read<PlannedPrintSettings> {
        Ok(PlannedPrintSettings {
            supports: self.supports,
            pieces: self.pieces.as_ref().map(FormulaText::formula).transpose()?,
            brim: self.brim.as_ref().map(FormulaText::formula).transpose()?,
            first_layer_relief: self
                .first_layer_relief
                .as_ref()
                .map(FormulaText::formula)
                .transpose()?,
            walls: self.walls.as_ref().map(FormulaText::formula).transpose()?,
            infill: self.infill.as_ref().map(FormulaText::formula).transpose()?,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ManufacturingText {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    filaments: std::collections::BTreeMap<super::Name, feruscad_files::parametric::PlannedFilament>,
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

impl ManufacturingText {
    pub(super) fn of(part: &super::PlannedPart) -> Written<Option<Self>> {
        let s = &part.manufacturing;
        if *s == Default::default() {
            return Ok(None);
        }
        Ok(Some(Self {
            filaments: s
                .filaments
                .iter()
                .map(|(k, v)| (k.into(), v.clone()))
                .collect(),
            least_width: s.least_width.as_ref().map(FormulaText::of).transpose()?,
            auto_supports: s.auto_supports,
            auto_brim: s.auto_brim,
            brim: s.brim,
            plate: s.plate,
            spot: s
                .spot
                .as_ref()
                .map(|v| super::pair(v.each_ref(), FormulaText::of))
                .transpose()?,
            most_overhang: s.most_overhang.as_ref().map(FormulaText::of).transpose()?,
            least_contact: s.least_contact.as_ref().map(FormulaText::of).transpose()?,
            most_reach: s.most_reach.as_ref().map(FormulaText::of).transpose()?,
            body_gap: s.body_gap.as_ref().map(FormulaText::of).transpose()?,
            auto_relief: s.auto_relief,
        }))
    }
    pub(super) fn apply(self, part: &mut super::PlannedPart) -> Read<()> {
        let s = &mut part.manufacturing;
        s.filaments = self.filaments.into_iter().map(|(k, v)| (k.0, v)).collect();
        s.least_width = self
            .least_width
            .as_ref()
            .map(FormulaText::formula)
            .transpose()?;
        s.auto_supports = self.auto_supports;
        s.auto_brim = self.auto_brim;
        s.auto_relief = self.auto_relief;
        s.brim = self.brim;
        s.plate = self.plate;
        s.spot = self
            .spot
            .as_ref()
            .map(|v| super::pair(v.each_ref(), FormulaText::formula))
            .transpose()?;
        s.most_overhang = self
            .most_overhang
            .as_ref()
            .map(FormulaText::formula)
            .transpose()?;
        s.least_contact = self
            .least_contact
            .as_ref()
            .map(FormulaText::formula)
            .transpose()?;
        s.most_reach = self
            .most_reach
            .as_ref()
            .map(FormulaText::formula)
            .transpose()?;
        s.body_gap = self
            .body_gap
            .as_ref()
            .map(FormulaText::formula)
            .transpose()?;
        Ok(())
    }
}
