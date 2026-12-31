//! What free-form steps, feature edits and repairs remember of their arguments.
use std::collections::HashMap;

use feruscad_files::parametric::freeform_topo::{
    self as shared, Axis3, Closing, Curve, FeatureChange, FeaturePick, FeatureQuery, FeatureRule,
    FixedTriangles, FoundShape, FrameBar, ImplicitGraph, ImplicitNode, LoftBorder, NodeId,
    OutlineStop, PathFrame, PathSize, PathStep, PathTwist, ScaleStop, Spot, Surface, SurfacePath,
    SurfaceSide, TurnStop, Wiring,
};
use feruscad_files::parametric::solid_op::Shaping;
use feruscad_files::parametric::terms::{
    Distance, Inner, Motion, On, Outline as Laid, Point, Positive, Turn, Way,
};
use feruscad_files::parametric::{SolidEdit, SolidOp};
use feruscad_kernel::{self as kernel, Affine, LineEnds, ORIGIN, SpaceCurve, SurfaceOptions};

use super::recorded::*;
use super::*;
use crate::fault::InStep;
use crate::field::Sampling;
use crate::parametric::{DrawingRecipe, LoopRecipe, PathRecipe, ScopeTag};
use crate::wire::{Wire, WireRecipe};
use crate::{
    Angle, Bar, ControlOptions, DrawingAt, EdgeFinish, FrameBodies, FrameOptions, GuidedLoft,
    LoftEnd, PatchOptions, PathEnds, Solid, SurfaceSweep, SweepFrame, SweepSize, SweepTwist,
    ThinParts, WallSide,
};

type Rule = FeatureRule<Recorded>;

/// Corners in a row, of which the last one stays the first one for every size if it is that now
fn chain(mut corners: Vec<Point<Recorded>>, is_closed: bool) -> Vec<Point<Recorded>> {
    if is_closed && corners.len() > 1 {
        let start = corners[0].clone();
        corners.pop();
        corners.push(start);
    }
    corners
}

impl Solid {
    fn recorded(self, step: &str, op: Record<RecordedOp>, tools: &[&Self]) -> crate::Result<Self> {
        let op = Recording::new(op);
        op.tag().unmixed().step(step)?;
        Ok(self.of_op(op, tools))
    }

    pub(crate) fn of_surface(
        self,
        surface: &Record<Surface<Recorded>>,
        closing: Closing<Recorded>,
    ) -> crate::Result<Self> {
        let recipe = surface
            .clone()
            .map(|surface| SolidOp::Surface { surface, closing });
        self.recorded("free surface", recipe, &[])
    }

    pub(crate) fn of_implicit(
        self,
        shape: &Arc<ImplicitRecipe>,
        cells: Sampling,
    ) -> crate::Result<Self> {
        let recipe = SolidOp::Implicit {
            shape: shape.graph(),
            sampling: sampling(cells),
        };
        self.recorded("implicit solid", Ok(recipe), &[])
    }

    pub(crate) fn of_shaped_extrude(
        self,
        drawing: &DrawingRecipe,
        plane: crate::Plane,
        height: Length,
        options: &crate::ExtrudeOptions,
    ) -> crate::Result<Self> {
        let recipe = SolidOp::Extrude {
            area: area(drawing.clone(), plane),
            height: far(height),
            shaping: Some(Shaping {
                twist: turn(options.twist),
                end_scale: number(options.end_scale),
                eased: options.is_eased,
                taper: turn(options.taper),
                back: far(options.back),
            }),
        };
        self.recorded("shaped extrude", Ok(recipe), &[])
    }

    pub(crate) fn of_trimmed_frame(
        self,
        places: &[V3],
        pairs: &[(usize, usize)],
        bars: &[Bar],
        how: &FrameOptions,
        trim: &Self,
    ) -> crate::Result<Self> {
        let places: Vec<_> = places.iter().map(|&at| point(at.into())).collect();
        let bars = pairs.iter().zip(bars).map(|(&(from, to), bar)| FrameBar {
            from: places[from].clone(),
            to: places[to].clone(),
            radius: long(bar.radius),
        });
        let (trim, tools) = input(trim);
        let recipe = SolidOp::Frame {
            bars: bars.collect(),
            ball: how.ball.map(long),
            several: how.bodies == FrameBodies::Several,
            trim: Some(trim),
        };
        self.recorded("wire frame", Ok(recipe), &tools)
    }

