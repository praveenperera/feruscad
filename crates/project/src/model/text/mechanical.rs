//! Mechanical features use the same plane and formula encodings as pads.

use feruscad_files::parametric::{PlannedMechanical, PlannedPrintSettings, PlannedSupports};
use serde::{Deserialize, Serialize};

use super::{FormulaText, PlaneText, Read, Written};

// One list of fields for both directions, with no defaults for missing dimensions.
macro_rules! mechanical_text {
    ($($kind:ident { $($field:ident),+ $(; $flag:ident)? })+) => {
        #[derive(Debug, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case", deny_unknown_fields)]
        pub(super) enum MechanicalText {
            $($kind { on: PlaneText, $($field: FormulaText,)+ $($flag: bool,)? },)+
        }

        impl MechanicalText {
            pub(super) fn of(own: &PlannedMechanical) -> Written<Self> {
                Ok(match own {
                    $(PlannedMechanical::$kind { on, $($field,)+ $($flag,)? } => Self::$kind {
                        on: PlaneText::of(on)?,
                        $($field: FormulaText::of($field)?,)+
                        $($flag: *$flag,)?
                    },)+
                })
            }

            pub(super) fn mechanical(self) -> Read<PlannedMechanical> {
                Ok(match self {
                    $(Self::$kind { on, $($field,)+ $($flag,)? } => PlannedMechanical::$kind {
                        on: on.plane(None)?,
                        $($field: $field.formula()?,)+
                        $($flag,)?
                    },)+
                })
            }
        }
    };
}

mechanical_text! {
    ThreadedRod { diameter, pitch, length, clearance; left_hand }
    ThreadCutter { diameter, pitch, length, clearance; left_hand }
    ExternalGear { module, teeth, thickness, pressure_angle, clearance }
    InternalGear { module, teeth, thickness, rim, pressure_angle, clearance }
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
        })
    }
}
