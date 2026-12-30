//! Mechanical solids and the printing instructions shared by part constructors.
use super::{Kind, Lower, Node, sketch::is_zero};
use feruscad_files::parametric::{
    Formula, PlannedMechanical, PlannedPart, PlannedPlane, PlannedPrintSettings, PlannedSupports,
    PlannedThreadProfile,
};

impl Node {
    fn count_formula(&self) -> Option<Formula> {
        self.scalar()
    }

    pub(super) fn mechanical(&self) -> Option<PlannedMechanical> {
        let on = PlannedPlane::xy();
        match self.call() {
            "threaded_rod" | "thread_cutter" if !self.extra(9) => {
                let diameter = self.arg(0)?.length()?;
                let pitch = self.arg(1)?.length()?;
                let length = self.arg(2)?.length()?;
                let clearance = self.arg(3)?.length()?;
                let left_hand = match self.arg(7).map(Node::call) {
                    None | Some("Right") => false,
                    Some("Left") => true,
                    _ => return None,
                };
                let profile = self.thread_profile()?;
                Some(if self.call() == "threaded_rod" {
                    PlannedMechanical::ThreadedRod {
                        on,
                        diameter,
                        pitch,
                        length,
                        clearance,
                        left_hand,
                        profile,
                    }
                } else {
                    PlannedMechanical::ThreadCutter {
                        on,
                        diameter,
                        pitch,
                        length,
                        clearance,
                        left_hand,
                        profile,
                    }
                })
            }
            "solid" => match self.arg(0)?.call() {
                "gear" | "ring_gear" => self.arg(0)?.gear(),
                "compression_spring" => self.arg(0)?.spring(),
                _ => None,
            },
            _ => None,
        }
    }

    fn thread_profile(&self) -> Option<PlannedThreadProfile> {
        let mut profile = PlannedThreadProfile::default();
        if let Some(crest) = self.arg(4) {
            profile.crest = crest.scalar()?;
        }
        if let Some(root) = self.arg(5) {
            profile.root = root.scalar()?;
        }
        if let Some(depth) = self.arg(6) {
            profile.depth = Some(depth.length()?);
        }
        if let Some(lead_in) = self.arg(8) {
            profile.lead_in = lead_in.truth()?;
        }
        Some(profile)
    }

    fn gear(&self) -> Option<PlannedMechanical> {
        // No flank thinning, helix, shift, tooth trimming or undercut policy in the IR.
        if !is_zero(&self.arg(2)?.length()?)
            || self.arg(5).is_some()
            || self.arg(6).is_some()
            || self.arg(8).is_some()
            || self.extra(10)
        {
            return None;
        }
        let on = PlannedPlane::xy();
        let teeth = self.arg(0)?.count_formula()?;
        let module = self.arg(1)?.length()?;
        let thickness = self.arg(3)?.length()?;
        let pressure_angle = match self.arg(7) {
            Some(angle) => angle.scalar()?,
            None => Formula::degrees(20.),
        };
        let clearance = match self.arg(9) {
            Some(c) => c.scalar()?,
            None => Formula::number(0.25),
        };
        Some(if self.call() == "ring_gear" {
            // SDK rim starts at the root circle, kernel wall at the pitch circle.
            let rim = self.arg(4)?.length()?.positive_length()
                + module.clone() * (Formula::number(1.) + clearance.clone());
            PlannedMechanical::InternalGear {
                on,
                module,
                teeth,
                thickness,
                rim,
                pressure_angle,
                clearance,
            }
        } else {
            if self.arg(4).is_some() {
                return None;
            }
            PlannedMechanical::ExternalGear {
                on,
                module,
                teeth,
                thickness,
                pressure_angle,
                clearance,
            }
        })
    }

    fn spring(&self) -> Option<PlannedMechanical> {
        let wire = self.arg(0)?;
        let rise = self.arg(3)?;
        if rise.call() != "Pitch"
            || self.arg(4).is_some_and(|n| n.call() != "Even")
            || self.arg(5).is_some_and(|n| n.call() != "ClosedGround")
            || self.arg(6).is_some_and(|n| n.call() != "Right")
        {
            return None;
        }
        Some(PlannedMechanical::Spring {
            on: PlannedPlane::xy(),
            wire_diameter: if wire.call() == "Round" {
                wire.arg(0)?.length()?
            } else {
                wire.length()?
            },
            coil_diameter: self.arg(1)?.length()?,
            turns: self.arg(2)?.scalar()?,
            pitch: rise.arg(0)?.length()?,
        })
    }
}

impl Lower<'_> {
    pub(super) fn print_settings(&mut self, item: &Node, part: &mut PlannedPart) -> bool {
        let Kind::Call(_, args) = &item.kind else {
            return false;
        };
        let mut settings = PlannedPrintSettings::default();
        let m = &mut part.manufacturing;
        let mut complete = true;
        // Slots in sdk::part_call. Print orientation and placement are handled separately.
        for (slot, arg) in args.iter().enumerate().skip(3) {
            let Some(arg) = arg else { continue };
            let value = &arg.value;
            let captured = match slot {
                4 => continue,
                5 => {
                    m.plate = value.integer().and_then(|v| v.try_into().ok());
                    m.plate.is_some()
                }
                6 => {
                    m.spot = value.coords();
                    m.spot.is_some()
                }
                8 => {
                    m.least_contact = value.scalar();
                    m.least_contact.is_some()
                }
                9 => {
                    m.most_overhang = value.scalar();
                    m.most_overhang.is_some()
                }
                10 => {
                    m.most_reach = value.length();
                    m.most_reach.is_some()
                }
                12 => {
                    m.least_width = value.length();
                    m.least_width.is_some()
                }
                15 => {
                    m.body_gap = value
                        .length()
                        .or_else(|| self.gap_key(value).map(|k| Formula::of(&k)));
                    m.body_gap.is_some()
                }
                13 if value.call() == "Auto" => {
                    m.auto_supports = true;
                    true
                }
                14 if value.call() == "Auto" => {
                    m.auto_brim = true;
                    true
                }
                14 if matches!(value.call(), "On" | "Off") => {
                    m.brim = Some(value.call() == "On");
                    true
                }
                7 => {
                    settings.pieces = value.count_formula();
                    settings.pieces.is_some()
                }
                13 => {
                    settings.supports = match value.call() {
                        "Off" => Some(PlannedSupports::Off),
                        "FromBed" => Some(PlannedSupports::FromBed),
                        "Everywhere" => Some(PlannedSupports::Everywhere),
                        _ => None,
                    };
                    settings.supports.is_some()
                }
                14 => {
                    settings.brim = match value.call() {
                        "Width" => value.arg(0).and_then(Node::length),
                        _ => None,
                    };
                    settings.brim.is_some()
                }
                16 if value.call() == "By" => {
                    settings.first_layer_relief = value.arg(0).and_then(Node::length);
                    settings.first_layer_relief.is_some()
                }
                _ => false,
            };
            if captured {
                self.reach(arg.written);
            } else {
                complete = false;
            }
        }
        if settings != PlannedPrintSettings::default() {
            part.print_settings = Some(settings);
        }
        complete
    }
}
