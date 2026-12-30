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

#[cfg(test)]
mod tests {
    use feruscad_files::parametric::{
        FirstFeature, FirstWork, Formula, Key, ModelParts, Parameters, ParametricModel,
        PlannedMechanical, PlannedPart, PlannedPlane,
    };

    use crate::{Project, ProjectParts, Sources, open_project_bytes, save_project_bytes};

    fn key(name: &str) -> Key {
        name.parse().unwrap()
    }

    /// A spring in the room of an input, with or without the relief of the printer
    fn project(auto_relief: bool) -> Project {
        let [wire, turns] = [Formula::mm(1.), Formula::number(5.)];
        let room = Formula::parameter(key("room"));
        let mut part = PlannedPart::single(
            key("spring"),
            FirstFeature {
                name: key("coil"),
                work: FirstWork::Mechanical(PlannedMechanical::Spring {
                    on: PlannedPlane::xy(),
                    pitch: PlannedMechanical::spring_pitch(&wire, &turns, room),
                    wire_diameter: wire,
                    coil_diameter: Formula::mm(9.),
                    turns,
                }),
            },
            vec![],
        );
        part.manufacturing.auto_relief = auto_relief;
        let model = ParametricModel::new(
            key("design"),
            ModelParts {
                parts: vec![part],
                parameters: Parameters::new(vec![(key("room"), Formula::mm(20.))]).unwrap(),
                ..Default::default()
            },
        )
        .unwrap();
        let entry = "main.fcad".parse().unwrap();
        let files = [("main.fcad".parse().unwrap(), vec![])];
        Project::new(ProjectParts {
            model,
            sources: Sources::new(entry, files).unwrap(),
            imports: Default::default(),
            metadata: Default::default(),
        })
        .unwrap()
    }

    #[test]
    fn a_spring_and_the_relief_of_its_part_survive_a_file() {
        for auto_relief in [false, true] {
            let original = project(auto_relief);
            let bytes = save_project_bytes(&original).unwrap().bytes;
            let back = open_project_bytes(&bytes).unwrap().project;
            assert_eq!(back.model().parts(), original.model().parts());
            assert_eq!(
                back.model().parts()[0].manufacturing.auto_relief,
                auto_relief
            );
            assert_eq!(save_project_bytes(&back).unwrap().bytes, bytes);
            for room in [20., 26.5] {
                let edited = back
                    .model()
                    .with_parameter(&key("room"), Formula::mm(room))
                    .unwrap();
                let rebuilt = edited.rebuild().unwrap();
                let solid = &rebuilt.parts()[0].single_body().unwrap().solid;
                assert!((solid.bounds().size().z - room).abs() < 1e-6);
            }
        }
    }
}
