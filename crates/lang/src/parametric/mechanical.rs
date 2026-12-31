//! Mechanical solids and the printing instructions shared by part constructors.
use super::{BTreeMap, Check, CheckParams, Kind, Limit, Lower, Node, Owner, Site, Value};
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
            "solid" if self.arg(0)?.call() == "compression_spring" => {
                let Spring {
                    wire_diameter,
                    coil_diameter,
                    turns,
                    pitch,
                } = self.arg(0)?.spring()?;
                Some(PlannedMechanical::Spring {
                    on,
                    wire_diameter,
                    coil_diameter,
                    turns,
                    pitch,
                })
            }
            "solid" | "first" => match self.gear()? {
                (gear, None) => Some(PlannedMechanical::Gear(Box::new(gear))),
                (_, Some(_)) => None,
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
    fn spring(&self) -> Option<Spring> {
        let wire = self.arg(0)?;
        let rise = self.arg(3)?;
        if self.call() != "compression_spring"
            || self.arg(4).is_some_and(|n| n.call() != "Even")
            || self.arg(5).is_some_and(|n| n.call() != "ClosedGround")
            || self.arg(6).is_some_and(|n| n.call() != "Right")
        {
            return None;
        }
        let wire_diameter = if wire.call() == "Round" {
            wire.arg(0)?.length()?
        } else {
            wire.length()?
        };
        let turns = self.arg(2)?.scalar()?;
        let size = rise.arg(0)?.length()?;
        let pitch = match rise.call() {
            "Pitch" => size,
            "Length" => PlannedMechanical::spring_pitch(&wire_diameter, &turns, size),
            _ => return None,
        };
        Some(Spring {
            coil_diameter: self.arg(1)?.length()?,
            wire_diameter,
            turns,
            pitch,
        })
    }
}

/// A right-handed round wire spring with closed ground ends
struct Spring {
    wire_diameter: Formula,
    coil_diameter: Formula,
    turns: Formula,
    pitch: Formula,
}

impl Spring {
    fn solid_length(&self) -> Formula {
        PlannedMechanical::spring_solid_length(
            &self.wire_diameter,
            &self.coil_diameter,
            &self.turns,
            &self.pitch,
        )
    }

    /// What the kernel asks of a spring before it winds one
    fn limits(self) -> [(&'static str, Check); 4] {
        let touching =
            PlannedMechanical::spring_touching_pitch(&self.wire_diameter, &self.coil_diameter);
        [
            (
                "the wire has room inside its coil",
                self.coil_diameter,
                Limit::Greater,
                self.wire_diameter,
            ),
            (
                "the closed ends of the spring have their turns",
                self.turns.clone(),
                Limit::GreaterOrEqual,
                Formula::number(1.),
            ),
            (
                "the spring has at most 1000 turns",
                self.turns,
                Limit::LessOrEqual,
                Formula::number(1000.),
            ),
            (
                "the coils of the spring stay apart without a load",
                self.pitch,
                Limit::Greater,
                touching,
            ),
        ]
        .map(|(reason, left, limit, right)| (reason, Check::Formula { left, limit, right }))
    }
}

impl Lower<'_> {
    pub(super) fn solid_length(&mut self, node: &Node) -> Option<Value> {
        let spring = &node.argument(0)?.value;
        let length = spring.spring()?.solid_length();
        self.springs.insert(spring.site(), spring.clone());
        Some(self.node(node.span, Kind::Scalar(length)))
    }

    /// A spring that is only measured has no body whose rebuild could refuse its sizes
    pub(super) fn spring_requirements(
        &mut self,
        seen: &mut BTreeMap<Site, (&'static str, Owner)>,
        checks: &mut CheckParams,
    ) {
        for (site, spring) in std::mem::take(&mut self.springs) {
            if seen.contains_key(&site) || !self.keeps_switches_of(&spring) {
                continue;
            }
            let Some(limits) = spring.spring().map(Spring::limits) else {
                continue;
            };
            if limits
                .iter()
                .all(|(_, check)| super::keep_check(check, checks))
            {
                for (reason, check) in limits {
                    self.require(reason.into(), check);
                }
                spring.calls(seen, &Owner::Global);
            }
        }
    }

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
                16 if value.call() == "ByPrinter" => {
                    m.auto_relief = true;
                    true
                }
                16 if value.call() == "By" => {
                    settings.first_layer_relief = value.arg(0).and_then(Node::length);
                    settings.first_layer_relief.is_some()
                }
                18 => {
                    settings.walls = value.count_formula();
                    settings.walls.is_some()
                }
                19 => {
                    settings.infill = value.count_formula();
                    settings.infill.is_some()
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
