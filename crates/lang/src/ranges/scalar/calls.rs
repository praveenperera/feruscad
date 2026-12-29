//! The interval counterparts of resolved SDK calls

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::host::Function;
use crate::kinds::KindId;
use crate::source::Span;
use crate::syntax::{Binary, Expr, ExprKind};
use crate::types::Type;

use super::geometry::{Axis, Boolean, Point, Profile, Shape, Transform};
use super::{Environment, Estimate, Interval as I, Issue, ScalarSyntax, Truth, Value, compare};

#[derive(Clone, Copy)]
enum Op {
    Block,
    Cylinder,
    Cone,
    Sphere,
    Rectangle,
    Circle,
    Polygon,
    Extrude,
    Turn,
    Mirror,
    Stretch,
    Moved,
    Combine(Boolean),
    Part { place: usize, volume: VolumeBasis },
    Bounds,
    Size,
    Low,
    High,
    Volume,
    BoxGap,
    Bed,
    FitsIn,
    VolumeLimit(Binary),
    Design,
}

#[derive(Clone, Copy)]
enum VolumeBasis {
    Modeled,
    AfterRelief,
    PlacedReference,
}

pub(super) struct Call {
    op: Op,
    // index among the written arguments, including the receiver
    slots: Vec<Option<usize>>,
}

impl ScalarSyntax {
    pub(crate) fn call(
        &mut self,
        span: Span,
        host: &Function,
        receiver: bool,
        places: &[Option<usize>],
    ) {
        use KindId::{Bounds3, Part, Solid};
        let first = host.parameters.first().map(|p| &p.ty);
        let mut slots = vec![None; host.parameters.len()];
        if receiver && !slots.is_empty() {
            slots[0] = Some(0);
        }
        for (i, at) in places.iter().enumerate() {
            slots[at.expect("resolved argument")] = Some(i + usize::from(receiver));
        }
        if let Some(calls) = &mut self.capture {
            calls.insert(
                span,
                super::ResolvedCall {
                    name: host.name,
                    signature: host.signature(),
                    slots: slots.clone(),
                },
            );
        }
        let op = match (host.name, first) {
            ("box", _) => Op::Block,
            ("cylinder", Some(Type::Quantity(_))) => Op::Cylinder,
            ("cone", Some(Type::Quantity(_))) => Op::Cone,
            ("sphere", Some(Type::Quantity(_))) => Op::Sphere,
            ("rectangle", _) => Op::Rectangle,
            ("circle", Some(Type::Quantity(_))) => Op::Circle,
            ("polygon", _) => Op::Polygon,
            ("extrude", _) => Op::Extrude,
            ("turn", _) => Op::Turn,
            ("mirror", _) => Op::Mirror,
            ("stretch", _) => Op::Stretch,
            ("moved", Some(Type::Geometry(Solid))) => Op::Moved,
            ("join", Some(Type::Geometry(Solid))) => Op::Combine(Boolean::Join),
            ("common", Some(Type::Geometry(Solid))) => Op::Combine(Boolean::Common),
            ("cut", Some(Type::Geometry(Solid))) => Op::Combine(Boolean::Cut),
            ("part" | "reference", Some(Type::Text)) => {
                let index = |key: &str| host.parameters.iter().position(|p| &*p.name == key);
                Op::Part {
                    place: index("place").expect("part placement"),
                    volume: if host.name == "reference" {
                        VolumeBasis::PlacedReference
                    } else if index("relief").is_some_and(|i| slots[i].is_some()) {
                        VolumeBasis::AfterRelief
                    } else {
                        VolumeBasis::Modeled
                    },
                }
            }
            ("bounds", Some(Type::Geometry(Solid | Part))) => Op::Bounds,
            ("size", Some(Type::Geometry(Solid | Part | Bounds3))) => Op::Size,
            ("low", Some(Type::Geometry(Bounds3))) => Op::Low,
            ("high", Some(Type::Geometry(Bounds3))) => Op::High,
            ("volume", Some(Type::Geometry(Solid | Part))) => Op::Volume,
            ("bed", Some(Type::Geometry(KindId::Printer))) => Op::Bed,
            ("box_gap", _) => Op::BoxGap,
            ("fits_in", _) => Op::FitsIn,
            ("volume_at_least", _) => Op::VolumeLimit(Binary::AtLeast),
            ("volume_at_most", _) => Op::VolumeLimit(Binary::AtMost),
            ("design", _) => Op::Design,
            _ => return,
        };
        self.calls.insert(span, Call { op, slots });
    }
}

impl Call {
    pub(super) fn is_requirement(&self) -> bool {
        matches!(self.op, Op::FitsIn | Op::VolumeLimit(_))
    }

