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
