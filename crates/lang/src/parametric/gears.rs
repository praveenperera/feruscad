//! Gears, racks and planetary trains.
use super::{Kind, Node, key, sketch::Sketch, sketch::is_zero, solid::FeatureNames};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, FirstWork, Formula, Operand, Parameters, PlannedFeature, PlannedGear,
    PlannedGearKind, PlannedLean, PlannedLoop, PlannedMechanical, PlannedPlane, PlannedSketch,
    PlannedTooth, PlannedTrain, PlannedTrainMember, PlannedTransform, PlannedUndercut, StepOrigin,
    Work,
};
use feruscad_kernel::{
    GearHand, GivesWay, PlanetaryLayout, PlanetarySpec, ToothPlane, planetary_layout,
};

/// Where a call takes the options of its teeth
struct ToothSlots {
    module: usize,
    backlash: usize,
    lean: usize,
    pressure_angle: usize,
    measured: usize,
    clearance: Option<usize>,
    tip_cut: usize,
    undercut: usize,
}

const GEAR_TOOTH: ToothSlots = ToothSlots {
    module: 1,
    backlash: 2,
    lean: 5,
    pressure_angle: 7,
    measured: 8,
    clearance: Some(9),
    tip_cut: 10,
    undercut: 11,
};

const TRAIN_TOOTH: ToothSlots = ToothSlots {
    module: 3,
    backlash: 4,
    lean: 7,
    pressure_angle: 12,
    measured: 13,
    clearance: None,
    tip_cut: 14,
    undercut: 16,
};

/// A `planetary_gears` call, whose members share everything but their bores and the rim
pub(super) struct Train<'a> {
    call: &'a Node,
    pub(super) thickness: Formula,
    pub(super) tooth: PlannedTooth,
    pub(super) train: PlannedTrain,
}

impl Node {
    fn scalar_or(&self, slot: usize, usual: Formula) -> Option<Formula> {
        match self.arg(slot) {
            Some(value) => value.scalar(),
            None => Some(usual),
        }
    }

    fn tooth(&self, slots: &ToothSlots) -> Option<PlannedTooth> {
        let usual = PlannedTooth::new(self.arg(slots.module)?.length()?);
        Some(PlannedTooth {
            backlash: self.arg(slots.backlash)?.length()?,
            pressure_angle: self.scalar_or(slots.pressure_angle, usual.pressure_angle)?,
            clearance: match slots.clearance {
                Some(slot) => self.scalar_or(slot, usual.clearance)?,
                None => usual.clearance,
            },
            tip_cut: self.scalar_or(slots.tip_cut, usual.tip_cut)?,
            lean: match self.arg(slots.lean) {
                Some(lean) => lean.lean()?,
                None => usual.lean,
            },
            measured: match self.arg(slots.measured).map(Node::call) {
                None => usual.measured,
                Some("Normal") => ToothPlane::Normal,
                Some("Transverse") => ToothPlane::Transverse,
                Some(_) => return None,
            },
            undercut: match self.arg(slots.undercut).map(Node::call) {
                None => usual.undercut,
                Some("Refused") => PlannedUndercut::Refused,
                Some("Allowed") => PlannedUndercut::Allowed,
                Some(_) => return None,
            },
            module: usual.module,
        })
    }

    fn lean(&self) -> Option<PlannedLean> {
        let wound = || {
            let hand = match self.arg(1)?.call() {
                "Right" => GearHand::Right,
                "Left" => GearHand::Left,
                _ => return None,
            };
            Some((self.arg(0)?.scalar()?, hand))
        };
        Some(match self.call() {
            "Straight" => PlannedLean::Straight,
            "Helical" => {
                let (by, hand) = wound()?;
                PlannedLean::Helical { by, hand }
            }
            "Herringbone" => {
                let (by, hand) = wound()?;
                PlannedLean::Herringbone { by, hand }
            }
            _ => return None,
        })
    }

