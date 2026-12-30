//! Solids from files and what a program measures on them, free-form solids, repairs, and edits of
//! found features.
//!
//! No parameter changes a file, so a question about its solid has one answer, which goes into the
//! model as a number. A question about a solid of the program stays one, and the model asks it again
//! after every edit.
use std::rc::Rc;
use std::sync::Arc;

use feruscad::{
    Bounds3, ControlOptions, Direction, ExtrudeOptions, Feature, FeatureFinder, FileUnit,
    GuidedLoft, MeshFile, Point3, ScannedPart, Solid, StepBody, StepFile, SurfaceSweep, features,
    mm,
};
use feruscad_files::parametric::freeform_topo::{
    Base, Cells, Closing, Curve, Damaged, Distance, FeatureChange, FeaturePick, FeatureQuery,
    FeatureRule, FixedTriangles, FoundShape, FrameBar, FreeformBody, FreeformEdit, Graded,
    ImplicitGraph, ImplicitNode, LatticeKind, LoftBorder, Motion, Nested, NodeId, Number, On,
    Outline, OutlineStop, PathFrame, PathSize, PathStep, PathTwist, Planned, Point, Positive, Ramp,
    ScaleStop, Section, Seed, Spot, Surface, SurfacePath, Turn, TurnStop, Way, Wiring,
};
use feruscad_files::parametric::{
    FirstWork, IntentKind, ItemId, Origin, Outcome, PlannedBody, PlannedPart, PlannedPlane,
    PlannedProfile2d, PlannedSection, PlannedSegment2d, SurfaceSide, Transfer,
};

use super::{
    BTreeMap, Binary, Block, Expr, ExprKind, Formula, Kind, Lower, Node, Parameters, Piece,
    PlannedDirection, Series, Site, Span, Statement, Value, axis_step, key, profiles2d::path,
    solid::FeatureNames,
};

type Body = FreeformBody<Planned>;
type Length3 = [Formula; 3];

/// What came out of a file. It is the same for every size of the model
#[derive(Clone)]
pub(super) enum Given {
    File { name: Rc<str>, bytes: Rc<[u8]> },
    Mesh(MeshFile),
    Scan(ScannedPart),
    Step(StepFile),
    Drawn(StepBody),
    Solid(Solid),
    Bounds(Bounds3),
    Feature(Rc<Found>),
}

/// A feature of a solid from a file, and the question that finds it again
pub(super) struct Found {
    feature: Feature,
    on: Site,
    query: FeatureQuery<Planned>,
    pick: FeaturePick<Planned>,
}

fn coordinates(at: Point3) -> Vec<Formula> {
    [at.x, at.y, at.z].map(Formula::fixed).into()
}

fn vector(way: Direction) -> Kind {
    Kind::Direction(PlannedDirection::Vector(
        [way.x(), way.y(), way.z()].map(Formula::mm),
    ))
}

/// The way along a direction of any slant
pub(super) fn along(way: &PlannedDirection, length: Formula) -> Length3 {
    match way {
        PlannedDirection::Cardinal(axis) => axis_step(*axis, length),
        PlannedDirection::Vector([x, y, z]) => {
            let size = (x.clone().squared() + y.clone().squared() + z.clone().squared()).sqrt();
            [x, y, z].map(|part| length.clone() * (part.clone() / size.clone()))
        }
    }
}

/// A body as an input of another one, which cannot come from a file
pub(super) fn nested(body: PlannedBody) -> Option<PlannedBody> {
    (!matches!(body.first.work, FirstWork::Imported(_))).then_some(body)
}

/// Whether nothing in an expression can fail or leave the function, as an unknown place in a list
/// or an unknown divisor could
fn is_quiet(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Real(_) | ExprKind::Whole(_) | ExprKind::Bool(_) | ExprKind::Name(_) => true,
        ExprKind::Text(pieces) => pieces.iter().all(|piece| match piece {
            Piece::Letters(_) => true,
            Piece::Value(value) => is_quiet(value),
        }),
        ExprKind::Case { arguments, .. } | ExprKind::Call { arguments, .. } => {
            arguments.iter().all(|own| is_quiet(&own.value))
        }
        ExprKind::Method {
            target, arguments, ..
        } => is_quiet(target) && arguments.iter().all(|own| is_quiet(&own.value)),
        ExprKind::Field { target, .. } => is_quiet(target),
        ExprKind::Unary(_, own) => is_quiet(own),
        ExprKind::Binary {
            operator: Binary::Divide | Binary::Remainder,
            left,
            right,
            ..
        } => {
            let is_known = match &right.kind {
                ExprKind::Real(own) => own.value != 0.,
                ExprKind::Whole(own) => *own != 0,
                _ => false,
            };
            is_known && is_quiet(left)
        }
        ExprKind::Binary { left, right, .. } => is_quiet(left) && is_quiet(right),
        ExprKind::List(all) | ExprKind::Tuple(all) => all.iter().all(is_quiet),
        _ => false,
    }
}

/// What `dbg` prints, if the expression is a call of it
pub(super) fn printed(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        ExprKind::Call { name, arguments } if &*name.text == "dbg" => {
            arguments.first().map(|own| &own.value)
        }
        ExprKind::Method { target, name, .. } if &*name.text == "dbg" => Some(target),
        _ => None,
    }
}

/// Whether an expression does nothing but print, however often
pub(super) fn only_prints(e: &Expr) -> bool {
    if let Some(own) = printed(e) {
        return is_quiet(own);
    }
    match &e.kind {
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => is_quiet(condition) && block_prints(then) && otherwise.iter().all(block_prints),
        ExprKind::For(step) => {
            let is_quiet_source = match &step.source {
                Series::Range { from, to, .. } => is_quiet(from) && is_quiet(to),
                Series::List(list) => is_quiet(list),
            };
            is_quiet_source
                && step.guard.as_ref().is_none_or(is_quiet)
                && step.state.is_none()
                && block_prints(&step.body)
        }
        ExprKind::Block(block) => block_prints(block),
        _ => false,
    }
}

