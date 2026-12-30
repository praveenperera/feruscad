use super::{Kind, Node, key, sketch::Sketch, solid::FeatureNames};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, FirstWork, Formula, Operand, Parameters, PatternLayout, PatternOp,
    PlannedDirection, PlannedFeature, PlannedLoop, PlannedPattern, PlannedPlane, PlannedProfile2d,
    PlannedSegment2d, PlannedSketch, PlannedTransform, StepOrigin, Work,
};
use feruscad_kernel::{GearGeometry, GearKind, GearSpec, Tolerance, V2};

impl Node {
    fn external(&self) -> Option<(&Node, &Node, Option<&Node>)> {
        let (source, teeth, bore) = match self.call() {
            "first" => {
                let gear = self.arg(0)?.rack_source()?;
                (gear, gear.arg(0)?, gear.arg(4))
            }
            "gear" => (self, self.arg(0)?, self.arg(4)),
            "mate" if !self.extra(3) => (self.arg(0)?, self.arg(1)?, self.arg(2)),
            _ => return None,
        };
        (source.call() == "gear" && !source.extra(5)).then_some((source, teeth, bore))
    }

    pub(super) fn mesh_distance(&self) -> Option<Formula> {
        let first = self.arg(0)?;
        let (source, teeth, _) = self.arg(1)?.external()?;
        if self.call() != "mesh"
            || self.extra(2)
            || first.site() != source.site()
            || self.arg(1)?.call() != "mate"
        {
            return None;
        }
        Some((first.arg(0)?.scalar()? + teeth.scalar()?) * source.arg(1)?.length()? / 2.)
    }

    pub(super) fn mesh_place(&self) -> Option<[PlannedTransform; 2]> {
        let distance = self.mesh_distance()?;
        let count = self.arg(1)?.arg(1)?.scalar()?;
        let even = (Formula::number(1.) + (Formula::degrees(180.) * count.clone()).cos()) / 2.;
        Some([
            PlannedTransform::RotateAxis {
                axis: CardinalAxis::PosZ,
                angle: Formula::degrees(180.) * even / count,
            },
            PlannedTransform::Translate([distance, Formula::mm(0.), Formula::mm(0.)]),
        ])
    }

    pub(super) fn spur(
        &self,
        names: &mut FeatureNames,
        steps: &mut Vec<PlannedFeature>,
    ) -> Option<FirstWork> {
        let (source, teeth, bore) = self.external()?;
        let height = source.arg(3)?.length()?.positive_length();
        let on = PlannedPlane::xy();
        let origin = StepOrigin::Authored;
        let count = teeth.scalar()?;
        let module = source.arg(1)?.length()?;
        let backlash = source.arg(2)?.length()?;
        let first = if super::sketch::is_zero(&backlash) {
            FirstWork::Mechanical(
                feruscad_files::parametric::PlannedMechanical::ExternalGear {
                    on: on.clone(),
                    module,
                    teeth: count,
                    thickness: height.clone(),
                    pressure_angle: Formula::degrees(20.),
                    clearance: Formula::number(0.25),
                },
            )
        } else {
            let fixed = Parameters::default();
            let m = fixed.value_of(&module).ok()?.value;
            let play = fixed.value_of(&backlash).ok()?.value;
            if play < 0. {
                return None;
            }
            let [lo, hi] = match teeth.kind {
                Kind::Whole(n) => [n, n],
                Kind::Integer(_, range) => range,
                _ => return None,
            };
            if lo < 4 || hi > 128 || hi - lo > 48 {
                return None;
            }
            let sketch = tooth(m, play, count.clone(), lo, hi)?;
            steps.push(PlannedFeature {
                name: names.identify(self, key("teeth"))?.0,
                origin,
                work: Work::Pattern(PlannedPattern::new(
                    PatternLayout::Circular {
                        count,
                        origin: std::array::from_fn(|_| Formula::mm(0.)),
                        axis: PlannedDirection::Cardinal(CardinalAxis::PosZ),
                        start_angle: Formula::degrees(0.),
                        step_angle: None,
                    },
                    PatternOp::Body,
                )),
            });
            FirstWork::Pad {
                on: on.clone(),
                sketch,
                height: height.clone(),
                origin,
            }
        };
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
                    tool: Operand::Prism { on, sketch, height },
                },
            });
        }
        Some(first)
    }
}