    pub(crate) fn of_repaired_triangles(
        self,
        triangles: Vec<[V3; 3]>,
        cells: Sampling,
        thin: ThinParts,
    ) -> crate::Result<Self> {
        let recipe = SolidOp::RepairedTriangles {
            triangles: FixedTriangles::new(triangles),
            sampling: sampling(cells),
            leave_out_thin: thin == ThinParts::LeaveOut,
        };
        self.recorded("voxel repair", Ok(recipe), &[])
    }

    pub(crate) fn of_voxel_repair(self, before: &Self, cells: Sampling, thin: ThinParts) -> Self {
        self.of_edit(
            before,
            SolidEdit::VoxelRepair {
                sampling: sampling(cells),
                leave_out_thin: thin == ThinParts::LeaveOut,
            },
        )
    }

    fn of_feature(self, before: &Self, found: &FoundBy, change: FeatureChange<Recorded>) -> Self {
        self.of_edit(
            before,
            SolidEdit::Feature {
                query: found.query.clone(),
                pick: found.pick.clone(),
                change,
            },
        )
    }

    pub(crate) fn of_moved_feature(self, before: &Self, found: &FoundBy, by: Point3) -> Self {
        self.of_feature(before, found, FeatureChange::Move { by: point(by) })
    }

    pub(crate) fn of_resized_feature(self, before: &Self, found: &FoundBy, radius: Length) -> Self {
        let radius = long(radius);
        self.of_feature(before, found, FeatureChange::Resize { radius })
    }

    pub(crate) fn of_changed_edge(
        self,
        before: &Self,
        found: &FoundBy,
        finish: EdgeFinish,
    ) -> Self {
        let change = match finish {
            EdgeFinish::Sharp => FeatureChange::Sharp {},
            EdgeFinish::Round(radius) => FeatureChange::Round {
                radius: long(radius),
            },
            EdgeFinish::Chamfer(size) => FeatureChange::Chamfer { size: long(size) },
        };
        self.of_feature(before, found, change)
    }
}

fn alone(outer: &LoopRecipe) -> Laid<Recorded> {
    outline(&Arc::new(DrawingRecipe {
        outer: outer.clone(),
        holes: Vec::new(),
    }))
}

pub(super) fn is_import(mut recipe: &Recipe) -> bool {
    while let Recipe::Named { base, .. } = recipe {
        recipe = base;
    }
    matches!(recipe, Recipe::Imported(_))
}

/// Why a step cannot go on from this one
pub(super) fn no_stock(recipe: &Recipe, otherwise: &str) -> Error {
    Error::unsupported(match recipe {
        Recipe::Op { .. } | Recipe::Edit { .. } => {
            "only edits of its faces and features can follow a free-form solid, a repair or another \
             operation of the kernel. A hull, a blend and a pattern take solids of plain features, \
             without a simplify, a split, a lattice or a surface detail in them"
        }
        _ => otherwise,
    })
}

/// An input of a step, with the solids whose recipes it refers to
fn input(solid: &Solid) -> (Inner<Recorded>, Vec<&Solid>) {
    if is_import(solid.recipe()) {
        let solid = Arc::clone(&solid.0);
        return (Inner(Within::Imported(solid)), Vec::new());
    }
    (tool(0), vec![solid])
}

/// The recipe of a wire that is one curve
pub(crate) fn curve(own: Curve<Recorded>) -> WireRecipe {
    WireRecipe::Curves(Arc::new(Wiring { pieces: vec![own] }))
}

pub(crate) fn curves_tag(own: &Wiring<Recorded>) -> ScopeTag {
    tag_of(own)
}

pub(crate) fn through(all: &[Point3]) -> WireRecipe {
    let points = points(all);
    curve(Curve::Through { points })
}

pub(crate) fn ring(all: &[Point3]) -> WireRecipe {
    let points = points(all);
    curve(Curve::Ring { points })
}

