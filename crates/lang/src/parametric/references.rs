//! Standard hardware as revolved profiles and extrusions at the authored seats.
use super::{
    CardinalAxis, Formula, Kind, Lower, Node, Parameters, PlannedDirection, Value, key,
    sketch::Sketch, solid::FeatureNames,
};
use feruscad::{Fastener, FastenerKind, MetricSize, NemaFrame, NemaMotor, mm};
use feruscad_files::parametric::{
    Boolean, FirstWork, Operand, PlannedFeature, PlannedLoop, PlannedPlane, PlannedProfile2d,
    PlannedSegment2d, PlannedShape, PlannedTransform, StepOrigin, Work,
};
use feruscad_kernel::PlaneName;

fn turned(corners: &[(f64, f64)], cap: Option<(f64, f64)>) -> Option<PlannedShape> {
    let line = |&(r, z): &(f64, f64)| PlannedSegment2d::LineTo {
        x: Formula::mm(r),
        y: Formula::mm(z),
    };
    let (&(r, z), rest) = corners.split_first()?;
    let mut segments: Vec<_> = rest.iter().map(line).collect();
    if let Some((radius, height)) = cap {
        let ball = (radius * radius + height * height) / (2. * height);
        let mid = radius / 2.;
        let rise = (ball * ball - mid * mid).sqrt() - (ball - height);
        segments.push(PlannedSegment2d::ArcTo {
            through: [Formula::mm(mid), Formula::mm(rise)],
            x: Formula::mm(0.),
            y: Formula::mm(height),
        });
    }
    let path = PlannedProfile2d::Path {
        start: [Formula::mm(r), Formula::mm(z)],
        segments,
        closed: true,
    };
    Some(PlannedShape::Revolve {
        on: PlannedPlane::canonical(PlaneName::Xz),
        sketch: Sketch::default().finish(PlannedLoop::Profile2d(Box::new(path)))?,
        axis_origin: [Formula::mm(0.), Formula::mm(0.)],
        axis_dir: [Formula::number(0.), Formula::number(1.)],
        angle: Formula::degrees(360.),
    })
}

impl Node {
    fn screw(&self) -> Option<Fastener> {
        if self.call() != "screw" || self.extra(3) {
            return None;
        }
        let kind = match self.arg(0)?.call() {
            "SocketHeadCap" => FastenerKind::SocketHeadCap,
            "ButtonHead" => FastenerKind::ButtonHead,
            "HexBolt" => FastenerKind::HexBolt,
            "Countersunk" => FastenerKind::Countersunk,
            _ => return None,
        };
        let size = match self.arg(1)?.call() {
            "M2" => MetricSize::M2,
            "M2_5" => MetricSize::M2_5,
            "M3" => MetricSize::M3,
            "M4" => MetricSize::M4,
            "M5" => MetricSize::M5,
            "M6" => MetricSize::M6,
            "M8" => MetricSize::M8,
            "M10" => MetricSize::M10,
            _ => return None,
        };
        let length = Parameters::default()
            .value_of(&self.arg(2)?.length()?)
            .ok()?;
        Fastener::new(kind, size, mm(length.value)).ok()
    }

    fn motor(&self) -> Option<NemaMotor> {
        if self.call() != "nema_motor" || self.extra(1) {
            return None;
        }
        Some(NemaMotor::new(match self.arg(0)?.call() {
            "Nema14" => NemaFrame::Nema14,
            "Nema17" => NemaFrame::Nema17,
            "Nema23" => NemaFrame::Nema23,
            _ => return None,
        }))
    }

    pub(super) fn screw_place(&self) -> Option<Vec<PlannedTransform>> {
        use CardinalAxis::*;
        self.arg(0)?.screw()?;
        let PlannedDirection::Cardinal(into) = self.arg(2)?.direction()? else {
            return None;
        };
        let mut steps = vec![];
        let mut turn = |axis, angle| {
            steps.push(PlannedTransform::RotateAxis {
                axis,
                angle: Formula::degrees(angle),
            })
        };
        match into {
            NegZ => (),
            PosZ => turn(PosX, 180.),
            _ => {
                turn(PosX, 90.);
                match into {
                    NegX => turn(PosZ, 90.),
                    PosX => turn(PosZ, -90.),
                    NegY => turn(PosZ, 180.),
                    _ => (),
                }
            }
        }
        steps.push(PlannedTransform::Translate(self.arg(1)?.coords()?));
        Some(steps)
    }