fn block_prints(block: &Block) -> bool {
    let is_printed = |step: &Statement| match step {
        Statement::Let(own) => is_quiet(&own.value),
        Statement::Do(own) => only_prints(own),
    };
    block.statements.iter().all(is_printed) && block.result.as_deref().is_none_or(only_prints)
}

/// Fixed numbers for the questions about a file
struct Fixed(std::rc::Rc<Parameters>);

impl Fixed {
    fn number(&self, size: &Formula) -> Option<f64> {
        self.0.value_of(size).ok().map(|own| own.value)
    }

    fn place(&self, at: &Length3) -> Option<Point3> {
        let [x, y, z] = at.each_ref().map(|own| self.number(own).map(mm));
        Some(Point3::new(x?, y?, z?))
    }

    fn way(&self, way: &PlannedDirection) -> Option<Direction> {
        Direction::toward(self.place(&along(way, Formula::mm(1.)))?).ok()
    }

    fn finder(&self, query: &FeatureQuery<Planned>) -> Option<FeatureFinder> {
        query.rules.iter().try_fold(features(), |own, rule| {
            Some(match rule {
                FeatureRule::Is { shape } => match shape {
                    FoundShape::Hole => own.holes(),
                    FoundShape::Slot => own.slots(),
                    FoundShape::Pocket => own.pockets(),
                    FoundShape::Boss => own.bosses(),
                    FoundShape::Post => own.posts(),
                    FoundShape::Round => own.rounds(),
                    FoundShape::Chamfer => own.chamfers(),
                    FoundShape::Ball => own.balls(),
                },
                FeatureRule::Radius { radius } => own.with_radius(mm(self.number(&radius.0)?)),
                FeatureRule::Along { way, off } => {
                    let off = feruscad::degrees(self.number(&off.0)?);
                    own.along_up_to(self.way(&way.0)?, off)
                }
                FeatureRule::At { place } => own.at(self.place(&place.0)?),
                FeatureRule::Within { a, b } => own.within(self.place(&a.0)?, self.place(&b.0)?),
                FeatureRule::Through { through: true } => own.through(),
                FeatureRule::Through { through: false } => own.blind(),
                FeatureRule::Any { of } => {
                    let others = of.iter().map(|query| self.finder(query));
                    own.any_of(others.collect::<Option<Vec<_>>>()?)
                }
                FeatureRule::Not { query } => own.not(self.finder(query)?),
            })
        })
    }
}

fn unit(node: &Node) -> Option<FileUnit> {
    Some(match node.call() {
        "Micron" => FileUnit::Micron,
        "Millimeter" => FileUnit::Millimeter,
        "Centimeter" => FileUnit::Centimeter,
        "Inch" => FileUnit::Inch,
        "Foot" => FileUnit::Foot,
        "Meter" => FileUnit::Meter,
        _ => return None,
    })
}