pub(crate) fn bezier(all: &[Point3]) -> WireRecipe {
    let is_closed = all.first() == all.last();
    let points = chain(points(all), is_closed);
    curve(Curve::Bezier { points })
}

pub(crate) fn bent(corners: &[Point3], radius: Length) -> WireRecipe {
    let is_closed = corners.first() == corners.last();
    let corners = chain(points(corners), is_closed);
    curve(Curve::Bent {
        corners,
        radius: long(radius),
    })
}

pub(crate) fn tangent_arc(from: Point3, leave: crate::Direction, to: Point3) -> WireRecipe {
    curve(Curve::Tangent {
        from: point(from),
        leave: Way(leave),
        to: point(to),
    })
}

pub(crate) fn circle(radius: Length, around: crate::Axis) -> WireRecipe {
    curve(Curve::Circle {
        center: point(around.through),
        axis: Way(around.direction),
        radius: long(radius),
    })
}

pub(crate) fn helix(
    radius: Length,
    pitch: Length,
    height: Length,
    hand: crate::Hand,
    around: crate::Axis,
) -> WireRecipe {
    curve(Curve::Helix {
        center: point(around.through),
        axis: Way(around.direction),
        radius: long(radius),
        pitch: long(pitch),
        height: long(height),
        left_handed: hand == crate::Hand::Left,
    })
}

pub(crate) fn laid(outline: &LoopRecipe, plane: crate::Plane) -> WireRecipe {
    let drawing = DrawingRecipe {
        outer: outline.clone(),
        holes: Vec::new(),
    };
    curve(Curve::Loop {
        area: area(drawing, plane),
    })
}

/// The lines and arcs of a path that was drawn on a plane
pub(crate) fn drawn(path: &PathRecipe, plane: crate::Plane) -> WireRecipe {
    let side = |own: &Dim<Length>| Distance(driven(own));
    let spot = |own: &DimPoint2| Spot {
        x: side(&own.x),
        y: side(&own.y),
    };
    let start = spot(&path.start);
    let is_closed = path
        .segments
        .last()
        .is_some_and(|(_, to)| *to == path.start);
    let mut steps: Vec<_> = (path.segments.iter())
        .map(|(through, to)| PathStep {
            through: through.as_ref().map(spot),
            to: spot(to),
        })
        .collect();
    if let Some(last) = steps.last_mut().filter(|_| is_closed) {
        last.to = start.clone();
    }
    curve(Curve::Drawn {
        plane: on(plane),
        start,
        steps,
    })
}

/// The curves of all wires, unless one of them has none or their formulas are of two scopes
pub(crate) fn joined(wires: &[Wire]) -> WireRecipe {
    let Ok(all) = wirings(wires) else {
        return WireRecipe::Unsupported;
    };
    let pieces = all.into_iter().flat_map(|own| own.pieces).collect();
    let recipe = WireRecipe::Curves(Arc::new(Wiring { pieces }));
    match recipe.tag() {
        ScopeTag::Conflict => WireRecipe::Unsupported,
        ScopeTag::Literal | ScopeTag::Scoped(_) => recipe,
    }
}

/// The curves of a wire, as it was made or else with the numbers that it has now
fn wiring(wire: &Wire) -> Record<Wiring<Recorded>> {
    let one = |curve| {
        Ok(Wiring {
            pieces: vec![curve],
        })
    };
    let is_closed = wire.0.is_closed();
    match &wire.1 {
        WireRecipe::Unsupported => Err("a wire has curves or formulas without an editable recipe"),
        WireRecipe::Curves(own) => Ok((**own).clone()),
        WireRecipe::Lines(corners) => one(Curve::Lines {
            points: chain(corners.iter().map(driven_point).collect(), is_closed),
        }),
        WireRecipe::Arc(three) => {
            let [from, middle, to] = three.each_ref().map(driven_point);
            one(Curve::Arc { from, middle, to })
        }
        WireRecipe::Literal => evaluated(wire.0.curves(), is_closed),
    }
}

