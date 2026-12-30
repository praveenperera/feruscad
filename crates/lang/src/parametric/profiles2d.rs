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

fn line_end(segment: &Segment) -> Option<[Formula; 2]> {
    let Segment::LineTo { x, y } = segment else {
        return None;
    };
    Some([x.clone(), y.clone()])
}

fn round_corner(start: &[Formula; 2], segments: &mut Vec<Segment>, radius: Formula) -> Option<()> {
    let last = segments.pop()?;
    let end = line_end(&last)?;
    let corner = line_end(&segments.pop()?)?;
    let before = match segments.last() {
        None => start.clone(),
        Some(Segment::ArcTo { x, y, .. }) => [x.clone(), y.clone()],
        Some(s) => line_end(s)?,
    };
    let unit = |point: [Formula; 2]| {
        let [x, y] = std::array::from_fn(|i| point[i].clone() - corner[i].clone());
        let length = (x.clone().squared() + y.clone().squared()).sqrt();
        [x / length.clone(), y / length]
    };
    let a = unit(before);
    let b = unit(end);
    let dot = a[0].clone() * b[0].clone() + a[1].clone() * b[1].clone();
    let cross = (a[0].clone() * b[1].clone() - a[1].clone() * b[0].clone()).abs();
    let distance = radius.clone() * (Formula::number(1.) + dot.clone()) / cross;
    let tangent = |v: [Formula; 2]| {
        std::array::from_fn(|i| corner[i].clone() + v[i].clone() * distance.clone())
    };
    let [x, y] = tangent(a.clone());
    let scale = radius.clone() / (Formula::number(1.) - dot.clone())
        - radius / ((Formula::number(1.) + dot) * 2.).sqrt();
    let through =
        std::array::from_fn(|i| corner[i].clone() + (a[i].clone() + b[i].clone()) * scale.clone());
    if !through.iter().all(super::expand::fits) {
        return None;
    }
    segments.push(Segment::LineTo { x, y });
    let [x, y] = tangent(b);
    segments.push(Segment::ArcTo { through, x, y });
    segments.push(last);
    Some(())
}