impl Lower<'_> {
    fn given(&mut self, span: Span, own: Given) -> Value {
        self.node(span, Kind::Given(own))
    }

    /// Says without a loss that something stands in the model in other words
    fn told(&mut self, origin: Origin, what: IntentKind, span: Span, why: &str) {
        let line = self.source.place(span.start).line;
        self.notes.push((
            self.active.clone(),
            Transfer {
                what,
                of: ItemId::Model,
                origin,
                outcome: Outcome::Translated,
                why: format!("line {line}: {why}"),
            },
        ));
    }

    /// Notes that a call of `dbg` stays in the program
    pub(super) fn told_print(&mut self, span: Span) {
        self.told(
            Origin::Authored,
            IntentKind::Verdicts,
            span,
            "`dbg` prints while the program runs and changes no part, so the model does not print",
        );
    }

    /// The answer of a call on something from a file, unless it stays a call
    pub(super) fn measured_on_file(&mut self, call: &Node) -> Option<Value> {
        if call.call() == "angle_to" {
            let fixed = Fixed(self.constants());
            let way = |i| fixed.way(&call.arg(i)?.direction()?);
            let angle = Formula::fixed(way(0)?.angle_to(way(1)?));
            return Some(self.node(call.span, Kind::Scalar(angle)));
        }
        let Kind::Given(own) = &call.arg(0)?.kind else {
            return None;
        };
        match own {
            Given::File { name, bytes } => {
                let read = file(call, bytes)?;
                let why = format!(
                    "{name} is a fixed input. The model has what it holds as fixed numbers, and \
                     another file needs another capture"
                );
                self.told(Origin::Imported, IntentKind::Geometry, call.span, &why);
                Some(self.given(call.span, read))
            }
            Given::Solid(solid) => self.on_solid(call, solid),
            Given::Feature(own) => self.on_feature(call, &own.feature),
            Given::Bounds(own) => {
                let corner = match call.call() {
                    "size" => own.size(),
                    "low" => own.low(),
                    "high" => own.high(),
                    "center" => own.center(),
                    _ => return None,
                };
                Some(self.point(call.span, coordinates(corner)))
            }
            Given::Mesh(_) | Given::Scan(_) | Given::Step(_) | Given::Drawn(_) => {
                self.out_of_file(call, own)
            }
        }
    }

    fn out_of_file(&mut self, call: &Node, own: &Given) -> Option<Value> {
        let made = match (own, call.call()) {
            (Given::Mesh(own), "solid") => Given::Solid(own.solid().ok()?),
            (Given::Scan(own), "solid") => Given::Solid(own.solid().ok()?),
            (Given::Drawn(own), "solid") => Given::Solid(own.solid().ok()?),
            (Given::Scan(own), "bounds") => Given::Bounds(own.bounds().ok()?),
            (Given::Step(own), "body") => {
                let Kind::Text(name) = &call.arg(1)?.kind else {
                    return None;
                };
                Given::Drawn(own.body(name).ok()?)
            }
            _ => {
                let all: Vec<Given> = match (own, call.call()) {
                    (Given::Mesh(own), "parts") => {
                        own.parts().iter().cloned().map(Given::Scan).collect()
                    }
                    (Given::Scan(own), "solids") => {
                        own.solids().ok()?.into_iter().map(Given::Solid).collect()
                    }
                    (Given::Step(own), "solids") => {
                        own.solids().ok()?.into_iter().map(Given::Solid).collect()
                    }
                    (Given::Step(own), "bodies") => own.bodies().map(Given::Drawn).collect(),
                    (Given::Drawn(own), "placed") => {
                        own.placed().ok()?.into_iter().map(Given::Solid).collect()
                    }
                    _ => return None,
                };
                return Some(self.all_from_file(call.span, all));
            }
        };
        Some(self.given(call.span, made))
    }

    fn all_from_file(&mut self, span: Span, all: Vec<Given>) -> Value {
        let all = all.into_iter().map(|own| self.given(span, own));
        let all = all.collect();
        self.node(span, Kind::Items(all))
    }

    fn on_solid(&mut self, call: &Node, solid: &Solid) -> Option<Value> {
        let span = call.span;
        let on = call.arg(0)?.site();
        let made = match call.call() {
            "named" => {
                let Kind::Text(name) = &call.arg(1)?.kind else {
                    return None;
                };
                Given::Solid(solid.named(name).ok()?)
            }
            "bounds" => Given::Bounds(solid.bounds()),
            "volume" => {
                let volume = Formula::fixed(solid.volume());
                return Some(self.node(span, Kind::Scalar(volume)));
            }
            "find_feature" | "nearest_feature" => {
                let fixed = Fixed(self.constants());
                let query = call.arg(1)?.feature_query()?;
                let finder = fixed.finder(&query)?;
                let (feature, pick) = if call.call() == "find_feature" {
                    (solid.find_feature(&finder).ok()?, FeaturePick::Only {})
                } else {
                    let place = call.arg(2)?.coords()?;
                    let to = fixed.place(&place)?;
                    let topology = solid.topology().ok()?;
                    let pick = FeaturePick::Nearest {
                        place: Point(place),
                    };
                    (topology.nearest_feature(&finder, to).ok()?, pick)
                };
                Given::Feature(Rc::new(Found {
                    feature,
                    on,
                    query,
                    pick,
                }))
            }
            "features" | "find_features" => {
                let query = match call.arg(1) {
                    Some(finder) => finder.feature_query()?,
                    None => FeatureQuery { rules: vec![] },
                };
                let finder = Fixed(self.constants()).finder(&query)?;
                let found = solid.topology().ok()?.find_features(&finder).ok()?;
                if found.is_empty() && call.call() == "find_features" {
                    return None;
                }
                let count = found.len();
                let one = |(index, feature)| {
                    Given::Feature(Rc::new(Found {
                        feature,
                        on,
                        query: query.clone(),
                        pick: FeaturePick::Listed { index, count },
                    }))
                };
                let found = found.into_iter().enumerate().map(one).collect();
                return Some(self.all_from_file(span, found));
            }
            _ => return None,
        };
        Some(self.given(span, made))
    }

    fn on_feature(&mut self, call: &Node, own: &Feature) -> Option<Value> {
        let span = call.span;
        Some(match call.call() {
            "at" => self.point(span, coordinates(own.at())),
            "axis" => self.node(span, vector(own.axis()?)),
            "radius" => self.node(span, Kind::Scalar(Formula::fixed(own.radius()?))),
            _ => return None,
        })
    }
}

fn file(call: &Node, bytes: &[u8]) -> Option<Given> {
    let mesh = match call.call() {
        "read_stl" => MeshFile::stl(bytes, unit(call.arg(1)?)?),
        "read_obj" => MeshFile::obj(bytes, unit(call.arg(1)?)?),
        "read_3mf" => MeshFile::threemf(bytes),
        "read_glb" => match call.arg(1) {
            Some(own) => MeshFile::glb_in(bytes, unit(own)?),
            None => MeshFile::glb(bytes),
        },
        "read_step" => return StepFile::read(bytes).ok().map(Given::Step),
        _ => return None,
    };
    mesh.ok().map(Given::Mesh)
}

fn cells(cell: Option<&Node>) -> Option<Cells<Planned>> {
    Some(Cells(match cell {
        Some(own) => PlannedPart::sampling_cell(own.length()?, None),
        // as many as `Sampling::STANDARD` has
        None => PlannedPart::sampling_across(Formula::number(48.), None),
    }))
}

/// An argument that has a value of its own if it is left out
fn or_usual<T>(
    given: Option<&Node>,
    read: impl FnOnce(&Node) -> Option<T>,
    usual: impl FnOnce() -> T,
) -> Option<T> {
    match given {
        Some(own) => read(own),
        None => Some(usual()),
    }
}

fn number(node: &Node) -> Option<Number<Planned>> {
    node.scalar().map(Number)
}

fn far(node: &Node) -> Option<Distance<Planned>> {
    node.length().map(Distance)
}

fn long(node: &Node) -> Option<Positive<Planned>> {
    node.length().map(Positive)
}