fn evaluated(curves: &[SpaceCurve], is_closed: bool) -> Record<Wiring<Recorded>> {
    let end = |own: &SpaceCurve| match own {
        SpaceCurve::Line { to, .. } => Some(*to),
        _ => None,
    };
    if let Some(ends) = curves.iter().map(end).collect::<Option<Vec<_>>>() {
        let start = curves.iter().take(1).map(|own| own.from_point());
        let corners = start.chain(ends).map(|at| point(at.into())).collect();
        let points = chain(corners, is_closed);
        return Ok(Wiring {
            pieces: vec![Curve::Lines { points }],
        });
    }
    let pieces = curves.iter().map(|&own| match own {
        SpaceCurve::Line { from, to } => Ok(Curve::Lines {
            points: [from, to].map(fixed_point).into(),
        }),
        SpaceCurve::Bezier { from, a, b, to } => Ok(Curve::Bezier {
            points: [from, a, b, to].map(fixed_point).into(),
        }),
        SpaceCurve::Turn {
            center,
            u,
            v,
            rise,
            start,
            sweep,
            ..
        } => {
            if rise != ORIGIN {
                return Err("a helix was moved or joined, and its curve has no editable recipe");
            }
            let (along, across) = (u.len(), v.len());
            if u.dot(v).abs() > 1e-9 * along * across {
                return Err("an arc was stretched aslant, and its curve has no editable recipe");
            }
            let way = |v: V3| {
                Direction::new(v)
                    .map(|way| Way(crate::Direction(way)))
                    .map_err(|_| "an arc has no plane")
            };
            let angle = |radians: f64| Turn(Given::Fixed(radians.to_degrees()));
            Ok(Curve::Ellipse {
                center: fixed_point(center),
                axis: way(u.cross(v))?,
                start: way(u)?,
                along_start: Positive(Given::Fixed(along)),
                across_start: Positive(Given::Fixed(across)),
                from: angle(start),
                to: angle(start + sweep),
            })
        }
    });
    let pieces = pieces.collect::<Record<_>>()?;
    Ok(Wiring { pieces })
}

fn wirings(all: &[Wire]) -> Record<Vec<Wiring<Recorded>>> {
    all.iter().map(wiring).collect()
}

fn is_ring(ends: LineEnds) -> bool {
    ends == LineEnds::Ring
}

fn grid(rows: &[Vec<Point3>]) -> Vec<Vec<Point<Recorded>>> {
    let row = |row: &Vec<Point3>| row.iter().map(|&at| fixed_point(at.into())).collect();
    rows.iter().map(row).collect()
}

pub(crate) fn surface_through(rows: &[Vec<Point3>], ends: SurfaceOptions) -> Surface<Recorded> {
    Surface::Through {
        rows: grid(rows),
        closed_rows: is_ring(ends.rows),
        closed_columns: is_ring(ends.columns),
    }
}

pub(crate) fn surface_near(
    rows: &[Vec<Point3>],
    within: Length,
    ends: SurfaceOptions,
) -> Surface<Recorded> {
    Surface::Near {
        rows: grid(rows),
        within: long(within),
        closed_rows: is_ring(ends.rows),
        closed_columns: is_ring(ends.columns),
    }
}

pub(crate) fn surface_controls(
    rows: &[Vec<Point3>],
    options: &ControlOptions,
) -> Surface<Recorded> {
    let numbers = |all: &Vec<f64>| all.iter().copied().map(fixed).collect::<Vec<_>>();
    Surface::Controls {
        rows: grid(rows),
        degree_along: options.degree_along,
        degree_up: options.degree_up,
        weights: (options.weights.as_ref()).map(|rows| rows.iter().map(numbers).collect()),
        knots_along: options.knots_along.as_ref().map(numbers),
        knots_up: options.knots_up.as_ref().map(numbers),
        closed_rows: is_ring(options.ends.rows),
        closed_columns: is_ring(options.ends.columns),
    }
}

fn border(end: LoftEnd) -> LoftBorder<Recorded> {
    match end {
        LoftEnd::Free => LoftBorder::Free {},
        LoftEnd::Along(way) => LoftBorder::Along { way: Way(way) },
        LoftEnd::Leaning(angle) => LoftBorder::Leaning { angle: turn(angle) },
        LoftEnd::Point(tip) => LoftBorder::Point { tip: point(tip) },
        LoftEnd::Round(tip) => LoftBorder::Round { tip: point(tip) },
    }
}

