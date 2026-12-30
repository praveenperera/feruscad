//! What free-form steps, feature edits and repairs remember of their arguments, and the shared
//! recipes that come from it.
//!
//! A step records its arguments in the same recipe types that the model has, with [`Recorded`]
//! terms. So lowering only translates leaves and cannot lose an option.
use std::collections::HashMap;
use std::convert::Infallible;

use feruscad_files::parametric::freeform_topo::{
    self as shared, Axis3, Base, Closing, Curve, Damaged, Distance, FeatureChange, FeaturePick,
    FeatureQuery, FeatureRule, FixedTriangles, FoundShape, FrameBar, FreeformBody, FreeformEdit,
    ImplicitGraph, ImplicitNode, LoftBorder, Measure, Motion, Nested, NodeId, Number, On,
    OutlineStop, PathFrame, PathSize, PathStep, PathTwist, Planned, Point, Positive, ScaleStop,
    Section, Seed, Spot, Surface, SurfacePath, Term, Terms, Translate, Turn, TurnStop, Way, Wiring,
};
use feruscad_files::parametric::{
    PlannedPart, PlannedPlane, PlannedSection, PlannedSketch, SurfaceSide,
};
use feruscad_kernel::{self as kernel, Affine, LineEnds, ORIGIN, SpaceCurve, SurfaceOptions};

use super::*;
use crate::fault::InStep;
use crate::field::{Resolution, Sampling};
use crate::parametric::{DrawingRecipe, LoopRecipe, PathRecipe, ScopeTag};
use crate::wire::{Wire, WireRecipe};
use crate::{
    Angle, Bar, ControlOptions, DrawingAt, EdgeFinish, FrameBodies, FrameOptions, GuidedLoft,
    LoftEnd, PatchOptions, PathEnds, Solid, SurfaceSweep, SweepFrame, SweepSize, SweepTwist,
    ThinParts, WallSide,
};

/// The arguments of a step, or why the model cannot hold them
pub(crate) type Record<T> = std::result::Result<T, &'static str>;

/// The terms of a program that ran
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Recorded;

impl Terms for Recorded {
    type Size = Given;
    type Plane = Shared<Plane>;
    type Section = Shared<Drawn>;
    type Outline = Shared<DrawingRecipe>;
    type Way = crate::Direction;
    type Motion = Travel;
    type Stock = usize;
    type Seed = Arc<kernel::Solid>;
    type Sampling = Spacing;
}

/// A number that a program gave, in mm, degrees or without a unit
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Given {
    /// One of many in a table, or the outcome of a function. It gets no parameter
    Fixed(f64),
    /// A size that gets a parameter. Clones are the same size, so they share it
    Size(Arc<f64>),
    /// A length with a formula
    Dim(Dim<Length>),
}