fn turn(node: &Node) -> Option<Turn<Planned>> {
    let zero = Formula::number(0.);
    let angle = node.scalar()?;
    Some(Turn(if angle == zero {
        Formula::degrees(0.)
    } else {
        angle
    }))
}

fn way(node: &Node) -> Option<Way<Planned>> {
    node.direction().map(Way)
}

fn on(node: &Node) -> Option<On<Planned>> {
    node.plane().map(On)
}

fn is_ring(ends: Option<&Node>) -> Option<bool> {
    or_usual(
        ends,
        |own| match own.call() {
            "Ring" => Some(true),
            "Open" => Some(false),
            _ => None,
        },
        || false,
    )
}

fn each<T>(list: &Node, read: impl Fn(&Node) -> Option<T>) -> Option<Vec<T>> {
    list.items()?.iter().map(|own| read(own)).collect()
}

fn border(end: Option<&Node>) -> Option<LoftBorder<Planned>> {
    or_usual(
        end,
        |own| {
            Some(match own.call() {
                "Free" => LoftBorder::Free {},
                "Along" => LoftBorder::Along {
                    way: way(own.arg(0)?)?,
                },
                "Leaning" => LoftBorder::Leaning {
                    angle: turn(own.arg(0)?)?,
                },
                "Point" => LoftBorder::Point {
                    tip: own.arg(0)?.place()?,
                },
                "Round" => LoftBorder::Round {
                    tip: own.arg(0)?.place()?,
                },
                _ => return None,
            })
        },
        || LoftBorder::Free {},
    )
}

fn twist(own: &Node) -> Option<PathTwist<Planned>> {
    let stops = || {
        each(own.arg(0)?, |stop| {
            (stop.call() == "twist_at").then_some(())?;
            Some(TurnStop {
                share: number(stop.arg(0)?)?,
                angle: turn(stop.arg(1)?)?,
            })
        })
    };
    Some(match own.call() {
        "None" => PathTwist::None {},
        "Total" => PathTwist::Total {
            angle: turn(own.arg(0)?)?,
        },
        "Eased" => PathTwist::Eased {
            angle: turn(own.arg(0)?)?,
        },
        "TurnEvery" => PathTwist::TurnEvery {
            length: far(own.arg(0)?)?,
        },
        "Stops" => PathTwist::Stops { stops: stops()? },
        "EvenStops" => PathTwist::EvenStops { stops: stops()? },
        // a plain angle stands for the whole turn
        _ => PathTwist::Total { angle: turn(own)? },
    })
}

fn size(own: &Node) -> Option<PathSize<Planned>> {
    let stops = || {
        each(own.arg(0)?, |stop| {
            (stop.call() == "size_at").then_some(())?;
            Some(ScaleStop {
                share: number(stop.arg(0)?)?,
                x: number(stop.arg(1)?)?,
                y: number(stop.arg(2)?)?,
            })
        })
    };
    let guide = |i| or_usual(own.arg(i), |wire| wire.wiring().map(Some), || None);
    Some(match own.call() {
        "Same" => PathSize::Same {},
        "To" => PathSize::To {
            end: number(own.arg(0)?)?,
        },
        "EasedTo" => PathSize::EasedTo {
            end: number(own.arg(0)?)?,
        },
        "Stops" => PathSize::Stops { stops: stops()? },
        "EvenStops" => PathSize::EvenStops { stops: stops()? },
        "WidthTo" => PathSize::WidthTo {
            path: own.arg(0)?.wiring()?,
        },
        "ReachTo" => PathSize::ReachTo {
            path: own.arg(0)?.wiring()?,
        },
        "Guides" => PathSize::Guides {
            right: guide(0)?,
            left: guide(1)?,
            top: guide(2)?,
            bottom: guide(3)?,
        },
        _ => return None,
    })
}

fn frame(own: &Node) -> Option<PathFrame<Planned>> {
    Some(match own.call() {
        "Steady" => PathFrame::Steady {},
        "Bending" => PathFrame::Bending {},
        "Upright" => PathFrame::Upright {
            way: way(own.arg(0)?)?,
        },
        "Toward" => PathFrame::Toward {
            path: own.arg(0)?.wiring()?,
        },
        _ => return None,
    })
}

fn graded(own: &Node, shape: &mut impl FnMut(&Node) -> Option<NodeId>) -> Option<Graded<Planned>> {
    let ramp = || {
        Some(Ramp {
            from: far(own.arg(1)?)?,
            to: far(own.arg(2)?)?,
            first: far(own.arg(3)?)?,
            last: far(own.arg(4)?)?,
        })
    };
    Some(match own.call() {
        "graded_along" => {
            let (through, axis) = own.arg(0)?.axis_parts()?;
            Graded::Along {
                through,
                axis,
                ramp: ramp()?,
            }
        }
        "graded_around" => {
            let (through, axis) = own.arg(0)?.axis_parts()?;
            Graded::Around {
                through,
                axis,
                ramp: ramp()?,
            }
        }
        "graded_away_from" => Graded::AwayFrom {
            shape: shape(own.arg(0)?)?,
            ramp: ramp()?,
        },
        _ => Graded::Level { length: far(own)? },
    })
}

