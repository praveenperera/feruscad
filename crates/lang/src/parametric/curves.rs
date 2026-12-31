//! Curved outlines, prisms with turned drawings, and sweeps along composite wires
use super::freeform_topo::{far, long, or_usual, way};
use super::{Binary, Formula, Kind, Lower, Node, PlannedDirection, Resolved, Span, Value};
use feruscad_files::parametric::solid_op::{Station, StationChange, StationWall};
use feruscad_files::parametric::terms::{Distance, Number, Outline};
use feruscad_files::parametric::{
    Boolean, CurvedOutline, Operand, PathStroke, PlannedPlane, PlannedSolid, SolidOp,
};

/// A place along a wire as a share of its length, which no formula gives
///
/// The call holds a share, a run in millimetres, and the wire
struct Along {
    share: Formula,
    run: Formula,
    wire: Resolved,
}

fn along(node: &Node) -> Option<Along> {
    if node.call() != "along" {
        return None;
    }
    Some(Along {
        share: node.arg(0)?.scalar()?,
        run: node.arg(1)?.length()?,
        wire: node.argument(2)?.clone(),
    })
}

fn is_wire(node: &Node) -> bool {
    matches!(
        node.call(),
        "joined_wires" | "wire" | "wire_through" | "wire_arc" | "wire_tangent_arc"
    )
}

impl Node {
    /// Whether it follows from the length of a wire, which only a rebuild measures
    pub(super) fn is_along_wire(&self) -> bool {
        self.call() == "along" || self.call() == "length" && self.arg(0).is_some_and(is_wire)
    }

    pub(super) fn strokes(&self) -> Option<CurvedOutline> {
        let mut pen = self;
        if pen.call() == "close" {
            pen = pen.arg(0)?;
        }
        let mut strokes = vec![];
        while pen.call() != "path" {
            strokes.push(match pen.call() {
                "line" | "line_to" => PathStroke::Line(pen.arg(1)?.coords()?),
                "arc" | "arc_to" => PathStroke::Arc {
                    through: pen.arg(1)?.coords()?,
                    to: pen.arg(2)?.coords()?,
                },
                "tangent_arc" => PathStroke::TangentArc(pen.arg(1)?.coords()?),
                "curve" => PathStroke::Curve {
                    leave: pen.arg(1)?.coords()?,
                    arrive: pen.arg(2)?.coords()?,
                    to: pen.arg(3)?.coords()?,
                },
                "round" => PathStroke::Round(pen.arg(1)?.length()?),
                _ => return None,
            });
            pen = pen.arg(0)?;
        }
        strokes.reverse();
        CurvedOutline::new(pen.arg(0)?.coords()?, strokes).ok()
    }

    /// Outlines that change along a wire
    pub(super) fn station_sweep(&self) -> Option<PlannedSolid> {
        let path = self.arg(1)?;
        // the frame, the twist and the size have no field
        if self.arg(3).is_some() || self.arg(5).is_some() || self.arg(6).is_some() || self.extra(8)
        {
            return None;
        }
        let stations = self.arg(0)?.items()?.iter().map(|stop| {
            if stop.call() != "drawing_at" {
                return None;
            }
            let at = stop.arg(0)?;
            let (share, run) = match along(at) {
                Some(own) if own.wire.value.site() == path.site() => (own.share, own.run),
                Some(_) => return None,
                None => (at.scalar()?, Formula::mm(0.)),
            };
            let drawing = stop.arg(1)?;
            let outline = match drawing.strokes() {
                Some(own) => own.into(),
                None => drawing.outline()?,
            };
            Some(Station {
                share: Number(share),
                run: Distance(run),
                outline: Outline(outline),
            })
        });
        Some(SolidOp::SweepBetween {
            stations: stations.collect::<Option<_>>()?,
            path: path.wiring()?,
            change: match self.arg(2) {
                None => StationChange::Smooth { bulge: None },
                Some(change) => match change.call() {
                    "Smooth" => StationChange::Smooth {
                        bulge: or_usual(change.arg(0), |own| far(own).map(Some), || None)?,
                    },
                    "Straight" => StationChange::Straight {},
                    "Eased" => StationChange::Eased {},
                    _ => return None,
                },
            },
            up: or_usual(self.arg(4), |own| way(own).map(Some), || None)?,
            wall: match self.arg(7) {
                None => StationWall::Solid {},
                Some(wall) => match wall.call() {
                    "Solid" => StationWall::Solid {},
                    "Inside" => StationWall::Inside {
                        wall: long(wall.arg(0)?)?,
                    },
                    "Outside" => StationWall::Outside {
                        wall: long(wall.arg(0)?)?,
                    },
                    _ => return None,
                },
            },
        })
    }

