//! Closed drawings share the sketch's point and constraint namespace.
use super::{Kind, Node, sketch::Sketch};
use feruscad_files::parametric::{
    Formula, PlannedCornerJoin, PlannedLoop, PlannedProfile2d as Profile,
    PlannedSegment2d as Segment, ProfileBoolOp,
};

fn point(shape: &Node, index: usize) -> Option<[Formula; 2]> {
    match shape.arg(index) {
        Some(p) => p.coords(),
        None => Some([Formula::mm(0.), Formula::mm(0.)]),
    }
}

// For a line followed by a tangent arc, the signed sagitta is
// half the chord times tan(half the angle from the line to the chord).
fn tangent(pen: &Node) -> Option<Segment> {
    let line = pen.arg(0)?;
    if !matches!(line.call(), "line" | "line_to") {
        return None;
    }
    let prior = line.arg(0)?;
    let [a, b] = prior
        .arg(match prior.call() {
            "path" => 0,
            "line" | "line_to" | "tangent_arc" => 1,
            "arc" | "arc_to" => 2,
            _ => return None,
        })?
        .coords()?;
    let [u, v] = line.arg(1)?.coords()?;
    let [x, y] = pen.arg(1)?.coords()?;
    let (dx, dy) = (x.clone() - u.clone(), y.clone() - v.clone());
    let (hx, hy) = (u.clone() - a, v.clone() - b);
    let norm = |x: &Formula, y: &Formula| (x.clone().squared() + y.clone().squared()).sqrt();
    let cross = hx.clone() * dy.clone() - hy.clone() * dx.clone();
    let product = norm(&hx, &hy) * norm(&dx, &dy);
    let dot = hx * dx.clone() + hy * dy.clone();
    let t = cross / (product + dot);
    let through = [
        (u + x.clone() + dy * t.clone()) / 2.,
        (v + y.clone() - dx * t) / 2.,
    ];
    through
        .iter()
        .all(super::expand::fits)
        .then_some(Segment::ArcTo { through, x, y })
}

fn path(mut pen: &Node) -> Option<Profile> {
    let mut segments = vec![];
    while pen.call() != "path" {
        segments.push(match pen.call() {
            "tangent_arc" => tangent(pen)?,
            "line" | "line_to" => {
                let [x, y] = pen.arg(1)?.coords()?;
                Segment::LineTo { x, y }
            }
            "arc" | "arc_to" => {
                let [x, y] = pen.arg(2)?.coords()?;
                Segment::ArcTo {
                    through: pen.arg(1)?.coords()?,
                    x,
                    y,
                }
            }
            _ => return None,
        });
        pen = pen.arg(0)?;
    }
    segments.reverse();
    Some(Profile::Path {
        start: pen.arg(0)?.coords()?,
        segments,
        closed: true,
    })
}

// Two corners can consume an entire side (e.g. the phone stand rail).
// Only an identity independent of the nominal input values permits this.
pub(super) fn capsule(shape: &Node) -> Option<Profile> {
    let [x, y] = point(shape, 3)?;
    let w = shape.arg(0)?.length()?;
    let h = shape.arg(1)?.length()?;
    let r = shape.arg(2)?.length()?.positive_length();
    let radius = shape.arg(2)?.length()?;
    let diameter = radius.clone() * 2.;
    // Helpers commonly pass the narrow side as either 2 * r or r * 2.
    let equal = |side: &Formula| {
        *side == Formula::number(2.) * radius.clone()
            || super::sketch::is_zero(&(side.clone() - diameter.clone()))
    };
    let (dx, dy, vertical) = match (equal(&w), equal(&h)) {
        (true, false) => (Formula::mm(0.), (h - diameter).positive_length() / 2., true),
        (false, true) => (
            (w - diameter).positive_length() / 2.,
            Formula::mm(0.),
            false,
        ),
        _ => return None,
    };
    // Preserve all four quarter arcs: a pair of semicircles can facet differently.
    let mut segments = Vec::with_capacity(6);
    let start = [x.clone() - dx.clone(), y.clone() - dy.clone() - r.clone()];
    for (i, (sx, sy)) in [(1., -1.), (1., 1.), (-1., 1.), (-1., -1.)]
        .into_iter()
        .enumerate()
    {
        let cx = x.clone() + dx.clone() * sx;
        let cy = y.clone() + dy.clone() * sy;
        let at = |degrees| {
            let a = Formula::degrees(degrees);
            [
                cx.clone() + r.clone() * a.clone().cos(),
                cy.clone() + r.clone() * a.sin(),
            ]
        };
        let end = 90. * i as f64;
        if (i % 2 == 1) == vertical {
            let [x, y] = at(end - 90.);
            segments.push(Segment::LineTo { x, y });
        }
        let [x, y] = at(end);
        segments.push(Segment::ArcTo {
            through: at(end - 45.),
            x,
            y,
        });
    }
    Some(Profile::Path {
        start,
        segments,
        closed: true,
    })
}

fn regular(shape: &Node) -> Option<Profile> {
    let sides = shape.arg(0)?.scalar()?;
    let size = shape.arg(1)?.length()?;
    let (center, radius, rotation) = if shape.call() == "regular" {
        // The SDK starts half a side past -Y and measures across flats.
        let half = Formula::degrees(180.) / sides.clone();
        (
            point(shape, 2)?,
            size / 2. / half.clone().cos(),
            half - Formula::degrees(180.),
        )
    } else {
        let rotation = match shape.arg(2) {
            Some(a) => a.scalar()?,
            None => Formula::degrees(0.),
        };
        (point(shape, 3)?, size, rotation)
    };
    Some(Profile::RegularPolygon {
        center,
        radius,
        sides,
        rotation,
    })
}