pub(crate) fn surface_loft(outlines: &[Wire], how: &GuidedLoft) -> Record<Surface<Recorded>> {
    Ok(Surface::Loft {
        outlines: wirings(outlines)?,
        start: border(how.start),
        end: border(how.end),
        start_pull: number(how.start_pull),
        end_pull: number(how.end_pull),
        guides: wirings(&how.guides)?,
        bulge: far(how.bulge),
    })
}

fn surface_path(path: &Wire, how: &SurfaceSweep) -> Record<SurfacePath<Recorded>> {
    let turns = |stops: &[crate::TwistAt]| {
        let stop = |own: &crate::TwistAt| TurnStop {
            share: number(own.part),
            angle: turn(own.angle),
        };
        stops.iter().map(stop).collect()
    };
    let sizes = |stops: &[crate::SizeAt]| {
        let stop = |own: &crate::SizeAt| ScaleStop {
            share: number(own.part),
            x: number(own.x),
            y: number(own.y),
        };
        stops.iter().map(stop).collect()
    };
    let guide = |own: &Option<Wire>| own.as_ref().map(wiring).transpose();
    Ok(SurfacePath {
        path: wiring(path)?,
        frame: match &how.frame {
            SweepFrame::Steady => PathFrame::Steady {},
            SweepFrame::Bending => PathFrame::Bending {},
            SweepFrame::Upright(way) => PathFrame::Upright { way: Way(*way) },
            SweepFrame::Toward(aim) => PathFrame::Toward { path: wiring(aim)? },
        },
        up: Way(how.up),
        twist: match &how.twist {
            SweepTwist::None => PathTwist::None {},
            &SweepTwist::Total(angle) => PathTwist::Total { angle: turn(angle) },
            &SweepTwist::Eased(angle) => PathTwist::Eased { angle: turn(angle) },
            &SweepTwist::TurnEvery(length) => PathTwist::TurnEvery {
                length: far(length),
            },
            SweepTwist::Stops(all) => PathTwist::Stops { stops: turns(all) },
            SweepTwist::EvenStops(all) => PathTwist::EvenStops { stops: turns(all) },
        },
        size: match &how.size {
            SweepSize::Same => PathSize::Same {},
            &SweepSize::To(end) => PathSize::To { end: number(end) },
            &SweepSize::EasedTo(end) => PathSize::EasedTo { end: number(end) },
            SweepSize::Stops(all) => PathSize::Stops { stops: sizes(all) },
            SweepSize::EvenStops(all) => PathSize::EvenStops { stops: sizes(all) },
            SweepSize::WidthTo(path) => PathSize::WidthTo {
                path: wiring(path)?,
            },
            SweepSize::ReachTo(path) => PathSize::ReachTo {
                path: wiring(path)?,
            },
            SweepSize::Guides(own) => PathSize::Guides {
                right: guide(&own.right)?,
                left: guide(&own.left)?,
                top: guide(&own.top)?,
                bottom: guide(&own.bottom)?,
            },
        },
        bulge: far(how.bulge),
    })
}

pub(crate) fn surface_sweep(
    outline: &LoopRecipe,
    path: &Wire,
    how: &SurfaceSweep,
) -> Record<Surface<Recorded>> {
    Ok(Surface::Sweep {
        outline: alone(outline),
        along: surface_path(path, how)?,
    })
}

pub(crate) fn surface_sweep_between(
    stops: &[DrawingAt],
    path: &Wire,
    how: &SurfaceSweep,
) -> Record<Surface<Recorded>> {
    let stop = |own: &DrawingAt| OutlineStop {
        share: number(own.part),
        outline: alone(&own.drawing.1.outer),
    };
    Ok(Surface::SweepBetween {
        stops: stops.iter().map(stop).collect(),
        along: surface_path(path, how)?,
    })
}

pub(crate) fn surface_patch(outline: &Wire, options: &PatchOptions) -> Record<Surface<Recorded>> {
    Ok(Surface::Patch {
        outline: wiring(outline)?,
        points: points(&options.points),
        guides: wirings(&options.guides)?,
        facing: options.facing.map(Way),
    })
}