fn tooth(module: f64, play: f64, count: Formula, lo: i64, hi: i64) -> Option<PlannedSketch> {
    let mut sectors = vec![];
    for n in lo..=hi {
        let teeth = n as usize;
        let spec = GearSpec {
            flank_thinning: play / 2.,
            ..GearSpec::new(teeth, module)
        };
        let gear = GearGeometry::new(spec, GearKind::External).ok()?;
        let points = gear
            .outline(Tolerance::STANDARD)
            .ok()?
            .points(Tolerance::STANDARD)
            .ok()?;
        let width = points.len() / teeth;
        if width > 128 || width * teeth != points.len() {
            return None;
        }
        let weight = Formula::number(1.)
            - (count.clone() - Formula::number(n as f64))
                .abs()
                .min(Formula::number(1.));
        sectors.push((weight, points[..=width].to_vec()));
    }
    let width = sectors.iter().map(|(_, v)| v.len()).max()?;
    let mut segments = vec![];
    for i in 0..width {
        let coord = |axis: fn(V2) -> f64| {
            sectors
                .iter()
                .map(|(weight, v)| {
                    let extra = width - v.len();
                    let p = if i <= extra {
                        v[0] + (v[1] - v[0]) * (i as f64 / (extra + 1) as f64)
                    } else {
                        v[i - extra]
                    };
                    Formula::mm(axis(p)) * weight.clone()
                })
                .reduce(|a, b| a + b)
        };
        segments.push(PlannedSegment2d::LineTo {
            x: coord(|p| p.x)?,
            y: coord(|p| p.y)?,
        });
    }
    Sketch::default().finish(PlannedLoop::Profile2d(Box::new(PlannedProfile2d::Path {
        start: [Formula::mm(0.), Formula::mm(0.)],
        segments,
        closed: true,
    })))
}

// Component access must keep separate bodies and placements. The Wave 2E
// whole-train recipe joins everything, so use editable pads here instead.
impl super::Lower<'_> {
    // Resolve only inputs to the tooth sampler. Fixed let bindings are
    // allowed, but input defaults must never determine the cross section.
    pub(super) fn train_member(&mut self, node: &super::Value) -> Option<super::Value> {
        let train = node.arg(0)?;
        if train.call() != "planetary_gears" {
            return None;
        }
        let fixed = self.constants();
        let mut args = vec![node.clone()];
        for i in 3..=if train.arg(7).is_some() { 5 } else { 4 } {
            let q = fixed.value_of(&train.arg(i)?.length()?).ok()?;
            args.push(self.node(node.span, Kind::Scalar(Formula::fixed(q))));
        }
        Some(self.node(node.span, super::pattern::call("train_member", args)))
    }

    pub(super) fn planet_places(&mut self, node: &super::Value) -> Option<super::Value> {
        let n = node.arg(0)?.train(1.)?.planets;
        let mut places = Vec::new();
        for i in 0..n {
            let index = self.node(node.span, Kind::Whole(i as i64));
            places.push(self.node(
                node.span,
                super::pattern::call("planet_position", [node.clone(), index]),
            ));
        }
        Some(self.node(node.span, Kind::Items(places)))
    }
}

impl Node {
    fn rack_source(&self) -> Option<&Node> {
        let gear = self.arg(0)?;
        (matches!(self.call(), "rack" | "gear_drive")
            && !self.extra(3)
            && gear.call() == "gear"
            && !gear.extra(5))
        .then_some(gear)
    }