impl Sketch {
    pub(super) fn profile(&mut self, shape: &Node) -> Option<PlannedLoop> {
        // Bound expansion of shared let bindings before cloning their trees.
        self.lower_profile(shape, 0, &mut 1024)
    }

    fn lower_profile(
        &mut self,
        shape: &Node,
        depth: usize,
        remaining: &mut usize,
    ) -> Option<PlannedLoop> {
        *remaining = remaining.checked_sub(1)?;
        if depth >= 32 {
            return None;
        }
        let mut operand = |i| {
            let outline = self.lower_profile(shape.arg(i)?, depth + 1, remaining)?;
            Some(match outline {
                PlannedLoop::Profile2d(p) => p,
                other => Box::new(Profile::Loop(Box::new(other))),
            })
        };
        let profile = match shape.call() {
            "drawing" => return self.lower_profile(shape.arg(0)?, depth + 1, remaining),
            "moved" => {
                let mut base = shape.arg(0)?;
                if base.call() == "drawing" {
                    base = base.arg(0)?;
                }
                if !matches!(
                    base.call(),
                    "rectangle" | "rounded_rectangle" | "circle" | "ellipse"
                ) {
                    return None;
                }
                return self.primitive(base, Some(shape.arg(1)?.coords()?));
            }
            "turned" => {
                let base = shape.arg(0)?;
                if !matches!(base.call(), "regular" | "regular_polygon") {
                    return None;
                }
                let mut polygon = regular(base)?;
                let Profile::RegularPolygon {
                    center: [x, y],
                    rotation,
                    ..
                } = &mut polygon
                else {
                    return None;
                };
                let turn = shape.arg(1)?.scalar()?;
                let (sin, cos) = (turn.clone().sin(), turn.clone().cos());
                (*x, *y) = (
                    x.clone() * cos.clone() - y.clone() * sin.clone(),
                    x.clone() * sin + y.clone() * cos,
                );
                *rotation = rotation.clone() + turn;
                polygon
            }
            "rounded_rectangle" => match capsule(shape) {
                Some(profile) => profile,
                None => return self.primitive(shape, None),
            },
            "close" => path(shape.arg(0)?)?,
            "slot" => Profile::Slot {
                from: shape.arg(0)?.coords()?,
                to: shape.arg(1)?.coords()?,
                width: shape.arg(2)?.length()?,
            },
            "regular" | "regular_polygon" => regular(shape)?,
            "join" | "cut" | "common" => Profile::Boolean {
                op: match shape.call() {
                    "join" => ProfileBoolOp::Union,
                    "cut" => ProfileBoolOp::Difference,
                    _ => ProfileBoolOp::Intersection,
                },
                left: operand(0)?,
                right: operand(1)?,
            },
            "offset" => Profile::Offset {
                base: operand(0)?,
                distance: shape.arg(1)?.length()?,
                join: match shape.arg(2).map(Node::call) {
                    None | Some("Round") => PlannedCornerJoin::Round,
                    Some("Miter") => PlannedCornerJoin::Miter,
                    Some("Bevel") => PlannedCornerJoin::Bevel,
                    _ => return None,
                },
            },
            _ => return self.primitive(shape, None),
        };
        Some(PlannedLoop::Profile2d(Box::new(profile)))
    }
}

impl super::Lower<'_> {
    // On an unmodified box the selected top face and its center have
    // closed-form coordinates. Other finders require topology on rebuild.
    pub(super) fn face_tool(&mut self, call: &super::Value) -> Option<super::Value> {
        use super::{CardinalAxis, PlannedDirection, Resolved, Value};
        let stock = call.argument(0)?.value.clone();
        let finder = call.arg(1)?;
        if stock.call() != "box"
            || finder.call() != "facing"
            || finder.extra(2)
            || finder.arg(0)?.call() != "faces"
            || finder.arg(0)?.extra(0)
            || finder.arg(1)?.direction()? != PlannedDirection::Cardinal(CardinalAxis::PosZ)
        {
            return None;
        }
        let span = call.span;
        let arg = |value: Value| {
            Some(Resolved {
                written: value.span,
                value,
            })
        };
        let [x, y, z] = stock.arg(3)?.coords()?;
        let top = z + stock.arg(2)?.length()? / 2.;
        let size = call.arg(3)?.length()?.positive_length();
        // Match the machining kernel's overlap for native (non-file) stock.
        let overlap = Formula::mm(1e-6);
        let (op, bottom) = match call.call() {
            "boss" => ("join", top - overlap.clone()),
            "pocket" => ("cut", top - size.clone()),
            _ => return None,
        };
        let coords = [x, y, bottom].map(|f| self.node(span, Kind::Scalar(f)));
        let origin = self.node(span, Kind::Items(coords.into()));
        let plane = self.node(
            span,
            Kind::Call(
                "plane",
                vec![arg(origin), arg(finder.argument(1)?.value.clone())],
            ),
        );
        let height = self.node(span, Kind::Scalar(size + overlap));
        let drawing = call.argument(2)?.value.clone();
        let tool = self.node(
            span,
            Kind::Call("extrude", vec![arg(drawing), arg(height), arg(plane)]),
        );
        Some(self.node(span, Kind::Call(op, vec![arg(stock), arg(tool)])))
    }
}