pub(crate) fn wall(thickness: Length, side: WallSide) -> Closing<Recorded> {
    Closing::Wall {
        thickness: long(thickness),
        side: match side {
            WallSide::Front => SurfaceSide::Front,
            WallSide::Back => SurfaceSide::Back,
            WallSide::Middle => SurfaceSide::Middle,
        },
    }
}

pub(crate) fn down_to(floor: crate::Plane) -> Closing<Recorded> {
    Closing::DownTo { floor: on(floor) }
}

/// A node of an implicit shape. Its [`NodeId`]s count its own inputs
#[derive(Debug)]
pub(crate) struct ImplicitRecipe {
    node: ImplicitNode<Recorded>,
    inputs: Vec<Arc<Self>>,
}

/// The inputs of a node in the making
#[derive(Default)]
pub(crate) struct Inputs(Vec<Arc<ImplicitRecipe>>);

impl Inputs {
    pub(crate) fn add(&mut self, shape: &Arc<ImplicitRecipe>) -> NodeId {
        self.0.push(Arc::clone(shape));
        NodeId(self.0.len() - 1)
    }
}

impl ImplicitRecipe {
    pub(crate) fn new(
        node: impl FnOnce(&mut Inputs) -> ImplicitNode<Recorded>,
    ) -> Arc<ImplicitRecipe> {
        let mut inputs = Inputs::default();
        let node = node(&mut inputs);
        let inputs = inputs.0;
        Arc::new(Self { node, inputs })
    }

    /// All nodes that it needs, each once and after its inputs
    fn graph(self: &Arc<Self>) -> ImplicitGraph<Recorded> {
        let mut nodes = Vec::new();
        let mut places: HashMap<*const Self, usize> = HashMap::new();
        let mut pending = vec![self];
        while let Some(own) = pending.last().copied() {
            if places.contains_key(&Arc::as_ptr(own)) {
                pending.pop();
                continue;
            }
            let count = pending.len();
            let is_new = |input: &&Arc<Self>| !places.contains_key(&Arc::as_ptr(input));
            pending.extend(own.inputs.iter().filter(is_new));
            if pending.len() > count {
                continue;
            }
            let mut node = own.node.clone();
            for input in node.inputs_mut() {
                *input = NodeId(places[&Arc::as_ptr(&own.inputs[input.0])]);
            }
            places.insert(Arc::as_ptr(own), nodes.len());
            nodes.push(node);
            pending.pop();
        }
        ImplicitGraph::new(nodes).expect("a node comes after its inputs")
    }
}

/// Leaves of implicit shapes, which their constructors record
pub(crate) mod shape {
    use super::*;
    use crate::implicit::{Grade, Ramp};

    pub(crate) fn size(length: Length) -> Positive<Recorded> {
        long(length)
    }

    pub(crate) fn width(length: Length) -> Distance<Recorded> {
        far(length)
    }

    pub(crate) fn place(at: Point3) -> Point<Recorded> {
        point(at)
    }

    pub(crate) fn plane(own: crate::Plane) -> On<Recorded> {
        on(own)
    }

    pub(crate) fn sweep(
        path: &[Point3],
        profile: NodeId,
        ends: PathEnds,
    ) -> ImplicitNode<Recorded> {
        ImplicitNode::Sweep {
            path: points(path),
            profile,
            closed: ends == PathEnds::Closed,
        }
    }

    pub(crate) fn moved(shape: NodeId, by: Affine) -> ImplicitNode<Recorded> {
        let is_shift = Affine {
            origin: ORIGIN,
            ..by
        } == Affine::IDENTITY;
        let rigid = if is_shift {
            Some(Travel::Shift(point(by.origin.into()).0))
        } else {
            let place = Placement::new(by).ok();
            place.and_then(rigid::fixed).map(Travel::Placed)
        };
        if let Some(by) = rigid.map(Motion) {
            return ImplicitNode::Moved { shape, by };
        }
        let axis = |V3 { x, y, z }| Axis3 {
            x: fixed(x),
            y: fixed(y),
            z: fixed(z),
        };
        ImplicitNode::Mapped {
            shape,
            x: axis(by.x),
            y: axis(by.y),
            z: axis(by.z),
            to: fixed_point(by.origin),
        }
    }