    /// The gear that a `Gear`, its solid or the first part of a rack drive stands for, and the hole
    /// through it
    pub(super) fn gear(&self) -> Option<(PlannedGear, Option<&Node>)> {
        let on = PlannedPlane::xy();
        Some(match self.call() {
            "solid" => return self.arg(0)?.gear(),
            "first" => return self.arg(0)?.driving_gear()?.gear(),
            "gear" => {
                let gear = PlannedGear {
                    on,
                    thickness: self.arg(3)?.length()?,
                    tooth: self.tooth(&GEAR_TOOTH)?,
                    kind: PlannedGearKind::External {
                        teeth: self.arg(0)?.scalar()?,
                        shift: self.scalar_or(6, Formula::number(0.))?,
                    },
                };
                (gear, self.arg(4))
            }
            "ring_gear" => {
                let tooth = self.tooth(&GEAR_TOOTH)?;
                let shift = self.scalar_or(6, Formula::number(0.))?;
                let gear = PlannedGear {
                    on,
                    thickness: self.arg(3)?.length()?,
                    kind: PlannedGearKind::Internal {
                        teeth: self.arg(0)?.scalar()?,
                        // the call measures the rim from the root, the model from the pitch circle
                        rim: self.arg(4)?.length()?.positive_length() + tooth.root_depth(&shift),
                        shift,
                    },
                    tooth,
                };
                (gear, None)
            }
            "mate" if !self.extra(3) => {
                let (source, _) = self.arg(0)?.gear()?;
                // the feet of a planet may be hollowed for its ring, which a mate does not copy
                if matches!(source.kind, PlannedGearKind::Planetary { .. }) {
                    return None;
                }
                let gear = PlannedGear {
                    kind: PlannedGearKind::External {
                        teeth: self.arg(1)?.scalar()?,
                        shift: Formula::number(0.),
                    },
                    tooth: PlannedTooth {
                        lean: source.tooth.lean.mirrored(),
                        ..source.tooth
                    },
                    ..source
                };
                (gear, self.arg(2))
            }
            "sun" => {
                let train = self.arg(0)?.train()?;
                (train.member(PlannedTrainMember::Sun), train.call.arg(8))
            }
            "planet" => {
                let train = self.arg(0)?.train()?;
                (train.member(PlannedTrainMember::Planet), train.call.arg(9))
            }
            "ring" => {
                let train = self.arg(0)?.train()?;
                let rim = train.call.arg(6)?.length()?;
                (train.member(PlannedTrainMember::Ring { rim }), None)
            }
            _ => return None,
        })
    }

    /// The gear of `gear.rack(..)`
    fn driving_gear(&self) -> Option<&Node> {
        (matches!(self.call(), "rack" | "gear_drive") && !self.extra(3)).then(|| self.arg(0))?
    }

    /// A mesh of a gear without a shift and its mate, as the teeth of both and the gears' form
    fn mate_mesh(&self) -> Option<(Formula, Formula, PlannedTooth)> {
        let (first, second) = (self.arg(0)?, self.arg(1)?);
        if self.call() != "mesh"
            || self.extra(2)
            || second.call() != "mate"
            || second.arg(0)?.site() != first.site()
        {
            return None;
        }
        let external = |node: &Node| match node.gear()? {
            (
                PlannedGear {
                    kind: PlannedGearKind::External { teeth, shift },
                    tooth,
                    ..
                },
                _,
            ) if is_zero(&shift) => Some((teeth, tooth)),
            _ => None,
        };
        let (teeth, tooth) = external(first)?;
        let (mate_teeth, _) = external(second)?;
        Some((teeth, mate_teeth, tooth))
    }

    pub(super) fn mesh_distance(&self) -> Option<Formula> {
        let (teeth, mate_teeth, tooth) = self.mate_mesh()?;
        Some((teeth + mate_teeth) * level_module(&tooth) / 2.)
    }

    pub(super) fn mesh_place(&self) -> Option<[PlannedTransform; 2]> {
        let distance = self.mesh_distance()?;
        let count = self.arg(1)?.arg(1)?;
        Some([
            turned(count.half_tooth_if_even(count.scalar()?)?),
            PlannedTransform::Translate([distance, Formula::mm(0.), Formula::mm(0.)]),
        ])
    }

    /// Half of the turn from one of `teeth` to the next if this count is even, and no turn if it is
    /// odd
    fn half_tooth_if_even(&self, teeth: Formula) -> Option<Formula> {
        let even = match self.integer() {
            Some(count) => Formula::number(if count % 2 == 0 { 1. } else { 0. }),
            None => (Formula::number(1.) + (Formula::degrees(180.) * self.scalar()?).cos()) / 2.,
        };
        Some(Formula::degrees(180.) * even / teeth)
    }