    /// The tools of one list, from nested booleans that `boolean_list` made
    ///
    /// Only that function writes a call where its first argument is written
    pub(super) fn listed_tools(&self) -> Option<(Boolean, &Node, Vec<&Node>)> {
        let op = match self.call() {
            "cut" => Boolean::Cut,
            "join" => Boolean::Join,
            _ => return None,
        };
        let mut base = self;
        let mut tools = vec![];
        loop {
            tools.push(base.arg(1)?);
            let below = base.argument(0)?;
            let is_listed = below.value.call() == self.call()
                && below.value.span == self.span
                && below.written == self.span;
            base = &below.value;
            if !is_listed {
                break;
            }
        }
        tools.reverse();
        (tools.len() > 1).then_some((op, base, tools))
    }

    /// A prism whose drawing is turned in its plane, which is the same as a turned plane
    pub(super) fn turned_prism(&self) -> Option<Operand> {
        if self.call() != "extrude" || self.extra(3) {
            return None;
        }
        let zero = || Formula::mm(0.);
        let (mut angle, mut shift) = (Formula::degrees(0.), [zero(), zero()]);
        let mut drawing = self.arg(0)?;
        loop {
            match drawing.call() {
                "drawing" => {}
                "turned" => angle = angle + drawing.arg(1)?.scalar()?,
                "moved" => {
                    let [x, y] = drawing.arg(1)?.coords::<2>()?;
                    let (sin, cos) = (angle.clone().sin(), angle.clone().cos());
                    let [dx, dy] = shift;
                    shift = [
                        dx + x.clone() * cos.clone() - y.clone() * sin.clone(),
                        dy + x * sin + y * cos,
                    ];
                }
                _ => break,
            }
            drawing = drawing.arg(0)?;
        }
        let on = match self.arg(2) {
            Some(on) => on.plane()?,
            None => PlannedPlane::xy(),
        };
        let (mut origin, normal, x) = super::sketch::plane_parts(on);
        let [i, j, _] = super::shapes::sketch_axes(&normal).filter(|_| x.is_none())?;
        let [dx, dy] = shift;
        origin[i] = origin[i].clone() + dx;
        origin[j] = origin[j].clone() + dy;
        let mut along = [zero(), zero(), zero()];
        along[i] = Formula::mm(1.) * angle.clone().cos();
        along[j] = Formula::mm(1.) * angle.sin();
        Some(Operand::Prism {
            on: PlannedPlane::facing(origin, normal).with_x(PlannedDirection::Vector(along)),
            sketch: drawing.profile_sketch()?,
            height: self.arg(1)?.length()?,
        })
    }
}

impl Lower<'_> {
    /// A place along a wire from numbers and lengths over the length of that wire
    pub(super) fn along(&mut self, span: Span, [a, b]: [&Value; 2], op: Binary) -> Option<Kind> {
        let zero = || Formula::mm(0.);
        let made = match (op, along(a), along(b)) {
            (Binary::Divide, None, None) if b.is_along_wire() => Along {
                share: Formula::number(0.),
                run: a.length()?,
                wire: b.argument(0)?.clone(),
            },
            (Binary::Add, Some(own), None) => Along {
                share: own.share + b.scalar()?,
                ..own
            },
            (Binary::Subtract, Some(own), None) => Along {
                share: own.share - b.scalar()?,
                ..own
            },
            (Binary::Add, None, Some(own)) => Along {
                share: a.scalar()? + own.share,
                ..own
            },
            (Binary::Subtract, None, Some(own)) => Along {
                share: a.scalar()? - own.share,
                run: zero() - own.run,
                wire: own.wire,
            },
            (Binary::Multiply, Some(own), None) | (Binary::Multiply, None, Some(own)) => {
                let by = if a.call() == "along" { b } else { a }.scalar()?;
                Along {
                    share: own.share * by.clone(),
                    run: own.run * by,
                    wire: own.wire,
                }
            }
            _ => return None,
        };
        let share = self.node(span, Kind::Scalar(made.share));
        let run = self.node(span, Kind::Scalar(made.run));
        Some(Kind::Call(
            "along",
            vec![
                super::seams::arg(share),
                super::seams::arg(run),
                Some(made.wire),
            ],
        ))
    }
}