    pub(crate) fn graded(own: &Grade, inputs: &mut Inputs) -> shared::Graded<Recorded> {
        let ramp = |own: &Ramp| shared::Ramp {
            from: far(own.from),
            to: far(own.to),
            first: far(own.first),
            last: far(own.last),
        };
        match own {
            Grade::Level(length) => shared::Graded::Level {
                length: far(*length),
            },
            Grade::Along(axis, own) => shared::Graded::Along {
                through: point(axis.through),
                axis: Way(axis.direction),
                ramp: ramp(own),
            },
            Grade::Around(axis, own) => shared::Graded::Around {
                through: point(axis.through),
                axis: Way(axis.direction),
                ramp: ramp(own),
            },
            Grade::From { shape, ramp: own } => shared::Graded::AwayFrom {
                shape: inputs.add(&shape.3),
                ramp: ramp(own),
            },
        }
    }
}

/// The question that a feature was the answer to
#[derive(Clone, Debug)]
pub(crate) struct FoundBy {
    query: FeatureQuery<Recorded>,
    pick: FeaturePick<Recorded>,
}

/// The conditions of a finder
#[derive(Clone, Debug, Default)]
pub(crate) struct Rules(Vec<Rule>);

impl Rules {
    #[must_use]
    pub(crate) fn with(mut self, rule: Rule) -> Self {
        self.0.push(rule);
        self
    }

    pub(crate) fn is(shape: FoundShape) -> Rule {
        FeatureRule::Is { shape }
    }

    pub(crate) fn radius(radius: Length) -> Rule {
        FeatureRule::Radius {
            radius: long(radius),
        }
    }

    pub(crate) fn along(way: crate::Direction, off: Angle) -> Rule {
        FeatureRule::Along {
            way: Way(way),
            off: turn(off),
        }
    }

    pub(crate) fn at(place: Point3) -> Rule {
        FeatureRule::At {
            place: point(place),
        }
    }

    pub(crate) fn within(a: Point3, b: Point3) -> Rule {
        FeatureRule::Within {
            a: point(a),
            b: point(b),
        }
    }

    pub(crate) fn any(others: impl IntoIterator<Item = Self>) -> Rule {
        let query = |own: Self| FeatureQuery { rules: own.0 };
        FeatureRule::Any {
            of: others.into_iter().map(query).collect(),
        }
    }

    pub(crate) fn not(other: Self) -> Rule {
        FeatureRule::Not {
            query: FeatureQuery { rules: other.0 },
        }
    }

    #[must_use]
    pub(crate) fn and(mut self, other: Self) -> Self {
        self.0.extend(other.0);
        self
    }

    fn found(&self, pick: FeaturePick<Recorded>) -> FoundBy {
        let query = FeatureQuery {
            rules: self.0.clone(),
        };
        FoundBy { query, pick }
    }

    pub(crate) fn only(&self) -> FoundBy {
        self.found(FeaturePick::Only {})
    }

    pub(crate) fn nearest(&self, to: Point3) -> FoundBy {
        self.found(FeaturePick::Nearest { place: point(to) })
    }

    pub(crate) fn listed(&self, index: usize, count: usize) -> FoundBy {
        self.found(FeaturePick::Listed { index, count })
    }
}

/// The imported solid that a recipe starts from, with the names that it got since
pub(super) fn seed(recipe: &Recipe) -> Result<Option<Arc<kernel::Solid>>> {
    if !is_import(recipe) {
        return Ok(None);
    }
    let mut names = Vec::new();
    let mut own = recipe;
    let stock = loop {
        own = match own {
            Recipe::Imported(stock) => break stock,
            Recipe::Named {
                base,
                name,
                scope: NameScope::Whole,
            } => {
                names.push(name);
                base
            }
            _ => {
                return Err(Error::unsupported(
                    "an imported solid with names for some of its faces cannot start this step",
                ));
            }
        };
    };
    let mut solid = Arc::clone(stock);
    for name in names.into_iter().rev() {
        let named = solid.named(name);
        solid = Arc::new(named.map_err(|e| Error::unsupported(e.to_string()))?);
    }
    Ok(Some(solid))
}