    fn train(&self) -> Option<Train<'_>> {
        // a torque is only there to answer how much the teeth bend, which no model holds
        if self.call() != "planetary_gears" || self.extra(17) {
            return None;
        }
        Some(Train {
            call: self,
            thickness: self.arg(5)?.length()?,
            tooth: self.tooth(&TRAIN_TOOTH)?,
            train: PlannedTrain {
                sun_teeth: self.arg(0)?.scalar()?,
                planet_teeth: self.arg(1)?.scalar()?,
                planets: self.arg(2)?.scalar()?,
                sun_shift: self.scalar_or(10, Formula::number(0.))?,
                planet_shift: self.scalar_or(11, Formula::number(0.))?,
                gives_way: match self.arg(15).map(Node::call) {
                    None | Some("RingTips") => GivesWay::RingTips,
                    Some("InnerFeet") => GivesWay::InnerFeet,
                    Some(_) => return None,
                },
            },
        })
    }

    /// A train that the grouped recipe of the shared model can hold, which has only usual teeth and
    /// a ring that is two modules wide outside its pitch circle
    pub(super) fn grouped_train(&self) -> Option<Train<'_>> {
        let train = self.train()?;
        let wall = self.arg(6)?.length()? - train.tooth.module.clone() * 0.75;
        (!self.extra(7) && is_zero(&wall)).then_some(train)
    }

    pub(super) fn planned_train(&self) -> Option<feruscad_files::parametric::PlannedMotionTrain> {
        if self.call() != "planetary_gears"
            || self.extra(17)
            || [7, 10, 11, 12, 14]
                .into_iter()
                .any(|i| self.arg(i).is_some())
            || self.arg(13).is_some_and(|p| p.call() != "Transverse")
            || self.arg(15).is_some_and(|x| x.call() != "InnerFeet")
            || self.arg(16).is_some_and(|x| x.call() != "Allowed")
        {
            return None;
        }
        let count = |i| self.arg(i)?.index().filter(|n| (2..=128).contains(n));
        let bore = |i| match self.arg(i) {
            Some(b) => Some(Some(b.length()?)),
            None => Some(None),
        };
        Some(feruscad_files::parametric::PlannedMotionTrain {
            sun: count(0)?,
            planet: count(1)?,
            planets: count(2)?,
            module: self.arg(3)?.length()?,
            backlash: self.arg(4)?.length()?,
            thickness: self.arg(5)?.length()?,
            rim: self.arg(6)?.length()?,
            sun_bore: bore(8)?,
            planet_bore: bore(9)?,
            inner_feet: self.arg(15).is_some(),
        })
    }

    pub(super) fn train_measure(&self) -> Option<Formula> {
        let train = self.arg(0)?.train()?;
        if self.call() == "reduction" {
            Some(Formula::number(1.) + train.ring_teeth() / train.train.sun_teeth)
        } else {
            train.center_distance()
        }
    }

    pub(super) fn drive_place(&self) -> Option<Vec<PlannedTransform>> {
        let d = self.arg(0)?;
        Some(match self.call() {
            "place" => {
                let rack = d.straight_rack()?;
                vec![PlannedTransform::Translate([
                    rack.gear_teeth * rack.module.clone() / 2.,
                    -rack.module * std::f64::consts::PI * ((rack.teeth / 2) as f64),
                    Formula::mm(0.),
                ])]
            }
            "ring_place" => {
                let train = d.train()?;
                let planet_teeth = train.call.arg(1)?;
                vec![turned(planet_teeth.half_tooth_if_even(train.ring_teeth())?)]
            }
            "planet_position" => {
                let train = d.arg(0)?.train()?;
                let planets = train.call.arg(2)?.index()?;
                let i = self.arg(1)?.index()?;
                let around = 360. * i as f64 / planets as f64;
                let (sin, cos) = feruscad_trig::sin_cos_degrees(around);
                let distance = train.center_distance()?;
                let own = &train.train;
                let ratio = own.sun_teeth.clone() / own.planet_teeth.clone();
                let phase = train
                    .call
                    .arg(1)?
                    .half_tooth_if_even(own.planet_teeth.clone())?;
                vec![
                    turned(Formula::degrees(around) * (Formula::number(1.) + ratio) + phase),
                    PlannedTransform::Translate([
                        distance.clone() * cos,
                        distance * sin,
                        Formula::mm(0.),
                    ]),
                ]
            }
            _ => return None,
        })
    }

    pub(super) fn drive_component(
        &self,
        names: &mut FeatureNames,
        steps: &mut Vec<PlannedFeature>,
    ) -> Option<FirstWork> {
        let on = PlannedPlane::xy();
        let origin = StepOrigin::Authored;
        if self.call() == "second" {
            let rack = self.arg(0)?.straight_rack()?;
            return Some(FirstWork::Pad {
                on,
                sketch: rack.sketch()?,
                height: rack.thickness.positive_length(),
                origin,
            });
        }
        if !matches!(self.call(), "solid" | "first") {
            return None;
        }
        let (gear, bore) = self.gear()?;
        if let Some(bore) = bore {
            let mut plan = Sketch::default();
            let center = plan.pin([Formula::mm(0.), Formula::mm(0.)]);
            let sketch = plan.finish(PlannedLoop::Circle {
                center,
                radius: bore.length()?.positive_length() / 2.,
            })?;
            steps.push(PlannedFeature {
                name: names.identify(self, key("bore"))?.0,
                origin,
                work: Work::Boolean {
                    op: Boolean::Cut,
                    tool: Operand::Prism {
                        on,
                        sketch,
                        height: gear.thickness.clone().positive_length(),
                    },
                },
            });
        }
        Some(FirstWork::Mechanical(PlannedMechanical::Gear(Box::new(
            gear,
        ))))
    }

    fn straight_rack(&self) -> Option<Rack> {
        let (gear, _) = self.driving_gear()?.gear()?;
        let PlannedGearKind::External {
            teeth: gear_teeth,
            shift,
        } = gear.kind
        else {
            return None;
        };
        // straight teeth mean the same in both planes
        if !is_zero(&shift) || gear.tooth.lean != PlannedLean::Straight {
            return None;
        }
        Some(Rack {
            teeth: self.arg(1)?.index().filter(|n| (2..=256).contains(n))?,
            gear_teeth,
            module: gear.tooth.module,
            pressure_angle: gear.tooth.pressure_angle,
            clearance: gear.tooth.clearance,
            backlash: gear.tooth.backlash,
            thickness: gear.thickness,
            rim: self.arg(2)?.length()?,
        })
    }
}