    fn train(&self, module: f64) -> Option<feruscad_kernel::PlanetarySpec> {
        use feruscad_kernel::{GearHand, PlanetarySpec, Teeth, ToothPlane};
        if self.call() != "planetary_gears"
            || self.extra(17)
            || [10, 11, 12, 14].into_iter().any(|i| self.arg(i).is_some())
            || self.arg(15).is_some_and(|x| x.call() != "InnerFeet")
            || self.arg(16).is_some_and(|x| x.call() != "Allowed")
        {
            return None;
        }
        let count = |i| self.arg(i)?.index().filter(|n| (2..=128).contains(n));
        let mut spec = PlanetarySpec::new(module, count(0)?, count(1)?, count(2)?);
        if let Some(plane) = self.arg(13) {
            if plane.call() != "Transverse" {
                return None;
            }
            spec.plane = ToothPlane::Transverse;
        }
        if let Some(lean) = self.arg(7) {
            if lean.call() != "Herringbone" || spec.plane != ToothPlane::Transverse {
                return None;
            }
            let hand = match lean.arg(1)?.call() {
                "Right" => GearHand::Right,
                "Left" => GearHand::Left,
                _ => return None,
            };
            spec.lean = Teeth::Herringbone {
                degrees: Parameters::default()
                    .value_of(&lean.arg(0)?.scalar()?)
                    .ok()?
                    .value,
                hand,
            };
        }
        Some(spec)
    }