/// Something that has parameters at its address, so that all of its users share them
#[derive(Debug)]
pub(crate) struct Shared<T>(Arc<T>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Shared<T> {
    fn new(own: T) -> Self {
        Self(Arc::new(own))
    }
}

/// A drawing where it lies in space
#[derive(Debug)]
pub(crate) struct Drawn {
    drawing: DrawingRecipe,
    plane: Plane,
}

/// A rigid motion
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Travel {
    Shift([Given; 3]),
    Placed(PlannedTransform),
}

/// The cells of a grid
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spacing {
    cells: Cells,
    padding: Option<Given>,
}

#[derive(Clone, Debug, PartialEq)]
enum Cells {
    Size(Given),
    Across(Given),
}

type Body = FreeformBody<Recorded>;
type Rule = FeatureRule<Recorded>;

fn given(x: f64) -> Given {
    Given::Size(Arc::new(x))
}

fn long(length: Length) -> Positive<Recorded> {
    Positive(given(length.in_mm()))
}

fn far(length: Length) -> Distance<Recorded> {
    Distance(given(length.in_mm()))
}

fn turn(angle: Angle) -> Turn<Recorded> {
    Turn(given(angle.in_degrees()))
}

fn number(x: f64) -> Number<Recorded> {
    Number(given(x))
}

fn fixed(x: f64) -> Number<Recorded> {
    Number(Given::Fixed(x))
}

fn point(at: Point3) -> Point<Recorded> {
    let V3 { x, y, z } = at.into();
    Point([x, y, z].map(given))
}

fn points(all: &[Point3]) -> Vec<Point<Recorded>> {
    all.iter().copied().map(point).collect()
}

fn fixed_point(V3 { x, y, z }: V3) -> Point<Recorded> {
    Point([x, y, z].map(Given::Fixed))
}

fn driven(size: &Dim<Length>) -> Given {
    if size.is_literal() {
        given(size.value().in_mm())
    } else {
        Given::Dim(size.clone())
    }
}

fn driven_point(at: &DimPoint3) -> Point<Recorded> {
    Point([&at.x, &at.y, &at.z].map(driven))
}

/// Corners in a row, of which the last one stays the first one for every size if it is that now
fn chain(mut corners: Vec<Point<Recorded>>, is_closed: bool) -> Vec<Point<Recorded>> {
    if is_closed && corners.len() > 1 {
        let start = corners[0].clone();
        corners.pop();
        corners.push(start);
    }
    corners
}

pub(crate) fn sampling(own: Sampling) -> shared::Cells<Recorded> {
    let count = |n: usize| given(n as f64);
    shared::Cells(Spacing {
        cells: match own.1 {
            Resolution::Cell(size) => Cells::Size(given(size.in_mm())),
            Resolution::Across(cells) => Cells::Across(count(cells)),
        },
        padding: own.2.map(count),
    })
}

/// The scopes behind the formulas of a recipe
struct Tags(ScopeTag);

impl Tags {
    fn of<T: Term<Recorded, Recorded> + Clone>(own: &T) -> ScopeTag {
        let mut tags = Self(ScopeTag::Literal);
        let Ok(_) = own.clone().translate("", &mut tags);
        tags.0
    }

    fn seen<T>(&mut self, own: T, tag: ScopeTag) -> std::result::Result<T, Infallible> {
        self.0 = self.0.with(tag);
        Ok(own)
    }
}

impl Translate<Recorded, Recorded> for Tags {
    type Error = Infallible;
    fn size(
        &mut self,
        _: Measure,
        _: &'static str,
        size: Given,
    ) -> std::result::Result<Given, Infallible> {
        let tag = match &size {
            Given::Dim(own) => own.tag(),
            Given::Fixed(_) | Given::Size(_) => ScopeTag::Literal,
        };
        self.seen(size, tag)
    }
    fn plane(&mut self, own: Shared<Plane>) -> std::result::Result<Shared<Plane>, Infallible> {
        Ok(own)
    }
    fn section(&mut self, own: Shared<Drawn>) -> std::result::Result<Shared<Drawn>, Infallible> {
        let tag = own.0.drawing.tag();
        self.seen(own, tag)
    }
    fn outline(
        &mut self,
        own: Shared<DrawingRecipe>,
    ) -> std::result::Result<Shared<DrawingRecipe>, Infallible> {
        let tag = own.0.tag();
        self.seen(own, tag)
    }
    fn way(&mut self, own: crate::Direction) -> std::result::Result<crate::Direction, Infallible> {
        Ok(own)
    }
    fn motion(&mut self, own: Travel) -> std::result::Result<Travel, Infallible> {
        Ok(own)
    }
    fn stock(&mut self, own: usize) -> std::result::Result<usize, Infallible> {
        Ok(own)
    }
    fn seed(
        &mut self,
        own: Arc<kernel::Solid>,
    ) -> std::result::Result<Arc<kernel::Solid>, Infallible> {
        Ok(own)
    }
    fn sampling(&mut self, own: Spacing) -> std::result::Result<Spacing, Infallible> {
        Ok(own)
    }
}

/// A recorded step with the scope that its formulas need
#[derive(Debug)]
pub(crate) struct Freeform<T> {
    recipe: Record<T>,
    tag: ScopeTag,
}

impl<T: Term<Recorded, Recorded> + Clone> Freeform<T> {
    fn new(recipe: Record<T>) -> Self {
        let tag = recipe.as_ref().map_or(ScopeTag::Literal, Tags::of);
        Self { recipe, tag }
    }
}

impl<T> Freeform<T> {
    pub(crate) fn tag(&self) -> ScopeTag {
        self.tag
    }
}

impl Solid {
    fn recorded(self, step: &str, recipe: Record<Body>, tools: &[&Self]) -> crate::Result<Self> {
        let recipe = Freeform::new(recipe);
        recipe.tag.unmixed().step(step)?;
        Ok(self.wave(crate::parametric::Wave::Freeform(Box::new(recipe)), tools))
    }

    pub(crate) fn of_surface(
        self,
        surface: &Record<Surface<Recorded>>,
        closing: Closing<Recorded>,
    ) -> crate::Result<Self> {
        let recipe = surface
            .clone()
            .map(|surface| Body::Surface { surface, closing });
        self.recorded("free surface", recipe, &[])
    }

    pub(crate) fn of_implicit(
        self,
        shape: &Arc<ImplicitRecipe>,
        cells: Sampling,
    ) -> crate::Result<Self> {
        let recipe = Body::Implicit {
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
        let recipe = Body::ShapedExtrude {
            section: section(drawing.clone(), plane),
            height: long(height),
            twist: turn(options.twist),
            end_scale: number(options.end_scale),
            eased: options.is_eased,
            taper: turn(options.taper),
            back: far(options.back),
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
        let (trim, tools) = base(trim);
        let recipe = Body::TrimFrame {
            bars: bars.collect(),
            ball: how.ball.map(long),
            several: how.bodies == FrameBodies::Several,
            trim,
        };
        self.recorded("wire frame", Ok(recipe), &tools)
    }

    pub(crate) fn of_repaired_triangles(
        self,
        triangles: Vec<[V3; 3]>,
        cells: Sampling,
        thin: ThinParts,
    ) -> crate::Result<Self> {
        let recipe = Body::VoxelRepair {
            input: Damaged::Triangles {
                triangles: FixedTriangles::new(triangles),
            },
            sampling: sampling(cells),
            leave_out_thin: thin == ThinParts::LeaveOut,
        };
        self.recorded("voxel repair", Ok(recipe), &[])
    }

    fn edited_freely(self, before: &Self, edit: Record<FreeformEdit<Recorded>>) -> Self {
        self.wave_edit(
            before,
            crate::parametric::Edit::Freeform(Box::new(Freeform::new(edit))),
        )
    }

    pub(crate) fn of_voxel_repair(self, before: &Self, cells: Sampling, thin: ThinParts) -> Self {
        self.edited_freely(
            before,
            Ok(FreeformEdit::VoxelRepair {
                sampling: sampling(cells),
                leave_out_thin: thin == ThinParts::LeaveOut,
            }),
        )
    }

    fn of_feature(self, before: &Self, found: &FoundBy, change: FeatureChange<Recorded>) -> Self {
        self.edited_freely(
            before,
            Ok(FreeformEdit::Feature {
                query: found.query.clone(),
                pick: found.pick.clone(),
                change,
            }),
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

fn section(drawing: DrawingRecipe, plane: crate::Plane) -> Section<Recorded> {
    let plane = plane.0;
    Section(Shared::new(Drawn { drawing, plane }))
}

fn alone(outer: &LoopRecipe) -> shared::Outline<Recorded> {
    shared::Outline(Shared::new(DrawingRecipe {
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

/// An input of a step, with the solids whose recipes it refers to
/// Why a step cannot go on from this one
pub(super) fn no_stock(recipe: &Recipe, otherwise: &str) -> Error {
    use crate::parametric::{Edit, Wave};
    let is_freeform = match recipe {
        Recipe::Wave { source, .. } => matches!(**source, Wave::Freeform(_)),
        Recipe::Edit { edit, .. } => matches!(**edit, Edit::Freeform(_)),
        _ => return Error::unsupported(otherwise),
    };
    Error::unsupported(if is_freeform {
        "only edits of its faces and features can follow a free-form solid, a repair or a feature \
         edit"
    } else {
        "a hull, a blend and a pattern take solids of plain features, without a simplify, a split, \
         a lattice or a surface detail in them"
    })
}

fn base(solid: &Solid) -> (Base<Recorded>, Vec<&Solid>) {
    if is_import(solid.recipe()) {
        let solid = Seed(Arc::clone(&solid.0));
        return (Base::Imported { solid }, Vec::new());
    }
    (Base::Solid { solid: Nested(0) }, vec![solid])
}

/// The recipe of a wire that is one curve
pub(crate) fn curve(own: Curve<Recorded>) -> WireRecipe {
    WireRecipe::Curves(Arc::new(Wiring { pieces: vec![own] }))
}

pub(crate) fn curves_tag(own: &Wiring<Recorded>) -> ScopeTag {
    Tags::of(own)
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
        section: section(drawing, plane),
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
        plane: On(Shared::new(plane.0)),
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
    let floor = On(Shared::new(floor.0));
    Closing::DownTo { floor }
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
        On(Shared::new(own.0))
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

struct Lowering<'p, 's> {
    plan: &'p mut Plan<'s>,
    tools: &'p [Arc<Recipe>],
    name: &'p Key,
}

impl Lowering<'_, '_> {
    fn sketch(&mut self, drawing: &DrawingRecipe) -> Result<PlannedSketch> {
        let (shift, drawing) = drawing.anchored()?;
        if shift != Point2::ORIGIN.into() {
            return Err(Error::unsupported(
                "a formula moves the solved sketch of this outline",
            ));
        }
        drawing.sketch(self.plan.sizes)
    }

    fn face(&mut self, plane: &Plane) -> PlannedPlane {
        let origin = [Formula::mm(0.), Formula::mm(0.)];
        shapes::section_plane(plane, None, origin, self.plan.sizes)
    }
}

impl Translate<Recorded, Planned> for Lowering<'_, '_> {
    type Error = Error;

    fn size(&mut self, measure: Measure, label: &'static str, size: Given) -> Result<Formula> {
        let sizes = &mut *self.plan.sizes;
        Ok(match (size, measure) {
            (Given::Dim(own), _) => exact(&own),
            (Given::Fixed(x), Measure::Positive | Measure::Length) => Formula::mm(x),
            (Given::Fixed(x), Measure::Angle) => Formula::degrees(x),
            (Given::Fixed(x), Measure::Number) => Formula::number(x),
            (Given::Size(x), Measure::Positive | Measure::Length) => {
                sizes.size(&*x, label, &Dim::fixed(Length::mm(*x)))
            }
            (Given::Size(x), Measure::Angle) => {
                sizes.size(&*x, label, &Dim::fixed(Angle::degrees(*x)))
            }
            (Given::Size(x), Measure::Number) => sizes.size(&*x, label, &Dim::fixed(*x)),
        })
    }

    fn plane(&mut self, plane: Shared<Plane>) -> Result<PlannedPlane> {
        Ok(self.face(&plane.0))
    }

    fn section(&mut self, section: Shared<Drawn>) -> Result<PlannedSection> {
        Ok(PlannedSection {
            on: self.face(&section.0.plane),
            sketch: self.sketch(&section.0.drawing)?,
        })
    }

    fn outline(&mut self, outline: Shared<DrawingRecipe>) -> Result<PlannedSketch> {
        self.sketch(&outline.0)
    }

    fn way(&mut self, way: crate::Direction) -> Result<PlannedDirection> {
        Ok(direction(way))
    }

    fn motion(&mut self, by: Travel) -> Result<PlannedTransform> {
        let [x, y, z] = match by {
            Travel::Placed(own) => return Ok(own),
            Travel::Shift(by) => by,
        };
        let mut size = |own| self.size(Measure::Length, "by", own);
        Ok(PlannedTransform::Translate([size(x)?, size(y)?, size(z)?]))
    }

    fn stock(&mut self, tool: usize) -> Result<Operand> {
        self.plan.operand(&self.tools[tool], self.name)
    }

    fn seed(&mut self, seed: Arc<kernel::Solid>) -> Result<Arc<kernel::Solid>> {
        Ok(seed)
    }

    fn sampling(&mut self, own: Spacing) -> Result<<Planned as Terms>::Sampling> {
        let padding = own
            .padding
            .map(|count| self.size(Measure::Number, "padding", count))
            .transpose()?;
        Ok(match own.cells {
            Cells::Size(size) => {
                let size = self.size(Measure::Positive, "cell", size)?;
                PlannedPart::sampling_cell(size, padding)
            }
            Cells::Across(count) => {
                let count = self.size(Measure::Number, "cells", count)?;
                PlannedPart::sampling_across(count, padding)
            }
        })
    }
}

impl Plan<'_> {
    pub(super) fn freeform<T: Term<Recorded, Planned> + Clone>(
        &mut self,
        own: &Freeform<T>,
        tools: &[Arc<Recipe>],
        name: &Key,
    ) -> Result<Box<T::Out>> {
        let recipe = own.recipe.clone().map_err(Error::unsupported)?;
        let mut lowering = Lowering {
            plan: self,
            tools,
            name,
        };
        recipe.translate("", &mut lowering).map(Box::new)
    }
}

/// The imported solid that a recipe starts from, with the names that it got since
pub(super) fn seed(recipe: &Recipe) -> Result<Option<FreeformBody<Planned>>> {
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
    let solid = Seed(solid);
    Ok(Some(FreeformBody::Stock {
        base: Base::Imported { solid },
    }))
}