/// The same curve after a shift
fn shifted(curve: Curve<Planned>, by: &Length3) -> Option<Curve<Planned>> {
    let one = |Point([x, y, z]): Point<Planned>| {
        let [dx, dy, dz] = by.clone();
        Point([x + dx, y + dy, z + dz])
    };
    let all = |points: Vec<_>| points.into_iter().map(one).collect();
    Some(match curve {
        Curve::Lines { points } => Curve::Lines {
            points: all(points),
        },
        Curve::Through { points } => Curve::Through {
            points: all(points),
        },
        Curve::Ring { points } => Curve::Ring {
            points: all(points),
        },
        Curve::Bezier { points } => Curve::Bezier {
            points: all(points),
        },
        Curve::Arc { from, middle, to } => Curve::Arc {
            from: one(from),
            middle: one(middle),
            to: one(to),
        },
        Curve::Tangent { from, leave, to } => Curve::Tangent {
            from: one(from),
            leave,
            to: one(to),
        },
        Curve::Bent { corners, radius } => Curve::Bent {
            corners: all(corners),
            radius,
        },
        Curve::Circle {
            center,
            axis,
            radius,
        } => Curve::Circle {
            center: one(center),
            axis,
            radius,
        },
        _ => return None,
    })
}

/// The same curve from its end to its start
fn backwards(curve: Curve<Planned>) -> Option<Curve<Planned>> {
    let all = |points: Vec<_>| points.into_iter().rev().collect();
    Some(match curve {
        Curve::Lines { points } => Curve::Lines {
            points: all(points),
        },
        Curve::Bezier { points } => Curve::Bezier {
            points: all(points),
        },
        Curve::Arc { from, middle, to } => Curve::Arc {
            from: to,
            middle,
            to: from,
        },
        _ => return None,
    })
}

impl Node {
    /// The solid of a file, which starts a chain of steps
    pub(super) fn given_solid(&self) -> Option<Arc<feruscad_kernel::Solid>> {
        match &self.kind {
            Kind::Given(Given::Solid(own)) => Some(Arc::new(own.kernel().clone())),
            _ => None,
        }
    }

    fn axis_parts(&self) -> Option<(Point<Planned>, Way<Planned>)> {
        (self.call() == "axis").then_some(())?;
        Some((self.arg(0)?.place()?, way(self.arg(1)?)?))
    }

    /// A point that is written, or an end of a wire
    fn place(&self) -> Option<Point<Planned>> {
        if let Some(own) = self.coords() {
            return Some(Point(own));
        }
        let is_start = match self.call() {
            "start" => true,
            "end" => false,
            _ => return None,
        };
        let pieces = self.arg(0)?.wiring()?.pieces;
        let [piece] = <[_; 1]>::try_from(pieces).ok()?;
        match piece {
            Curve::Lines { points } | Curve::Through { points } | Curve::Bezier { points } => {
                if is_start {
                    points.into_iter().next()
                } else {
                    points.into_iter().next_back()
                }
            }
            Curve::Arc { from, to, .. } | Curve::Tangent { from, to, .. } => {
                Some(if is_start { from } else { to })
            }
            _ => None,
        }
    }

    fn wiring(&self) -> Option<Wiring<Planned>> {
        let places = || each(self.arg(0)?, Node::place);
        let own = match self.call() {
            "wire" => Curve::Lines { points: places()? },
            "wire_through" => Curve::Through { points: places()? },
            "wire_ring_through" => Curve::Ring { points: places()? },
            "wire_bezier" => Curve::Bezier { points: places()? },
            "wire_arc" => Curve::Arc {
                from: self.arg(0)?.place()?,
                middle: self.arg(1)?.place()?,
                to: self.arg(2)?.place()?,
            },
            "wire_tangent_arc" => Curve::Tangent {
                from: self.arg(0)?.place()?,
                leave: way(self.arg(1)?)?,
                to: self.arg(2)?.place()?,
            },
            "wire_bent" => Curve::Bent {
                corners: places()?,
                radius: long(self.arg(1)?)?,
            },
            "wire_circle" => {
                let (center, axis) = self.arg(1)?.axis_parts()?;
                Curve::Circle {
                    center,
                    axis,
                    radius: long(self.arg(0)?)?,
                }
            }
            "wire_helix" => {
                let (center, axis) = self.arg(3)?.axis_parts()?;
                Curve::Helix {
                    center,
                    axis,
                    radius: long(self.arg(0)?)?,
                    pitch: long(self.arg(1)?)?,
                    height: long(self.arg(2)?)?,
                    left_handed: match self.arg(4).map(Node::call) {
                        None | Some("Right") => false,
                        Some("Left") => true,
                        Some(_) => return None,
                    },
                }
            }
            "on" => match path(self.arg(0)?) {
                Some(own) => drawn(own, on(self.arg(1)?)?)?,
                None => Curve::Loop {
                    section: Section(PlannedSection {
                        on: self.arg(1)?.plane()?,
                        sketch: self.arg(0)?.profile_sketch()?,
                    }),
                },
            },
            "joined_wires" => {
                let all = each(self.arg(0)?, Node::wiring)?;
                let pieces = all.into_iter().flat_map(|own| own.pieces).collect();
                return Some(Wiring { pieces });
            }
            "moved" | "reversed" => {
                let pieces = self.arg(0)?.wiring()?.pieces.into_iter();
                let pieces = if self.call() == "moved" {
                    let by = self.arg(1)?.coords()?;
                    pieces.map(|own| shifted(own, &by)).collect::<Option<_>>()?
                } else {
                    pieces.rev().map(backwards).collect::<Option<_>>()?
                };
                return Some(Wiring { pieces });
            }
            _ => return None,
        };
        Some(Wiring { pieces: vec![own] })
    }

    fn surface_path(&self, bulge: Option<&Node>) -> Option<SurfacePath<Planned>> {
        let usual = SurfaceSweep::default();
        Some(SurfacePath {
            path: self.arg(1)?.wiring()?,
            up: or_usual(self.arg(2), way, || {
                Way(PlannedDirection::Cardinal(super::CardinalAxis::PosZ))
            })?,
            frame: or_usual(self.arg(3), frame, || PathFrame::Steady {})?,
            twist: or_usual(self.arg(4), twist, || PathTwist::None {})?,
            size: or_usual(self.arg(5), size, || PathSize::Same {})?,
            bulge: or_usual(bulge, far, || Distance(Formula::fixed(usual.bulge)))?,
        })
    }