pub(super) fn path(mut pen: &Node) -> Option<Profile> {
    let mut actions = vec![];
    while pen.call() != "path" {
        actions.push(pen);
        pen = pen.arg(0)?;
    }
    let start = pen.arg(0)?.coords()?;
    let mut segments = vec![];
    for pen in actions.into_iter().rev() {
        if pen.call() == "round" {
            round_corner(
                &start,
                &mut segments,
                pen.arg(1)?.length()?.positive_length(),
            )?;
            continue;
        }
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
    }
    Some(Profile::Path {
        start,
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

    fn rotated(
        &mut self,
        shape: &Node,
        angle: Formula,
        depth: usize,
        remaining: &mut usize,
    ) -> Option<PlannedLoop> {
        *remaining = remaining.checked_sub(1)?;
        if depth >= 32 {
            return None;
        }
        let rotate = |[x, y]: [Formula; 2]| {
            [
                x.clone() * angle.clone().cos() - y.clone() * angle.clone().sin(),
                x * angle.clone().sin() + y * angle.clone().cos(),
            ]
        };
        Some(match shape.call() {
            "circle" => PlannedLoop::Circle {
                center: self.pin(rotate(point(shape, 1)?)),
                radius: shape.arg(0)?.length()?,
            },
            "rectangle" => {
                let [x, y] = point(shape, 2)?;
                let dx = shape.arg(0)?.length()?.positive_length() / 2.;
                let dy = shape.arg(1)?.length()?.positive_length() / 2.;
                PlannedLoop::Polygon(
                    [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
                        .into_iter()
                        .map(|(i, j)| {
                            self.pin(rotate([
                                x.clone() + dx.clone() * i,
                                y.clone() + dy.clone() * j,
                            ]))
                        })
                        .collect(),
                )
            }
            "join" | "cut" | "common" => {
                let mut operand = |i| {
                    Some(Box::new(Profile::Loop(Box::new(self.rotated(
                        shape.arg(i)?,
                        angle.clone(),
                        depth + 1,
                        remaining,
                    )?))))
                };
                PlannedLoop::Profile2d(Box::new(Profile::Boolean {
                    op: match shape.call() {
                        "join" => ProfileBoolOp::Union,
                        "cut" => ProfileBoolOp::Difference,
                        _ => ProfileBoolOp::Intersection,
                    },
                    left: operand(0)?,
                    right: operand(1)?,
                }))
            }
            _ => return None,
        })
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
                if matches!(base.call(), "regular" | "regular_polygon" | "turned") {
                    let PlannedLoop::Profile2d(mut polygon) =
                        self.lower_profile(base, depth + 1, remaining)?
                    else {
                        return None;
                    };
                    let Profile::RegularPolygon { center, .. } = polygon.as_mut() else {
                        return None;
                    };
                    let [dx, dy] = shape.arg(1)?.coords()?;
                    center[0] = center[0].clone() + dx;
                    center[1] = center[1].clone() + dy;
                    return Some(PlannedLoop::Profile2d(polygon));
                }
                if base.call() == "offset" && base.arg(0)?.call() == "polygon" && !base.extra(2) {
                    let polygon = self.primitive(base.arg(0)?, Some(shape.arg(1)?.coords()?))?;
                    return Some(PlannedLoop::Profile2d(Box::new(Profile::Offset {
                        base: Box::new(Profile::Loop(Box::new(polygon))),
                        distance: base.arg(1)?.length()?,
                        join: PlannedCornerJoin::Round,
                    })));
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
                if matches!(
                    base.call(),
                    "circle" | "rectangle" | "join" | "cut" | "common"
                ) {
                    return self.rotated(base, shape.arg(1)?.scalar()?, depth, remaining);
                }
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
            "rounded_cross" => {
                let circle = shape.arg(0)?;
                let rect = shape.arg(1)?;
                let center = point(circle, 1)?;
                let at = point(rect, 2)?;
                let r = shape.arg(2)?.length()?.positive_length();
                let expanded = Profile::Boolean {
                    op: ProfileBoolOp::Union,
                    left: Box::new(Profile::Loop(Box::new(PlannedLoop::Circle {
                        center: self.pin(center),
                        radius: circle.arg(0)?.length()?.positive_length() + r.clone(),
                    }))),
                    right: Box::new(Profile::Loop(Box::new(PlannedLoop::RoundedRectangle {
                        center: self.pin(at),
                        width: rect.arg(0)?.length()?.positive_length() + r.clone() * 2.,
                        height: rect.arg(1)?.length()?.positive_length() + r.clone() * 2.,
                        radius: r.clone() * 2.,
                    }))),
                };
                Profile::Offset {
                    base: Box::new(expanded),
                    distance: -r,
                    join: PlannedCornerJoin::Round,
                }
            }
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

impl super::Lower<'_> {
    pub(super) fn rounded_cross(&mut self, shape: &super::Value) -> Option<super::Value> {
        let union = shape.arg(0)?;
        let unwrap = |n| {
            let d = &union.argument(n)?.value;
            if d.call() == "drawing" {
                Some(&d.argument(0)?.value)
            } else {
                Some(d)
            }
        };
        let (circle, rect) = (unwrap(0)?, unwrap(1)?);
        if union.call() != "join"
            || circle.call() != "circle"
            || rect.call() != "rectangle"
            || shape.extra(2)
        {
            return None;
        }
        let center = point(circle, 1)?;
        let at = point(rect, 2)?;
        if center[0] != at[0] {
            return None;
        }
        let r = shape.arg(1)?.length()?;

        let height = rect.arg(1)?.length()? / 2.;
        let width = rect.arg(0)?.length()? / 2.;
        let radius = circle.arg(0)?.length()?;
        let dy = center[1].clone() - at[1].clone();
        for margin in [
            width - radius.clone() - r.clone() * 2.,
            height.clone() - r.clone(),
            r,
            radius.clone() - height.clone() + dy.clone(),
            radius - height - dy,
        ] {
            if self.linear_min(margin)? <= 1e-6 {
                return None;
            }
        }
        Some(self.node(
            shape.span,
            super::pattern::call(
                "rounded_cross",
                [
                    circle.clone(),
                    rect.clone(),
                    shape.argument(1)?.value.clone(),
                    shape.clone(),
                ],
            ),
        ))
    }
}

pub(super) fn contour(points: impl IntoIterator<Item = [Formula; 2]>) -> Option<PlannedLoop> {
    let mut points = points.into_iter();
    let start = points.next()?;
    let segments = points.map(|[x, y]| Segment::LineTo { x, y }).collect();
    Some(PlannedLoop::Profile2d(Box::new(Profile::Path {
        start,
        segments,
        closed: true,
    })))
}