    pub(super) fn hardware(
        &self,
        names: &mut FeatureNames,
        steps: &mut Vec<PlannedFeature>,
    ) -> Option<FirstWork> {
        if self.call() != "solid" || self.extra(1) {
            return None;
        }
        let mut feature = |label: &str, op, tool| {
            steps.push(PlannedFeature {
                name: names.identify(self, key(label))?.0,
                origin: StepOrigin::Authored,
                work: Work::Boolean { op, tool },
            });
            Some(())
        };
        let item = self.arg(0)?;
        if let Some(motor) = item.motor() {
            let width = motor.width().in_mm() / 2.;
            let depth = motor.body_length.in_mm();
            let pilot = motor.pilot_diameter().in_mm() / 2.;
            let high = motor.pilot_height().in_mm();
            let shaft = motor.shaft_diameter().in_mm() / 2.;
            let length = motor.shaft_length.in_mm();
            let face = turned(
                &[
                    (0., -depth / 2.),
                    (pilot, -depth / 2.),
                    (pilot, high),
                    (shaft, high),
                    (shaft, length),
                    (0., length),
                ],
                None,
            )?;
            feature("shaft", Boolean::Join, Operand::Shape(face))?;
            let bore = motor.screw_depth().in_mm().min(depth / 2.);
            for point in motor.screw_places() {
                let mut sketch = Sketch::default();
                let center = sketch.pin([Formula::fixed(point.x), Formula::fixed(point.y)]);
                let radius = Formula::fixed(motor.screw().diameter() * 0.5);
                feature(
                    "mount",
                    Boolean::Cut,
                    Operand::Prism {
                        on: PlannedPlane::xy_offset(Formula::mm(-bore)),
                        sketch: sketch.finish(PlannedLoop::Circle { center, radius })?,
                        height: Formula::mm(bore + 1.),
                    },
                )?;
            }
            let mut stock = Sketch::default();
            let corners = [
                [-width, -width],
                [width, -width],
                [width, width],
                [-width, width],
            ]
            .map(|p| stock.pin(p.map(Formula::mm)));
            return Some(FirstWork::Pad {
                on: PlannedPlane::xy_offset(Formula::mm(-depth)),
                sketch: stock.finish(PlannedLoop::Polygon(corners.into()))?,
                height: Formula::mm(depth),
                origin: StepOrigin::Authored,
            });
        }
        let screw = item.screw()?;
        let head = screw.head();
        let wide = head.diameter.in_mm() / 2.;
        let high = head.height.in_mm();
        let shank = screw.size().diameter().in_mm() / 2.;
        let low = -screw.length().in_mm();
        let hex = |from: f64, to: f64| {
            let section = PlannedProfile2d::RegularPolygon {
                center: [Formula::mm(0.), Formula::mm(0.)],
                radius: Formula::fixed(head.across_flats) / 2. / Formula::degrees(30.).cos(),
                sides: Formula::number(6.),
                rotation: Formula::degrees(-150.),
            };
            Some(Operand::Prism {
                on: PlannedPlane::xy_offset(Formula::mm(from)),
                sketch: Sketch::default().finish(PlannedLoop::Profile2d(Box::new(section)))?,
                height: Formula::mm(to - from),
            })
        };
        let stock = match screw.kind() {
            FastenerKind::SocketHeadCap => turned(
                &[
                    (0., low),
                    (shank, low),
                    (shank, 0.),
                    (wide, 0.),
                    (wide, high),
                    (0., high),
                ],
                None,
            )?,
            FastenerKind::ButtonHead => turned(
                &[(0., low), (shank, low), (shank, 0.), (wide, 0.)],
                Some((wide, high)),
            )?,
            FastenerKind::HexBolt => {
                feature("head", Boolean::Join, hex(0., high)?)?;
                turned(
                    &[(0., low), (shank, low), (shank, high / 2.), (0., high / 2.)],
                    None,
                )?
            }
            FastenerKind::Countersunk => turned(
                &[
                    (0., low),
                    (shank, low),
                    (shank, shank - wide),
                    (wide, 0.),
                    (0., 0.),
                ],
                None,
            )?,
        };
        if let Some(depth) = head.socket_depth {
            let top = if screw.kind() == FastenerKind::Countersunk {
                0.
            } else {
                high
            };
            feature("socket", Boolean::Cut, hex(top - depth.in_mm(), top + 1.)?)?;
        }
        Some(FirstWork::Shape(stock))
    }
}

impl Lower<'_> {
    pub(super) fn motor_seats(&mut self, node: &Node) -> Option<Value> {
        let points = node
            .arg(0)?
            .motor()?
            .screw_places()
            .into_iter()
            .map(|p| {
                let pair =
                    [p.x, p.y].map(|q| self.node(node.span, Kind::Scalar(Formula::fixed(q))));
                self.node(node.span, Kind::Items(pair.into()))
            })
            .collect();
        Some(self.node(node.span, Kind::Items(points)))
    }
}