    /// The outer edge of a drawing. A skin leaves out its holes
    fn skin_outline(&self) -> Option<Outline<Planned>> {
        let own = match self.call() {
            "with_holes" => self.arg(0)?,
            _ => self,
        };
        own.profile_sketch().map(Outline)
    }

    fn free_surface(&self) -> Option<Surface<Planned>> {
        let rows = || each(self.arg(0)?, |row| each(row, Node::place));
        let wires = |i| or_usual(self.arg(i), |own| each(own, Node::wiring), Vec::new);
        Some(match self.call() {
            "surface_through" => Surface::Through {
                rows: rows()?,
                closed_rows: is_ring(self.arg(1))?,
                closed_columns: is_ring(self.arg(2))?,
            },
            "surface_near" => Surface::Near {
                rows: rows()?,
                within: long(self.arg(1)?)?,
                closed_rows: is_ring(self.arg(2))?,
                closed_columns: is_ring(self.arg(3))?,
            },
            "surface_from_controls" => {
                let usual = ControlOptions::default();
                let degree = |i, usual| {
                    or_usual(
                        self.arg(i),
                        |own| usize::try_from(own.integer()?).ok(),
                        || usual,
                    )
                };
                let numbers = |i| {
                    or_usual(
                        self.arg(i),
                        |own| each(own, number).map(Some),
                        || None::<Vec<_>>,
                    )
                };
                Surface::Controls {
                    rows: rows()?,
                    degree_along: degree(1, usual.degree_along)?,
                    degree_up: degree(2, usual.degree_up)?,
                    weights: or_usual(
                        self.arg(3),
                        |own| each(own, |row| each(row, number)).map(Some),
                        || None,
                    )?,
                    closed_rows: is_ring(self.arg(4))?,
                    closed_columns: is_ring(self.arg(5))?,
                    knots_along: numbers(6)?,
                    knots_up: numbers(7)?,
                }
            }
            "loft" => {
                let usual = GuidedLoft::default();
                let pull =
                    |i, usual| or_usual(self.arg(i), number, || Number(Formula::number(usual)));
                Surface::Loft {
                    outlines: each(self.arg(0)?, Node::wiring)?,
                    start: border(self.arg(1))?,
                    end: border(self.arg(2))?,
                    start_pull: pull(3, usual.start_pull)?,
                    end_pull: pull(4, usual.end_pull)?,
                    guides: wires(5)?,
                    bulge: or_usual(self.arg(6), far, || Distance(Formula::fixed(usual.bulge)))?,
                }
            }
            "swept_surface" if self.arg(0)?.items().is_some() => Surface::SweepBetween {
                stops: each(self.arg(0)?, |stop| {
                    (stop.call() == "drawing_at").then_some(())?;
                    Some(OutlineStop {
                        share: number(stop.arg(0)?)?,
                        outline: stop.arg(1)?.skin_outline()?,
                    })
                })?,
                along: self.surface_path(self.arg(6))?,
            },
            "swept_surface" => Surface::Sweep {
                outline: self.arg(0)?.skin_outline()?,
                along: self.surface_path(None)?,
            },
            "patch" => Surface::Patch {
                outline: self.arg(0)?.wiring()?,
                points: or_usual(self.arg(1), |own| each(own, Node::place), Vec::new)?,
                guides: wires(2)?,
                facing: or_usual(self.arg(3), |own| way(own).map(Some), || None)?,
            },
            _ => return None,
        })
    }

    /// One node of an implicit shape. `shape` numbers the nodes that it builds on
    fn implicit(
        &self,
        shape: &mut impl FnMut(&Node) -> Option<NodeId>,
    ) -> Option<ImplicitNode<Planned>> {
        let arg = |i| self.arg(i);
        let size = |i| long(self.arg(i)?);
        Some(match self.call() {
            "implicit_sphere" => ImplicitNode::Sphere { radius: size(0)? },
            "implicit_box" => match arg(3) {
                None => ImplicitNode::Block {
                    width: size(0)?,
                    depth: size(1)?,
                    height: size(2)?,
                },
                Some(radius) => ImplicitNode::RoundedBlock {
                    width: size(0)?,
                    depth: size(1)?,
                    height: size(2)?,
                    radius: long(radius)?,
                },
            },
            "implicit_cylinder" => ImplicitNode::Cylinder {
                radius: size(0)?,
                height: size(1)?,
            },
            "implicit_cone" => ImplicitNode::Cone {
                radius: size(0)?,
                height: size(1)?,
            },
            "implicit_torus" => ImplicitNode::Torus {
                ring: size(0)?,
                tube: size(1)?,
            },
            "capsule" => ImplicitNode::Capsule {
                from: arg(0)?.place()?,
                to: arg(1)?.place()?,
                radius: size(2)?,
            },
            "half_space" => ImplicitNode::HalfSpace {
                plane: on(arg(0)?)?,
            },
            "sweep" => ImplicitNode::Sweep {
                path: each(arg(0)?, Node::place)?,
                profile: shape(arg(1)?)?,
                closed: or_usual(arg(2), Node::truth, || false)?,
            },
            "lattice" => ImplicitNode::Lattice {
                kind: match arg(0)?.call() {
                    "Gyroid" => LatticeKind::Gyroid,
                    "SchwarzP" => LatticeKind::SchwarzP,
                    "Diamond" => LatticeKind::Diamond,
                    _ => return None,
                },
                period: graded(arg(1)?, shape)?,
                wall: graded(arg(2)?, shape)?,
            },
            "struts" => ImplicitNode::Struts {
                period: size(0)?,
                radius: graded(arg(1)?, shape)?,
            },
            "join" => ImplicitNode::Join {
                a: shape(arg(0)?)?,
                b: shape(arg(1)?)?,
            },
            "cut" => ImplicitNode::Cut {
                base: shape(arg(0)?)?,
                tool: shape(arg(1)?)?,
            },
            "common" => ImplicitNode::Common {
                a: shape(arg(0)?)?,
                b: shape(arg(1)?)?,
            },
            "smooth_join" => ImplicitNode::SmoothJoin {
                a: shape(arg(0)?)?,
                b: shape(arg(1)?)?,
                width: graded(arg(2)?, shape)?,
            },
            "smooth_cut" => ImplicitNode::SmoothCut {
                base: shape(arg(0)?)?,
                tool: shape(arg(1)?)?,
                width: far(arg(2)?)?,
            },
            "smooth_common" => ImplicitNode::SmoothCommon {
                a: shape(arg(0)?)?,
                b: shape(arg(1)?)?,
                width: far(arg(2)?)?,
            },
            "offset" => ImplicitNode::Offset {
                shape: shape(arg(0)?)?,
                distance: graded(arg(1)?, shape)?,
            },
            "wall" => ImplicitNode::Wall {
                shape: shape(arg(0)?)?,
                half: graded(arg(1)?, shape)?,
            },
            "moved" => ImplicitNode::Moved {
                shape: shape(arg(0)?)?,
                by: Motion(arg(1)?.motion()?),
            },
            _ => return None,
        })
    }

