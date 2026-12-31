//! Mechanical solids and the printing instructions shared by part constructors.
use super::{
    BTreeMap, CardinalAxis, Check, CheckParams, Kind, Limit, Lower, Node, Owner, PlannedDirection,
    Resolved, Site, Value, pattern::call,
};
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

// Slots of `worm_gears` in the SDK
const STARTS: usize = 6;
const HAND: usize = 7;
const WORM_BORE: usize = 8;
const WHEEL_BORE: usize = 9;

impl Lower<'_> {
    pub(super) fn solid_length(&mut self, node: &Node) -> Option<Value> {
        let spring = &node.argument(0)?.value;
        let length = spring.spring()?.solid_length();
        self.springs.insert(spring.site(), spring.clone());
        Some(self.node(node.span, Kind::Scalar(length)))
    }

    /// The worm of a pair in its place, whose hole the shared model cuts afterwards
    pub(super) fn bored_worm(&mut self, node: &Node) -> Option<Value> {
        let [worm, place] = [node.argument(0)?, node.argument(1)?];
        let drive = worm.value.argument(0)?;
        let pair = drive.value.argument(0)?;
        let (spec, own) = (&pair.value, &worm.value);
        if node.extra(2)
            || own.call() != "second"
            || place.value.call() != "place"
            || place.value.arg(0)?.site() != drive.value.site()
            || drive.value.call() != "drive"
            || spec.call() != "worm_gears"
            || spec.arg(STARTS).is_some_and(|n| n.integer() != Some(1))
            || spec.arg(HAND).is_some_and(|n| n.call() != "Right")
            || spec.arg(WHEEL_BORE).is_some_and(|n| !self.is_constant(n))
        {
            return None;
        }
        let Kind::Call(_, sizes) = &spec.kind else {
            return None;
        };
        let mut sizes = sizes.clone();
        let options = sizes.get_mut(STARTS..=WHEEL_BORE)?;
        if options.iter().all(Option::is_none) {
            return None;
        }
        let hole = options[WORM_BORE - STARTS].take();
        options.fill(None);
        // the same calls with fewer sizes, so whatever looks for their sites still finds them
        let with = |of: &Node, name, args| Value::new(of.with_kind(Kind::Call(name, args)));
        let argument = |value: Value| {
            Some(Resolved {
                written: value.span,
                value,
            })
        };
        let spec = with(spec, "worm_gears", sizes);
        let drive = with(&drive.value, "drive", vec![argument(spec.clone())]);
        let own = with(own, "second", vec![argument(drive.clone())]);
        let place = with(&place.value, "place", vec![argument(drive)]);
        let worm = with(node, "moved", vec![argument(own), argument(place)]);
        let Some(hole) = hole else {
            return Some(worm);
        };
        let size = |slot| spec.arg(slot).and_then(Node::length);
        let (teeth, module) = (spec.arg(0)?.scalar()?, size(1)?);
        let (diameter, length, thickness) = (size(3)?, size(4)?, size(5)?);
        // as kernel gear/worm.rs places a right-handed worm with one thread, measured across the wheel
        let hole = hole.value.length()? / 2.;
        let outer = diameter.clone() / 2. + module.clone() * 2.;
        // the kernel refuses a hole that reaches the threads, which no rebuild of this ring would
        let wall = diameter.clone() / 2. - module.clone() * 1.25 - hole.clone();
        self.constants().value_of(&wall).ok()?;
        let pitch = module.clone() * std::f64::consts::PI;
        let space =
            thickness.clone() * module.clone() / (diameter.clone() * 2.) + pitch.clone() / 2.;
        let phase =
            Formula::degrees(180.) - (space + length.clone() / 2.) / pitch * Formula::degrees(360.);
        let center = (module * teeth + diameter) / 2.;
        let zero = || Formula::mm(0.);
        let span = node.span;
        let past = Formula::mm(1.);
        let top = length.clone() + past.clone();
        let corners = [
            [hole.clone(), -past.clone()],
            [outer.clone(), -past],
            [outer, top.clone()],
            [hole, top],
        ]
        .map(|corner| self.point(span, corner.into()));
        let corners = self.node(span, Kind::Items(corners.into()));
        let profile = self.node(span, call("polygon", [corners]));
        let axis = Kind::Direction(PlannedDirection::Cardinal(CardinalAxis::PosZ));
        let axis = self.node(span, axis);
        let full = self.node(span, Kind::Scalar(Formula::degrees(360.)));
        let on = self.node(span, call("FRONT", []));
        let mut ring = self.node(span, call("revolve", [profile, axis, full, on]));
        for (axis, angle, by) in [
            (CardinalAxis::PosZ, phase, [zero(), zero(), -(length / 2.)]),
            (
                CardinalAxis::PosX,
                Formula::degrees(-90.),
                [center, zero(), thickness / 2.],
            ),
        ] {
            let angle = self.node(span, Kind::Scalar(angle));
            let around = self.node(span, Kind::Direction(PlannedDirection::Cardinal(axis)));
            let turn = self.node(span, call("turn", [angle, around]));
            let by = self.point(span, by.into());
            ring = self.node(span, call("moved", [ring, turn]));
            ring = self.node(span, call("moved", [ring, by]));
        }
        Some(self.node(span, call("common", [worm, ring])))
    }

    fn is_constant(&self, size: &Node) -> bool {
        size.length()
            .is_some_and(|f| self.constants().value_of(&f).is_ok())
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