/// A straight rack beside a gear without a shift
struct Rack {
    teeth: usize,
    gear_teeth: Formula,
    module: Formula,
    pressure_angle: Formula,
    clearance: Formula,
    backlash: Formula,
    thickness: Formula,
    rim: Formula,
}

impl Rack {
    // The straight rack in kernel::gear::rack is a prism. Its pitch line
    // is x=0 and the tooth centers lie half a pitch from each end.
    fn sketch(&self) -> Option<PlannedSketch> {
        let m = self.module.clone().positive_length();
        let pitch = m.clone() * std::f64::consts::PI;
        let root = m.clone() * (Formula::number(1.) + self.clearance.clone());
        let back = root.clone() + self.rim.clone().positive_length();
        let half = pitch.clone() / 4. - self.backlash.clone() / 2.;
        let slope = self.pressure_angle.clone().tan();
        let foot = half.clone() + root.clone() * slope.clone();
        let tip = (half - m.clone() * slope).positive_length();
        let end = pitch.clone() * self.teeth as f64;
        let mut points = vec![
            [back.clone(), Formula::mm(0.)],
            [back, end.clone()],
            [root.clone(), end.clone()],
        ];
        for i in 0..self.teeth {
            let y = end.clone() - pitch.clone() * (i as f64 + 0.5);
            points.extend([
                [root.clone(), y.clone() + foot.clone()],
                [-m.clone(), y.clone() + tip.clone()],
                [-m.clone(), y.clone() - tip.clone()],
                [root.clone(), y - foot.clone()],
            ]);
        }
        points.push([root, Formula::mm(0.)]);
        Sketch::default().finish(super::profiles2d::contour(points)?)
    }
}