    /// All nodes of an implicit shape, each once and after those that it builds on
    fn implicit_graph(&self) -> Option<ImplicitGraph<Planned>> {
        let mut nodes = vec![];
        let mut places = BTreeMap::new();
        let mut pending = vec![self];
        while let Some(own) = pending.last().copied() {
            if places.contains_key(&own.site()) {
                pending.pop();
                continue;
            }
            let mut inputs = vec![];
            let node = own.implicit(&mut |shape| {
                inputs.push(shape.site());
                Some(places.get(&shape.site()).copied().unwrap_or(NodeId(0)))
            })?;
            let is_missing =
                |arg: &&Node| inputs.contains(&arg.site()) && !places.contains_key(&arg.site());
            let count = pending.len();
            pending.extend(own.shapes_below().filter(is_missing));
            if pending.len() > count {
                continue;
            }
            if inputs.iter().any(|input| !places.contains_key(input)) {
                return None;
            }
            places.insert(own.site(), NodeId(nodes.len()));
            nodes.push(node);
            pending.pop();
        }
        ImplicitGraph::new(nodes).ok()
    }

    /// The arguments of a shape, and those of its lengths that change with another shape
    fn shapes_below(&self) -> impl Iterator<Item = &Node> {
        let own = (0..3).filter_map(|i| self.arg(i));
        own.flat_map(|arg| {
            let away = (arg.call() == "graded_away_from").then(|| arg.arg(0));
            std::iter::once(arg).chain(away.flatten())
        })
    }

    fn base(&self) -> Option<Base<Planned>> {
        if let Some(solid) = self.given_solid() {
            return Some(Base::Imported { solid: Seed(solid) });
        }
        let solid = self.operand(key("stock"), &mut FeatureNames::new(self)?)?;
        Some(Base::Solid {
            solid: Nested(solid),
        })
    }

    /// The recipe of a free-form solid, or of a solid from a file that other steps change
    pub(super) fn freeform_body(&self) -> Option<Box<Body>> {
        if self.given_solid().is_some() {
            return Some(Box::new(Body::Stock { base: self.base()? }));
        }
        let surface = || self.arg(0)?.free_surface();
        Some(Box::new(match self.call() {
            "extrude_shaped" => {
                let usual = ExtrudeOptions::default();
                Body::ShapedExtrude {
                    section: Section(PlannedSection {
                        on: or_usual(self.arg(2), Node::plane, PlannedPlane::xy)?,
                        sketch: self.arg(0)?.profile_sketch()?,
                    }),
                    height: long(self.arg(1)?)?,
                    twist: or_usual(self.arg(3), turn, || Turn(Formula::fixed(usual.twist)))?,
                    end_scale: or_usual(self.arg(4), number, || {
                        Number(Formula::number(usual.end_scale))
                    })?,
                    eased: or_usual(self.arg(5), Node::truth, || usual.is_eased)?,
                    taper: or_usual(self.arg(6), turn, || Turn(Formula::fixed(usual.taper)))?,
                    back: or_usual(self.arg(7), far, || Distance(Formula::fixed(usual.back)))?,
                }
            }
            "filled" => Body::Surface {
                surface: surface()?,
                closing: Closing::Filled {},
            },
            "down_to" => Body::Surface {
                surface: surface()?,
                closing: Closing::DownTo {
                    floor: on(self.arg(1)?)?,
                },
            },
            "with_thickness" => Body::Surface {
                surface: surface()?,
                closing: Closing::Wall {
                    thickness: long(self.arg(1)?)?,
                    side: match self.arg(2)?.call() {
                        "Front" => SurfaceSide::Front,
                        "Back" => SurfaceSide::Back,
                        "Middle" => SurfaceSide::Middle,
                        _ => return None,
                    },
                },
            },
            "to_solid" => Body::Implicit {
                shape: self.arg(0)?.implicit_graph()?,
                sampling: cells(self.arg(1))?,
            },
            "frame" => Body::TrimFrame {
                bars: each(self.arg(0)?, |bar| {
                    (bar.call() == "bar").then_some(())?;
                    Some(FrameBar {
                        from: bar.arg(0)?.place()?,
                        to: bar.arg(1)?.place()?,
                        radius: long(bar.arg(2)?)?,
                    })
                })?,
                ball: or_usual(self.arg(1), |own| long(own).map(Some), || None)?,
                trim: self.arg(2)?.base()?,
                several: or_usual(
                    self.arg(3),
                    |own| match own.call() {
                        "One" => Some(false),
                        "Several" => Some(true),
                        _ => None,
                    },
                    || false,
                )?,
            },
            "voxel_repaired" => {
                let Kind::Given(Given::Scan(scan)) = &self.arg(0)?.kind else {
                    return None;
                };
                let places = scan.triangles().into_iter();
                let places: Vec<_> = places.map(|own| own.map(Into::into)).collect();
                Body::VoxelRepair {
                    input: Damaged::Triangles {
                        triangles: FixedTriangles::new(places),
                    },
                    sampling: cells(self.arg(1))?,
                    leave_out_thin: match self.arg(2).map(Node::call) {
                        None | Some("Refuse") => false,
                        Some("LeaveOut") => true,
                        Some(_) => return None,
                    },
                }
            }
            _ => return None,
        }))
    }