    fn arg<'a>(&self, expr: &'a Expr, i: usize) -> Option<&'a Expr> {
        let at = (*self.slots.get(i)?)?;
        match &expr.kind {
            ExprKind::Call { arguments, .. } => Some(&arguments[at].value),
            ExprKind::Method {
                target, arguments, ..
            } => Some(if at == 0 {
                target
            } else {
                &arguments[at - 1].value
            }),
            _ => None,
        }
    }
}

pub(super) struct Part {
    origin: Span,
    shape: Estimate<Shape>,
    placed: Estimate<Shape>,
    volume: VolumeBasis,
}

#[derive(Clone)]
pub(super) struct Requirement {
    span: Span,
    result: Estimate<(Span, Truth)>,
}

impl Value {
    pub(super) fn constant(name: &str) -> Option<Self> {
        Some(match name {
            "X" => Self::Direction(0),
            "Y" => Self::Direction(1),
            "Z" => Self::Direction(2),
            "SIDE" => Self::Plane(0),
            "FRONT" => Self::Plane(1),
            "GROUND" => Self::Plane(2),
            "printer" => Self::Printer,
            _ => return None,
        })
    }

    fn point(&self) -> Estimate<Point> {
        match self {
            Self::Point(v) => Ok(*v),
            _ => Err(Issue::Limit("expected a bounded point")),
        }
    }

    fn movement(self) -> Estimate<Transform> {
        match self {
            Self::Point(v) => Ok(Transform::Shift(v)),
            Self::Transform(t) => Ok(t),
            _ => Err(Issue::Limit("expected a bounded move")),
        }
    }

    fn shape(self) -> Estimate<Shape> {
        match self {
            Self::Shape(s) => Ok(*s),
            Self::Part(p) => p.shape,
            _ => Err(Issue::Limit("expected a bounded solid")),
        }
    }

    fn part(self) -> Estimate<Rc<Part>> {
        match self {
            Self::Part(p) => Ok(p),
            _ => Err(Issue::Limit("expected a modeled part")),
        }
    }
}