    pub(super) fn planned_train(&self) -> Option<feruscad_files::parametric::PlannedTrain> {
        let spec = self.train(1.)?;
        if self.arg(7).is_some() {
            return None;
        }
        let bore = |i| match self.arg(i) {
            Some(b) => Some(Some(b.length()?)),
            None => Some(None),
        };
        Some(feruscad_files::parametric::PlannedTrain {
            sun: spec.sun_teeth,
            planet: spec.planet_teeth,
            planets: spec.planets,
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
        let d = self.arg(0)?;
        let layout = feruscad_kernel::planetary_layout(d.train(1.)?).ok()?;
        Some(if self.call() == "reduction" {
            Formula::number(layout.reduction())
        } else {
            d.arg(3)?.length()? * layout.center_distance()
        })
    }

    pub(super) fn drive_place(&self) -> Option<Vec<PlannedTransform>> {
        use feruscad_kernel::planetary_layout;
        let rotate = |a| PlannedTransform::RotateAxis {
            axis: CardinalAxis::PosZ,
            angle: Formula::degrees(a),
        };
        let d = self.arg(0)?;
        Some(match self.call() {
            "place" => {
                let g = d.rack_source()?;
                let m = g.arg(1)?.length()?;
                vec![PlannedTransform::Translate([
                    g.arg(0)?.scalar()? * m.clone() / 2.,
                    -m * std::f64::consts::PI * ((d.arg(1)?.index()? / 2) as f64),
                    Formula::mm(0.),
                ])]
            }
            "ring_place" => {
                let spec = d.train(1.)?;
                let layout = planetary_layout(spec).ok()?;
                vec![rotate(if spec.planet_teeth.is_multiple_of(2) {
                    180. / layout.ring_teeth() as f64
                } else {
                    0.
                })]
            }
            "planet_position" => {
                let train = d.arg(0)?;
                let layout = planetary_layout(train.train(1.)?).ok()?;
                let module = train.arg(3)?.length()?;
                let p = *layout.planet_placements().get(self.arg(1)?.index()?)?;
                vec![
                    rotate(p.degrees),
                    PlannedTransform::Translate(
                        [p.center.x, p.center.y, p.center.z].map(|v| module.clone() * v),
                    ),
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
        let (sketch, height) = match self.call() {
            "first" => return self.spur(names, steps),
            "second" => self.arg(0)?.rack_pad()?,
            "solid" => {
                let member = self.arg(0)?;
                if member.call() != "train_member" {
                    return None;
                }
                return member.train_work(names, steps);
            }
            _ => return None,
        };
        Some(FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height: height.positive_length(),
            origin: StepOrigin::Authored,
        })
    }

    // The straight rack in kernel::gear::rack is a prism. Its pitch line
    // is x=0 and the tooth centers lie half a pitch from each end.
    fn rack_pad(&self) -> Option<(PlannedSketch, Formula)> {
        let gear = self.rack_source()?;
        let n = self.arg(1)?.index().filter(|n| (2..=256).contains(n))?;
        let m = gear.arg(1)?.length()?.positive_length();
        let pitch = m.clone() * std::f64::consts::PI;
        let root = m.clone() * 1.25;
        let back = root.clone() + self.arg(2)?.length()?.positive_length();
        let half = pitch.clone() / 4. - gear.arg(2)?.length()? / 2.;
        let slope = Formula::degrees(20.).tan();
        let foot = half.clone() + root.clone() * slope.clone();
        let tip = (half - m.clone() * slope).positive_length();
        let end = pitch.clone() * n as f64;
        let mut points = vec![
            [back.clone(), Formula::mm(0.)],
            [back, end.clone()],
            [root.clone(), end.clone()],
        ];
        for i in 0..n {
            let y = end.clone() - pitch.clone() * (i as f64 + 0.5);
            points.extend([
                [root.clone(), y.clone() + foot.clone()],
                [-m.clone(), y.clone() + tip.clone()],
                [-m.clone(), y.clone() - tip.clone()],
                [root.clone(), y - foot.clone()],
            ]);
        }
        points.push([root, Formula::mm(0.)]);
        Some((
            Sketch::default().finish(super::profiles2d::contour(points)?)?,
            gear.arg(3)?.length()?,
        ))
    }

    fn train_work(
        &self,
        names: &mut FeatureNames,
        steps: &mut Vec<PlannedFeature>,
    ) -> Option<FirstWork> {
        use feruscad_kernel::{GivesWay, PlanetaryGearOptions, planetary_gear};
        let member = self.arg(0)?;
        let d = member.arg(0)?;
        let fixed = |i| {
            Some(
                Parameters::default()
                    .value_of(&self.arg(i)?.length()?)
                    .ok()?
                    .value,
            )
        };
        let spec = d.train(fixed(1)?)?;
        let height = d.arg(5)?.length()?.positive_length();
        let mut options = PlanetaryGearOptions::new(spec, 1.);
        options.backlash = fixed(2)?;
        if d.arg(15).is_some() {
            options.gives_way = GivesWay::InnerFeet
        }
        let train = planetary_gear(options).ok()?;
        let geometry = match member.call() {
            "sun" => train.sun.geometry,
            "planet" => train.planet.geometry,
            "ring" => train.ring.geometry,
            _ => return None,
        };
        // Keep circular lands as arcs. Loft pairing distinguishes arcs
        // and lines, so adjacent floors meet at the same tooth flank.
        let outline = geometry.outline(Tolerance::STANDARD).ok()?;
        let points = outline.points(Tolerance::STANDARD).ok()?;
        let xy = |p: V2| [Formula::mm(p.x), Formula::mm(p.y)];
        let mut segments = vec![];
        for curve in outline.curves() {
            use feruscad_kernel::Curve;
            let [x, y] = xy(curve.to_point());
            segments.push(match curve {
                Curve::Line { .. } => PlannedSegment2d::LineTo { x, y },
                Curve::Arc { .. } => PlannedSegment2d::ArcTo {
                    through: xy(curve.at(0.5)),
                    x,
                    y,
                },
                _ => return None,
            });
        }
        let teeth = PlannedLoop::Profile2d(Box::new(PlannedProfile2d::Path {
            start: xy(outline.curves().first()?.from_point()),
            segments,
            closed: true,
        }));
        let on = PlannedPlane::xy();
        let origin = StepOrigin::Authored;
        let pad = |sketch| FirstWork::Pad {
            on: on.clone(),
            sketch,
            height: height.clone(),
            origin,
        };
        let ring = member.call() == "ring";
        let wall = if ring {
            Some(Formula::mm(geometry.root_radius()) + d.arg(6)?.length()?.positive_length())
        } else if let Some(bore) = d.arg(if member.call() == "sun" { 8 } else { 9 }) {
            Some(bore.length()?.positive_length() / 2.)
        } else {
            None
        };
        let mut sketch = Sketch::default();
        let Some(radius) = wall else {
            let sketch = sketch.finish(teeth)?;
            return if d.arg(7).is_some() {
                Some(FirstWork::Shape(wound(
                    &geometry,
                    &points,
                    sketch,
                    fixed(3)?,
                    height,
                )?))
            } else {
                Some(pad(sketch))
            };
        };
        let circle = PlannedLoop::Circle {
            center: sketch.pin([Formula::mm(0.), Formula::mm(0.)]),
            radius,
        };
        if d.arg(7).is_none() {
            let (outer, hole) = if ring {
                (circle, teeth)
            } else {
                (teeth, circle)
            };
            return Some(pad(sketch.with_voids(outer, vec![hole])?));
        }
        let disk = sketch.finish(circle)?;
        let loft = wound(
            &geometry,
            &points,
            Sketch::default().finish(teeth)?,
            fixed(3)?,
            height.clone(),
        )?;
        let (first, tool) = if ring {
            (pad(disk), Operand::Shape(loft))
        } else {
            (
                FirstWork::Shape(loft),
                Operand::Prism {
                    on,
                    sketch: disk,
                    height,
                },
            )
        };
        steps.push(PlannedFeature {
            name: names.identify(self, key("gear_cut"))?.0,
            origin,
            work: Work::Boolean {
                op: Boolean::Cut,
                tool,
            },
        });
        Some(first)
    }
}

// Match GearGeometry::wound_teeth. The number of stations depends on
// thickness, so reject a variable thickness before building these sections.
fn wound(
    g: &GearGeometry,
    points: &[V2],
    sketch: PlannedSketch,
    thickness: f64,
    height: Formula,
) -> Option<feruscad_files::parametric::PlannedShape> {
    use feruscad_files::parametric::{PlannedSection, PlannedShape};
    use feruscad_kernel::{GearHand, Teeth};
    let Teeth::Herringbone { degrees, hand } = g.spec().lean else {
        return None;
    };
    let angle = degrees * std::f64::consts::PI / 180.;
    let twist = thickness / 2.
        * feruscad_trig::tan(if hand == GearHand::Right {
            angle
        } else {
            -angle
        })
        / g.pitch_radius();
    let mut longest = 0f64;
    let mut widest = 0f64;
    for (i, p) in points.iter().enumerate() {
        longest = longest.max((*p - points[(i + 1) % points.len()]).len());
        widest = widest.max(p.len());
    }
    let step = (2. * feruscad_trig::acos(1. - 0.01 / widest)).min(8f64.to_radians());
    let n = (longest * twist.abs() / 0.04)
        .ceil()
        .max((8. * twist.abs() / g.tooth_pitch()).ceil())
        .max((twist.abs() / step - 1e-9).ceil()) as usize;
    if n == 0 || n > 64 || n * points.len() > 50000 {
        return None;
    }
    let sections = (0..=2 * n)
        .map(|k| {
            let t = k as f64 / n as f64;
            let a = twist * t.min(2. - t);
            let zero = Formula::mm(0.);
            let x = PlannedDirection::Vector([
                Formula::mm(feruscad_trig::cos(a)),
                Formula::mm(feruscad_trig::sin(a)),
                zero.clone(),
            ]);
            let on = PlannedPlane::facing(
                [zero.clone(), zero, height.clone() / 2. * t],
                PlannedDirection::Cardinal(CardinalAxis::PosZ),
            )
            .with_x(x);
            PlannedSection {
                on,
                sketch: sketch.clone(),
            }
        })
        .collect();
    Some(PlannedShape::Loft { sections })
}