    /// An edit of a feature that was found on the solid that it changes
    pub(super) fn feature_edit(&self) -> Option<Box<FreeformEdit<Planned>>> {
        let solid = self.arg(0)?.site();
        let found = self.arg(1)?;
        let (query, pick) = match &found.kind {
            Kind::Given(Given::Feature(own)) if own.on == solid => {
                (own.query.clone(), own.pick.clone())
            }
            _ if found.arg(0)?.site() == solid => {
                let pick = match found.call() {
                    "find_feature" => FeaturePick::Only {},
                    "nearest_feature" => FeaturePick::Nearest {
                        place: found.arg(2)?.place()?,
                    },
                    _ => return None,
                };
                (found.arg(1)?.feature_query()?, pick)
            }
            _ => return None,
        };
        let size = self.arg(2)?;
        let change = match (self.call(), size.call()) {
            ("move_feature", _) => FeatureChange::Move { by: size.place()? },
            ("resize_feature", _) => FeatureChange::Resize {
                radius: long(size)?,
            },
            ("change_edge", "Sharp") => FeatureChange::Sharp {},
            ("change_edge", "Round") => FeatureChange::Round {
                radius: long(size.arg(0)?)?,
            },
            ("change_edge", "Chamfer") => FeatureChange::Chamfer {
                size: long(size.arg(0)?)?,
            },
            _ => return None,
        };
        Some(Box::new(FreeformEdit::Feature {
            query,
            pick,
            change,
        }))
    }

    fn feature_query(&self) -> Option<FeatureQuery<Planned>> {
        let mut rules = vec![];
        let mut own = self;
        // from the last condition to the first one
        while own.call() != "features" {
            let is = |shape| FeatureRule::Is { shape };
            rules.push(match own.call() {
                "holes" => is(FoundShape::Hole),
                "slots" => is(FoundShape::Slot),
                "pockets" => is(FoundShape::Pocket),
                "bosses" => is(FoundShape::Boss),
                "posts" => is(FoundShape::Post),
                "rounds" => is(FoundShape::Round),
                "chamfers" => is(FoundShape::Chamfer),
                "balls" => is(FoundShape::Ball),
                "through" => FeatureRule::Through { through: true },
                "blind" => FeatureRule::Through { through: false },
                "with_radius" => FeatureRule::Radius {
                    radius: long(own.arg(1)?)?,
                },
                "at" => FeatureRule::At {
                    place: own.arg(1)?.place()?,
                },
                "along" => FeatureRule::Along {
                    way: way(own.arg(1)?)?,
                    // as far as `FeatureFinder::along` lets an axis lean
                    off: or_usual(own.arg(2), turn, || Turn(Formula::degrees(0.1)))?,
                },
                "within" => FeatureRule::Within {
                    a: own.arg(1)?.place()?,
                    b: own.arg(2)?.place()?,
                },
                "any_of" => FeatureRule::Any {
                    of: each(own.arg(1)?, Node::feature_query)?,
                },
                "not" => FeatureRule::Not {
                    query: own.arg(1)?.feature_query()?,
                },
                "and" => {
                    let other = own.arg(1)?.feature_query()?;
                    rules.extend(other.rules.into_iter().rev());
                    own = own.arg(0)?;
                    continue;
                }
                "or" => {
                    let either = [own.arg(0)?, own.arg(1)?];
                    let of = either.map(Node::feature_query);
                    let of = of.into_iter().collect::<Option<_>>()?;
                    rules.push(FeatureRule::Any { of });
                    break;
                }
                _ => return None,
            });
            own = own.arg(0)?;
        }
        rules.reverse();
        Some(FeatureQuery { rules })
    }
}

fn drawn(own: PlannedProfile2d, plane: On<Planned>) -> Option<Curve<Planned>> {
    let PlannedProfile2d::Path {
        start, segments, ..
    } = own
    else {
        return None;
    };
    let spot = |[x, y]: [Formula; 2]| Spot {
        x: Distance(x),
        y: Distance(y),
    };
    let step = |own| match own {
        PlannedSegment2d::LineTo { x, y } => PathStep {
            through: None,
            to: spot([x, y]),
        },
        PlannedSegment2d::ArcTo { through, x, y } => PathStep {
            through: Some(spot(through)),
            to: spot([x, y]),
        },
    };
    Some(Curve::Drawn {
        plane,
        start: spot(start),
        steps: segments.into_iter().map(step).collect(),
    })
}