impl Environment<'_> {
    pub(super) fn geometry(&self, expr: &Expr, call: &Call) -> Estimate<Value> {
        let span = expr.span;
        let unknown = Issue::Unsupported(span);
        let arg = |i| call.arg(expr, i);
        let get = |i| self.eval(arg(i).ok_or(unknown)?);
        let number = |i| get(i)?.real().ok_or(unknown)?.geometric();
        let point = |i| get(i)?.point();
        let at = |i| {
            if arg(i).is_none() {
                Ok([I::point(0.0); 3])
            } else {
                point(i)
            }
        };
        let solid = |i| get(i)?.shape();
        let shape = match call.op {
            Op::Block => Shape::block([number(0)?, number(1)?, number(2)?], point(3)?)?,
            Op::Cylinder => {
                let radius = number(0)?;
                Shape::round(radius, radius, number(1)?, point(2)?)?
            }
            Op::Cone => Shape::round(number(0)?, number(1)?, number(2)?, point(3)?)?,
            Op::Sphere => Shape::sphere(number(0)?, point(1)?)?,
            Op::Rectangle => {
                return Ok(Value::Profile(Profile::rectangle(
                    number(0)?,
                    number(1)?,
                    at(2)?,
                )?));
            }
            Op::Circle => return Ok(Value::Profile(Profile::circle(number(0)?, at(1)?)?)),
            Op::Polygon => {
                let Value::List(vertices) = get(0)? else {
                    return Err(unknown);
                };
                let pts = vertices
                    .iter()
                    .map(|v| v.as_ref().map_err(|e| *e)?.point())
                    .collect::<Estimate<Vec<_>>>()?;
                return Ok(Value::Profile(Profile::polygon(&pts)?));
            }
            Op::Extrude => {
                let Value::Profile(p) = get(0)? else {
                    return Err(unknown);
                };
                let axis = match arg(2).map(|e| self.eval(e)).transpose()? {
                    Some(Value::Plane(i)) => i,
                    None => 2,
                    _ => return Err(unknown),
                };
                p.extrude(number(1)?, axis)?
            }
            Op::Turn => {
                let Value::Direction(axis) = get(1)? else {
                    return Err(unknown);
                };
                return Ok(Value::Transform(Transform::Turn(axis, number(0)?)));
            }
            Op::Stretch => {
                return Ok(Value::Transform(Transform::Scale(
                    [number(0)?, number(1)?, number(2)?],
                    point(3)?,
                )));
            }
            Op::Mirror => {
                let Value::Plane(axis) = get(0)? else {
                    return Err(unknown);
                };
                let mut factors = [I::point(1.0); 3];
                factors[axis] = I::point(-1.0);
                return Ok(Value::Transform(Transform::Scale(
                    factors,
                    [I::point(0.0); 3],
                )));
            }
            Op::Moved => solid(0)?.moved(get(1)?.movement()?)?,
            Op::Combine(op) => solid(0)?.combine(op, solid(1)?, self.triangles)?,
            Op::Part { place, volume } => {
                let shape = solid(1);
                let placed = if arg(place).is_some() {
                    shape.and_then(|s| s.moved(get(place)?.movement()?))
                } else {
                    shape
                };
                return Ok(Value::Part(Rc::new(Part {
                    origin: span,
                    shape,
                    placed,
                    volume,
                })));
            }
            Op::Volume => return Ok(Value::Real(solid(0)?.volume)),
            Op::Bounds => return Ok(Value::Bounds(Rc::new(solid(0)?.axes))),
            Op::Low | Op::High | Op::Size => {
                let axes = match get(0)? {
                    Value::Bounds(b) => *b,
                    v => v.shape()?.axes,
                };
                return Ok(Value::Point(axes.map(|axis| match call.op {
                    Op::Low => axis.low,
                    Op::High => axis.high,
                    _ => axis.size(),
                })));
            }
            Op::BoxGap => {
                let a = get(0)?.part()?.placed?;
                let b = get(1)?.part()?.placed?;
                return Ok(Value::Real(a.gap(b)));
            }
            Op::Bed => {
                let Value::Printer = get(0)? else {
                    return Err(unknown);
                };
                let b = self.printer.bed();
                return Ok(Value::Point(
                    [b.width, b.depth, b.height].map(|v| I::point(v.in_mm())),
                ));
            }
            Op::FitsIn | Op::VolumeLimit(_) => {
                let check = || {
                    let p = get(0)?.part()?;
                    let shape = p.shape?;
                    let test =
                        |a: I, op, b: I| compare(op, a.low, a.high, b.low, b.high).ok_or(unknown);
                    let holds = if let Op::VolumeLimit(op) = call.op {
                        match p.volume {
                            VolumeBasis::Modeled => (),
                            VolumeBasis::AfterRelief => {
                                return Err(Issue::Limit(
                                    "volume after first-layer relief is not bounded",
                                ));
                            }
                            VolumeBasis::PlacedReference => {
                                return Err(Issue::Limit(
                                    "volume after reference placement is not bounded",
                                ));
                            }
                        }
                        test(shape.volume, op, get(1)?.real().ok_or(unknown)?)?
                    } else {
                        shape
                            .axes
                            .map(Axis::size)
                            .into_iter()
                            .zip(point(1)?)
                            .try_fold(Truth::Yes, |t, (a, b)| {
                                // the SDK judges excess on each axis with 1e-9 mm of slack
                                let over = a.arithmetic(Binary::Subtract, b).ok_or(unknown)?;
                                Ok(t.and(test(over, Binary::AtMost, I::point(1e-9))?))
                            })?
                    };
                    Ok((p.origin, holds))
                };
                return Ok(Value::Requirement(Requirement {
                    span,
                    result: check(),
                }));
            }
            Op::Design => return Err(unknown),
        };
        Ok(Value::Shape(Rc::new(shape)))
    }

    // the verifier looks up parts by name. a replacement with the same name
    // must never inherit a proof about the object passed to the constructor
    pub(super) fn resolve_requirements(
        &self,
        result: &Expr,
        answers: &mut BTreeMap<Span, Estimate<Truth>>,
    ) {
        let Some(call) = self
            .syntax
            .calls
            .get(&result.span)
            .filter(|call| matches!(call.op, Op::Design))
        else {
            return;
        };
        let list = |i| {
            let Value::List(items) = self.eval(call.arg(result, i)?).ok()? else {
                return None;
            };
            Some(items)
        };
        let Some(asks) = list(2) else {
            return;
        };
        let parts = list(0);
        for ask in asks.iter() {
            let Ok(Value::Requirement(req)) = ask else {
                continue;
            };
            let holds = req.result.and_then(|(origin, holds)| {
                let present = parts.as_ref().is_some_and(|items| {
                    items
                        .iter()
                        .any(|item| matches!(item, Ok(Value::Part(p)) if p.origin == origin))
                });
                if present {
                    Ok(holds)
                } else {
                    Err(Issue::Limit(
                        "cannot identify the same part in the returned design",
                    ))
                }
            });
            answers.insert(req.span, holds);
        }
    }
}