impl Train<'_> {
    fn member(&self, member: PlannedTrainMember) -> PlannedGear {
        PlannedGear {
            on: PlannedPlane::xy(),
            thickness: self.thickness.clone(),
            tooth: self.tooth.clone(),
            kind: PlannedGearKind::Planetary {
                train: self.train.clone(),
                member,
            },
        }
    }

    fn ring_teeth(&self) -> Formula {
        self.train.sun_teeth.clone() + self.train.planet_teeth.clone() * 2.
    }

    fn center_distance(&self) -> Option<Formula> {
        let own = &self.train;
        if is_zero(&own.sun_shift) && is_zero(&own.planet_shift) {
            let teeth = own.sun_teeth.clone() + own.planet_teeth.clone();
            return Some(teeth * level_module(&self.tooth) / 2.);
        }
        Some(self.tooth.module.clone() * self.shifted_layout()?.center_distance())
    }

    /// Where shifted teeth run has no formula, so everything but the module has to be fixed. The
    /// layout is that of a train with a module of 1 mm
    fn shifted_layout(&self) -> Option<PlanetaryLayout> {
        let constants = Parameters::default();
        let fixed = |f: &Formula| Some(constants.value_of(f).ok()?.value);
        let count = |f| {
            fixed(f)
                .filter(|n| *n >= 0. && n.fract() == 0.)
                .map(|n| n as usize)
        };
        let own = &self.train;
        let wound = |by, hand| {
            Some(feruscad_kernel::Teeth::Helical {
                degrees: fixed(by)?,
                hand,
            })
        };
        planetary_layout(PlanetarySpec {
            plane: self.tooth.measured,
            pressure_angle: fixed(&self.tooth.pressure_angle)?,
            sun_shift: fixed(&own.sun_shift)?,
            planet_shift: fixed(&own.planet_shift)?,
            tip_cut: fixed(&self.tooth.tip_cut)?,
            lean: match &self.tooth.lean {
                PlannedLean::Straight => feruscad_kernel::Teeth::Straight,
                // a level cut is the same whether the teeth turn back or not
                PlannedLean::Helical { by, hand } | PlannedLean::Herringbone { by, hand } => {
                    wound(by, *hand)?
                }
            },
            ..PlanetarySpec::new(
                1.,
                count(&own.sun_teeth)?,
                count(&own.planet_teeth)?,
                count(&own.planets)?,
            )
        })
        .ok()
    }
}

/// The module in a cut across the axis, where a gear is as many of them wide as it has teeth
fn level_module(tooth: &PlannedTooth) -> Formula {
    let module = tooth.module.clone();
    match (&tooth.lean, tooth.measured) {
        (PlannedLean::Straight, _) | (_, ToothPlane::Transverse) => module,
        (
            PlannedLean::Helical { by, .. } | PlannedLean::Herringbone { by, .. },
            ToothPlane::Normal,
        ) => module / by.clone().cos(),
    }
}

fn turned(angle: Formula) -> PlannedTransform {
    PlannedTransform::RotateAxis {
        axis: CardinalAxis::PosZ,
        angle,
    }
}

impl super::Lower<'_> {
    pub(super) fn planet_places(&mut self, node: &super::Value) -> Option<super::Value> {
        let planets = node.arg(0)?.train()?.call.arg(2)?.index()?;
        let places = (0..planets)
            .map(|i| {
                let index = self.node(node.span, Kind::Whole(i as i64));
                self.node(
                    node.span,
                    super::pattern::call("planet_position", [node.clone(), index]),
                )
            })
            .collect();
        Some(self.node(node.span, Kind::Items(places)))
    }

    /// The solid of a whole train as its gears in their places, unless the grouped recipe has it
    pub(super) fn whole_train(&mut self, node: &super::Value) -> Option<super::Value> {
        let train = node.argument(0)?.value.clone();
        if train.call() != "planetary_gears" || train.grouped_train().is_some() {
            return None;
        }
        let span = node.span;
        let mut call =
            |name, args: Vec<super::Value>| self.node(span, super::pattern::call(name, args));
        let mut solid = |member| {
            let gear = call(member, vec![train.clone()]);
            call("solid", vec![gear])
        };
        let (sun, planet, ring) = (solid("sun"), solid("planet"), solid("ring"));
        let ring_place = call("ring_place", vec![train.clone()]);
        let ring = call("moved", vec![ring, ring_place]);
        let places = call("planet_places", vec![train.clone()]);
        let places = self.planet_places(&places)?;
        let mut whole = sun;
        for place in places.items()? {
            let planet = self.node(
                span,
                super::pattern::call("moved", [planet.clone(), place.clone()]),
            );
            whole = self.node(span, super::pattern::call("join", [whole, planet]));
        }
        Some(self.node(span, super::pattern::call("join", [whole, ring])))
    }
}
