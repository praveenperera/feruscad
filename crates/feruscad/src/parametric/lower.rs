use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use feruscad_files::parametric::{
    Boolean, Depth, EdgeName, FirstFeature, FirstWork, Formula, Key, Operand, PlannedAdvancedOp,
    PlannedBody, PlannedDirection, PlannedDrillHead, PlannedFeature, PlannedPlane,
    PlannedTransform, StepOrigin, Support, Work, terms,
};
use feruscad_kernel::{Direction, FaceName, FacePart, Placement, Plane, PlaneName, V3, v2};
use feruscad_units::Length;

use super::design::direction;
use super::expr::{Dim, DimPoint2, DimPoint3};
use super::sketch::{Center, Dimensions, Profile, exact};
use super::{
    EdgeOrigin, FaceOrigin, FaceWork, FinishRecipe, NameScope, ParametricError as Error,
    RecordedSolid as Recipe,
};
use super::{rigid, shapes};
use crate::machining::DimDrillHead;
use crate::{OperationKind, Point2, Point3};

type Result<T> = std::result::Result<T, Error>;

pub(super) const POSITION_MM: f64 = 1e-6;

/// A body that a model can hold, with what it lost on the way
pub(super) struct Lowered {
    pub part: feruscad_files::parametric::PlannedPart,
    pub name: Key,
    pub omissions: Vec<String>,
    /// Where the faces of the finished solid are in the plan
    pub faces: Names,
}

/// Plans the steps of one body. All of its parameters have to be of the scope behind `sizes`
///
/// After an error `sizes` can have parameters that nothing needs
pub(super) fn body(root: &Recipe, name: Key, sizes: &mut Dimensions) -> Result<Lowered> {
    let mut plan = Plan {
        reserved: BTreeMap::new(),
        used: BTreeSet::new(),
        next: 0,
        sizes,
        blind_mouths: Vec::new(),
        omissions: Vec::new(),
    };
    let mut names = Names::default();
    plan.reserve(root)?;
    let part = if solid_recipe::applies(root) {
        plan.part(root, name.clone(), &mut names)?
    } else {
        let body = plan.body(root, name.clone(), &mut names)?;
        feruscad_files::parametric::PlannedPart::from_body(name.clone(), body)
    };
    plan.check_mouths()?;
    Ok(Lowered {
        part,
        name,
        omissions: plan.omissions,
        faces: names,
    })
}

struct Plan<'a> {
    reserved: BTreeMap<Key, String>,
    used: BTreeSet<Key>,
    next: usize,
    sizes: &'a mut Dimensions,
    /// Where the stock begins for each blind drill, and where the builder said that it does
    blind_mouths: Vec<(Formula, Dim<Length>)>,
    omissions: Vec<String>,
}

fn feature_key(raw: &str) -> Result<Key> {
    Ok(raw.replace('-', "_").parse()?)
}

enum Binding {
    Unique(Key),
    Multiple,
    Omitted,
}

/// The steps of the plan by the names that the builder gave to them
#[derive(Default)]
pub(super) struct Names(BTreeMap<String, Binding>);

impl Names {
    fn merge(&mut self, other: Self) {
        for (raw, binding) in other.0 {
            self.0
                .entry(raw)
                .and_modify(|b| *b = Binding::Multiple)
                .or_insert(binding);
        }
    }

    /// The name that a face of the solid has in the model
    pub fn face(&self, face: &FaceName) -> Result<FaceName> {
        let key = match self.0.get(face.feature_name()) {
            Some(Binding::Unique(key)) => key,
            Some(Binding::Multiple) => {
                return Err(Error::unsupported(format!(
                    "{face} refers to more than one feature"
                )));
            }
            Some(Binding::Omitted) => {
                return Err(Error::unsupported(format!(
                    "{face} refers to an omitted face alias"
                )));
            }
            None => return Ok(face.clone()),
        };
        let mapped = FaceName::feature(key.as_str());
        Ok(match face.selection() {
            FacePart::All => mapped,
            FacePart::Start => mapped.start(),
            FacePart::End => mapped.end(),
            FacePart::Side { n, of } => mapped.side(n, of),
        })
    }
}

impl Plan<'_> {
    /// The model lets a blind drill start where the stock begins, so the builder has to mean the
    /// same place. A formula has to do so for every edit, and a literal follows the stock
    fn check_mouths(&self) -> Result<()> {
        let refused = |why| Err(Error::unsupported(why));
        let parameters = self.sizes.parameters()?;
        for (entry, mouth) in &self.blind_mouths {
            let gap = parameters.value_of(entry)?.value - mouth.value().in_mm();
            if gap.abs() > POSITION_MM {
                return refused("blind drill mouth is not on the stock entry plane");
            }
        }
        let scoped: Vec<_> = self
            .blind_mouths
            .iter()
            .filter(|(_, mouth)| !mouth.is_literal())
            .map(|(entry, mouth)| (entry, exact(mouth)))
            .collect();
        let pairs = scoped.iter().map(|(entry, mouth)| (*entry, mouth));
        if !self.sizes.always_agree(pairs)? {
            return refused(
                "blind drill mouth leaves the stock entry plane when a parameter changes",
            );
        }
        Ok(())
    }

    fn reserve(&mut self, root: &Recipe) -> Result<()> {
        let mut pending = vec![(root, 0)];
        let mut count = 0;
        while let Some((recipe, depth)) = pending.pop() {
            count += 1;
            if count > 1000 || depth > 32 {
                return Err(Error::unsupported(
                    "expanded construction exceeds 1000 steps or 32 nested tools",
                ));
            }
            if let Some(base) = recipe.base() {
                pending.push((base, depth));
            }
            match recipe {
                Recipe::Named { name, .. } => {
                    let Ok(key) = feature_key(name) else { continue };
                    if let Some(old) = self.reserved.insert(key.clone(), name.clone())
                        && old != *name
                    {
                        return Err(Error::KeyCollision(key));
                    }
                }
                Recipe::Imported(stock) => {
                    if depth > 0 {
                        return Err(Error::unsupported(
                            "imported stock cannot be a nested operand",
                        ));
                    }
                    for name in stock.face_names() {
                        if let Ok(key) = name.parse() {
                            self.used.insert(key);
                        }
                    }
                }
                Recipe::Pattern { pattern, .. } => pattern.check_limit()?,
                Recipe::Op { .. }
                | Recipe::Edit { .. }
                | Recipe::Blend { .. }
                | Recipe::Hull(_)
                | Recipe::Boolean { .. } => {
                    let tools = recipe.tools();
                    if tools.len() > 1000 - count {
                        return Err(Error::unsupported("too many Boolean tools or hull inputs"));
                    }
                    pending.extend(tools.iter().map(|t| (&**t, depth + 1)));
                }
                Recipe::Unsupported {
                    kind: OperationKind::Move,
                    triangles,
                } => {
                    return Err(Error::unsupported(format!(
                        "a move that mirrors, stretches or goes beyond 1 km has no editable \
                         construction ({triangles} triangles)"
                    )));
                }
                Recipe::Unsupported { kind, triangles } => {
                    return Err(Error::unsupported(format!(
                        "{} has no editable construction ({triangles} triangles)",
                        kind.name()
                    )));
                }
                _ => {}
            }
        }
        if let Some(key) = self
            .used
            .iter()
            .find(|key| self.reserved.contains_key(*key))
        {
            return Err(Error::KeyCollision(key.clone()));
        }
        Ok(())
    }

    fn fresh(&mut self) -> Key {
        loop {
            self.next += 1;
            let key: Key = format!("step_{}", self.next).parse().expect("step key");
            if !self.reserved.contains_key(&key) && self.used.insert(key.clone()) {
                return key;
            }
        }
    }

    fn step(&mut self, label: Option<&str>, names: &mut Names) -> Result<Key> {
        let Some(raw) = label else {
            return Ok(self.fresh());
        };
        let mut key = feature_key(raw)?;
        if !self.used.insert(key.clone()) {
            key = self.fresh();
            self.omissions
                .push(format!("{raw}: duplicate feature name replaced by {key}"));
        }
        names.0.insert(raw.into(), Binding::Unique(key.clone()));
        Ok(key)
    }

    fn body(&mut self, root: &Recipe, name: Key, names: &mut Names) -> Result<PlannedBody> {
        let mut chain = Vec::new();
        let mut current = root;
        let mut label = None;
        let mut shifts = Shifts::default();
        loop {
            match current {
                Recipe::Named { base, name, scope } => {
                    let feature = match scope {
                        NameScope::Whole => base.is_moved_stock(),
                        NameScope::New(before) => {
                            // Shape operations name the entire result or retain the old
                            // names. Neither can name just the newly created faces.
                            !matches!(**base, Recipe::ShapeOp { .. } | Recipe::Blend { .. })
                                && base.base().is_some_and(|own| Arc::ptr_eq(own, before))
                        }
                        NameScope::Selected(_) => false,
                    };
                    if feature {
                        label = Some(name.as_str());
                    } else {
                        chain.push((current, None));
                    }
                }
                own if own.is_move_step() => chain.push((own, None)),
                Recipe::Shift { by, .. } => shifts.0.push(by),
                _ => chain.push((current, label.take())),
            }
            let Some(base) = current.base() else { break };
            current = base;
        }
        let (first, label) = chain.pop().expect("construction starts with stock");
        let first = FirstFeature {
            name: self.step(label, names)?,
            work: self.first(first, &shifts, &name)?,
        };
        let mut then = Vec::with_capacity(chain.len());
        for (recipe, label) in chain.into_iter().rev() {
            if let Recipe::Named { name, scope, .. } = recipe {
                names.0.insert(name.clone(), Binding::Omitted);
                self.omissions.push(match scope {
                    NameScope::Selected(FaceOrigin::Named(face)) => {
                        format!("{name}: the model has no separate alias for {face}")
                    }
                    NameScope::Selected(
                        FaceOrigin::Geometric | FaceOrigin::Facing(..) | FaceOrigin::Flat,
                    ) => {
                        format!("{name}: a geometric face selection has no persistent reference")
                    }
                    NameScope::Whole | NameScope::New(_) => {
                        format!("{name}: the named faces are not one feature")
                    }
                });
            } else if let Recipe::Blend {
                other,
                radius,
                cell,
                ..
            } = recipe
            {
                let tool = self.body(other, name.clone(), &mut Names::default())?;
                let radius = self.sizes.size(recipe, "radius", radius);
                let cell = cell.as_ref().map_or_else(
                    || radius.clone() / 10.,
                    |d| self.sizes.size(recipe, "cell", d),
                );
                then.push(PlannedFeature {
                    name: self.step(label, names)?,
                    origin: StepOrigin::Authored,
                    work: Work::Advanced(PlannedAdvancedOp::Blend {
                        other: Box::new(Operand::Construction(Box::new(tool))),
                        radius,
                        cell,
                    }),
                });
            } else if let Recipe::Boolean { op, tools, .. } = recipe {
                if label.is_some() && tools.len() != 1 {
                    return Err(Error::unsupported("one name spans multiple Boolean tools"));
                }
                for tool in tools {
                    let mut local = Names::default();
                    let (seed, pattern) = match (&**tool, op) {
                        (Recipe::Pattern { base, pattern }, Boolean::Cut | Boolean::Join) => {
                            (base, Some(pattern))
                        }
                        _ => (tool, None),
                    };
                    let plan = self.body(seed, name.clone(), &mut local)?;
                    let named_tool = !local.0.is_empty();
                    names.merge(local);
                    let (key, tool) = if plan.then.is_empty() && (label.is_none() || !named_tool) {
                        let tool = shapes::operand(plan.first.work)?;
                        let key = if label.is_some() {
                            self.step(label, names)?
                        } else {
                            plan.first.name
                        };
                        (key, tool)
                    } else {
                        (
                            self.step(label, names)?,
                            Operand::Construction(Box::new(plan)),
                        )
                    };
                    then.push(PlannedFeature {
                        name: key,
                        origin: StepOrigin::Authored,
                        work: match pattern {
                            Some(pattern) => pattern.tool(self.sizes, *op, tool),
                            None => Work::Boolean { op: *op, tool },
                        },
                    });
                }
            } else {
                let work = self.work(recipe, names)?;
                then.push(PlannedFeature {
                    name: self.step(label, names)?,
                    origin: StepOrigin::Authored,
                    work,
                });
            }
        }
        Ok(PlannedBody { name, first, then })
    }

    fn first(&mut self, recipe: &Recipe, shifts: &Shifts<'_>, name: &Key) -> Result<FirstWork> {
        let sizes = &mut *self.sizes;
        let mut profile = Profile::default();
        let (on, sketch, height) = match recipe {
            Recipe::Mechanical(m) => {
                let on = shifts.plane(datum(Direction::Z)?.1, &Point2::ORIGIN.into(), sizes);
                return Ok(FirstWork::Mechanical(m.lower(on, sizes)));
            }
            Recipe::Shape(shape) => return Ok(FirstWork::Shape(shape.lower(sizes)?)),
            Recipe::Hull(tools) => {
                return shapes::hull(tools, |tool| {
                    self.body(tool, name.clone(), &mut Names::default())
                });
            }
            Recipe::Imported(stock) => return Ok(FirstWork::Imported(stock.clone())),
            Recipe::Block { size, center: at } => {
                let sides = sizes.sides(recipe, ["width", "depth"], [&size.x, &size.y]);
                let height = sizes.size(recipe, "height", &size.z);
                let center = shifts.center(at, datum(Direction::Z)?.1, sizes);
                let outer = profile.rectangle(center, sides);
                let offset = shifts.coordinate(at, Direction::Z, sizes) - height.clone() / 2.;
                (
                    PlannedPlane::xy_offset(offset),
                    profile.finish(outer, vec![])?,
                    height,
                )
            }
            Recipe::CylinderBetween { radius, from, to } => {
                let delta = [&to.x - &from.x, &to.y - &from.y, &to.z - &from.z]
                    .each_ref()
                    .map(exact);
                let [x, y, z] = delta.clone();
                let height = (x.squared() + y.squared() + z.squared()).sqrt();
                let on = shifts.axial(from, PlannedDirection::Vector(delta), sizes);
                let outer = profile.circle(
                    &DimPoint2::from(Point2::ORIGIN),
                    sizes.size(recipe, "radius", radius),
                );
                (on, profile.finish(outer, vec![])?, height)
            }
            Recipe::Cylinder {
                radius,
                height,
                at,
                axis,
            } => {
                let (on, center) = if let Ok((name, plane)) = datum(*axis) {
                    (
                        PlannedPlane::canonical_offset(name, shifts.coordinate(at, *axis, sizes)),
                        shifts.center(at, plane, sizes),
                    )
                } else {
                    (
                        shifts.axial(at, direction(crate::Direction(*axis)), sizes),
                        Center::from(&DimPoint2::from(Point2::ORIGIN)),
                    )
                };
                let outer = profile.circle(center, sizes.size(recipe, "radius", radius));
                let sketch = profile.finish(outer, vec![])?;
                (on, sketch, sizes.size(recipe, "height", height))
            }
            Recipe::Extrude {
                drawing,
                plane,
                height,
            } => {
                if height.value() <= Length::ZERO {
                    return Err(Error::unsupported(
                        "negative extrusion would reverse the named caps",
                    ));
                }
                let (origin, drawing) = drawing.anchored()?;
                let on = shifts.plane(*plane, &origin, sizes);
                let sketch = drawing.sketch(sizes)?;
                (on, sketch, sizes.size(recipe, "height", height))
            }
            _ => return Err(freeform_topo::no_stock(recipe, "expected editable stock")),
        };
        Ok(FirstWork::Pad {
            on,
            sketch,
            height: height.positive_length(),
            origin: StepOrigin::Authored,
        })
    }

    fn work(&mut self, recipe: &Recipe, names: &Names) -> Result<Work> {
        let sizes = &mut *self.sizes;
        Ok(match recipe {
            Recipe::ShapeOp { base, op } => Work::ShapeOp(op.lower(base, sizes, names)?),
            Recipe::Drill { base, drill } => {
                let (on, plane) = datum(drill.axis.0.reversed())?;
                let mut profile = Profile::default();
                // nothing tells where the stock begins once it moved, and a mouth in space does not move
                // with it. So the model drills as the builder did, along the whole axis or from there
                let is_moved =
                    base.has_move_steps() || (drill.depth.is_some() && base.has_shifted_stock());
                let outer = profile.circle(
                    Shifts::default().center(&drill.at, plane, sizes),
                    sizes.size(recipe, "radius", &drill.radius),
                );
                let (offset, depth) = match &drill.depth {
                    depth if is_moved || drill.head != DimDrillHead::Plain => {
                        // A head needs the actual mouth, even on stock with earlier cuts.
                        // Only infer an attachment for a literal on a literal stock face.
                        let mouth = drill.at.along(plane.normal());
                        let mut offset = exact(&mouth);
                        if !is_moved
                            && !base.has_shifted_stock()
                            && mouth.is_literal()
                            && base.tag() == super::ScopeTag::Literal
                            && let Some(entry) = blind_mouth(base, plane.normal(), sizes)
                            && sizes.parameters()?.value_of(&entry)?.value == mouth.value().in_mm()
                        {
                            offset = entry;
                        }
                        let head = match &drill.head {
                            DimDrillHead::Plain => PlannedDrillHead::Plain,
                            DimDrillHead::Counterbore { radius, depth } => {
                                PlannedDrillHead::Counterbore {
                                    radius: sizes.size(recipe, "head_radius", radius),
                                    depth: sizes.size(recipe, "head_depth", depth),
                                }
                            }
                            DimDrillHead::Countersink { radius, angle } => {
                                PlannedDrillHead::Countersink {
                                    radius: sizes.size(recipe, "head_radius", radius),
                                    angle: sizes.size(recipe, "head_angle", angle),
                                }
                            }
                        };
                        (
                            offset,
                            Depth::Drill {
                                depth: depth.as_ref().map(|deep| sizes.size(recipe, "depth", deep)),
                                head,
                            },
                        )
                    }
                    None => (
                        stock_entry(base, plane.normal(), sizes).ok_or_else(|| {
                            Error::unsupported("drill has no entry plane that follows stock edits")
                        })?,
                        Depth::Through,
                    ),
                    Some(depth) => {
                        let offset = blind_mouth(base, plane.normal(), sizes).ok_or_else(|| {
                            Error::unsupported("blind drill mouth has no unique stock entry plane")
                        })?;
                        self.blind_mouths
                            .push((offset.clone(), drill.at.along(plane.normal())));
                        (offset, Depth::Blind(sizes.size(recipe, "depth", depth)))
                    }
                };
                let sketch = profile.finish(outer, vec![])?;
                let on = PlannedPlane::canonical_offset(on, offset);
                Work::Pocket {
                    on: Support::Plane(on),
                    sketch,
                    depth,
                }
            }
            Recipe::OnFace {
                base,
                face,
                plane,
                drawing,
                work,
            } => {
                let FaceOrigin::Named(face) = face else {
                    return Err(Error::unsupported(
                        "geometric face selection has no persistent FaceName",
                    ));
                };
                let on = Support::Face(names.face(face)?);
                if !same_face_frame(*plane) {
                    return Err(Error::unsupported(
                        "face-centered sketch frame differs from the model face frame",
                    ));
                }
                if base.wanders_across(plane.normal()) {
                    return Err(Error::unsupported(
                        "a parameter could move the middle of the face, where the sketch begins, \
                         and plain sizes have parameters too. Work on the face before the steps \
                         beside its middle",
                    ));
                }
                if drawing.anchored()?.0 != Point2::ORIGIN.into() {
                    return Err(Error::unsupported(
                        "a formula moves a solved sketch on a face, whose middle is its origin. \
                         Punch it from a plane, or move its points with rules",
                    ));
                }
                let sketch = drawing.sketch(sizes)?;
                match work {
                    FaceWork::Pocket(d) => Work::Pocket {
                        on,
                        sketch,
                        depth: Depth::Blind(sizes.size(recipe, "depth", d)),
                    },
                    FaceWork::Boss(h) => Work::Pad {
                        on,
                        sketch,
                        height: sizes.size(recipe, "height", h).positive_length(),
                    },
                }
            }
            Recipe::Punch {
                plane,
                drawing,
                depth,
                ..
            } => {
                let (origin, drawing) = drawing.anchored()?;
                let on = Shifts::default().plane(*plane, &origin, sizes);
                let sketch = drawing.sketch(sizes)?;
                let depth = match depth {
                    None => Depth::Through,
                    Some(depth) => Depth::Blind(sizes.size(recipe, "depth", depth)),
                };
                Work::Pocket {
                    on: Support::Plane(on),
                    sketch,
                    depth,
                }
            }
            Recipe::Finish { edges, finish, .. } => {
                if let EdgeOrigin::Filter(rules) = &edges.1 {
                    let filter = rules.iter().map(super::EdgeFilter::lower).collect();
                    return Ok(Work::Advanced(match finish {
                        FinishRecipe::Round(radius) => PlannedAdvancedOp::RoundFiltered {
                            filter,
                            radius: sizes.size(recipe, "radius", radius),
                        },
                        FinishRecipe::Chamfer(size) => PlannedAdvancedOp::ChamferFiltered {
                            filter,
                            size: sizes.size(recipe, "size", size),
                        },
                    }));
                }
                let EdgeOrigin::Named(edges) = &edges.1 else {
                    return Err(Error::unsupported(
                        "geometric edge selection has no persistent EdgeName",
                    ));
                };
                let edges = edges
                    .iter()
                    .map(|EdgeName([a, b])| Ok(EdgeName([names.face(a)?, names.face(b)?])))
                    .collect::<Result<_>>()?;
                match finish {
                    FinishRecipe::Round(radius) => Work::Round {
                        edges,
                        radius: sizes.size(recipe, "radius", radius),
                    },
                    FinishRecipe::Chamfer(size) => Work::Chamfer {
                        edges,
                        size: sizes.size(recipe, "size", size),
                    },
                }
            }
            Recipe::Shift { by, .. } => {
                Placement::shift(by.value().into()).map_err(|_| too_far())?;
                Work::Move(PlannedTransform::Translate(
                    [("move_x", &by.x), ("move_y", &by.y), ("move_z", &by.z)]
                        .map(|(label, size)| shifted_by(by, label, size, sizes)),
                ))
            }
            Recipe::Turn { angle, around, .. } => {
                let now = angle.value().in_degrees();
                let angle = sizes.size(recipe, "angle", angle);
                let turn = rigid::turn(now, angle, *around).map_err(|why| match why {
                    rigid::Unturnable::OutOfReach => too_far(),
                    rigid::Unturnable::Unclear => unclear_turn(),
                });
                Work::Move(turn?)
            }
            Recipe::Pattern { pattern, .. } => {
                pattern.work(sizes, feruscad_files::parametric::PatternOp::Body)
            }
            Recipe::Placed { by, .. } => Work::Move(rigid::fixed(*by).ok_or_else(unclear_turn)?),
            _ => {
                return Err(freeform_topo::no_stock(
                    recipe,
                    "expected a feature on stock",
                ));
            }
        })
    }
}

const UNCLEAR_TURN: &str = "no turns around the world axes give this move closely enough";

fn too_far() -> Error {
    Error::unsupported("a rebuild cannot move a solid by, or turn it around, a place beyond 1 km")
}

fn unclear_turn() -> Error {
    Error::unsupported(UNCLEAR_TURN)
}

fn shifted_by(by: &DimPoint3, label: &str, size: &Dim<Length>, sizes: &mut Dimensions) -> Formula {
    if *size == Length::ZERO.into() {
        Formula::mm(0.)
    } else {
        sizes.size(by, label, size)
    }
}

fn same_face_frame(plane: Plane) -> bool {
    const AXIS_GAP: f64 = 1e-9;
    let normal = plane.normal().vector();
    let x = Direction::X.vector();
    let along = if (x - normal * x.dot(normal)).len() < 1e-3 {
        Direction::Y
    } else {
        Direction::X
    };
    let origin = normal * plane.origin().dot(normal);
    Plane::new(origin, along, plane.normal()).is_ok_and(|model| {
        model.origin().distance_to(plane.origin()) <= POSITION_MM
            && model.x().vector().distance_to(plane.x().vector()) <= AXIS_GAP
            && model.y().vector().distance_to(plane.y().vector()) <= AXIS_GAP
    })
}

#[derive(Default)]
struct Shifts<'a>(Vec<&'a DimPoint3>);

impl Shifts<'_> {
    /// A plane with its origin moved along it
    fn plane(&self, plane: Plane, origin: &DimPoint2, sizes: &mut Dimensions) -> PlannedPlane {
        let at = plane.origin();
        let is_still = self.0.is_empty() && *origin == Point2::ORIGIN.into();
        if is_still
            && let Ok((name, frame)) = datum(plane.normal())
            && plane.x() == frame.x()
            && frame.to_local(at) == v2(0., 0.)
        {
            return PlannedPlane::canonical_offset(
                name,
                Formula::mm(at.dot(plane.normal().vector())),
            );
        }
        let at = DimPoint3::from(Point3::from(at)) + origin.on(plane);
        let origin = [Direction::X, Direction::Y, Direction::Z]
            .map(|axis| self.coordinate(&at, axis, sizes));
        PlannedPlane::facing(origin, direction(crate::Direction(plane.normal())))
            .with_x(direction(crate::Direction(plane.x())))
    }

    fn axial(
        &self,
        at: &DimPoint3,
        normal: PlannedDirection,
        sizes: &mut Dimensions,
    ) -> PlannedPlane {
        let origin =
            [Direction::X, Direction::Y, Direction::Z].map(|axis| self.coordinate(at, axis, sizes));
        PlannedPlane::Axial {
            origin: Box::new(origin),
            normal: Box::new(normal),
        }
    }

    fn moved(&self, start: &DimPoint3) -> V3 {
        let start = V3::from(start.value());
        let steps = self.0.iter().rev();
        steps.fold(start, |at, by| at + V3::from(by.value()))
    }

    fn coordinate(&self, start: &DimPoint3, axis: Direction, sizes: &mut Dimensions) -> Formula {
        let direction = axis.vector();
        let mut at = exact(&start.along(axis));
        for &by in self.0.iter().rev() {
            let (label, size, sign) = if direction.x != 0. {
                ("move_x", &by.x, direction.x)
            } else if direction.y != 0. {
                ("move_y", &by.y, direction.y)
            } else {
                ("move_z", &by.z, direction.z)
            };
            if *size == Length::ZERO.into() {
                continue;
            }
            let size = sizes.size(by, label, size);
            at = if sign < 0. { at - size } else { at + size };
        }
        at
    }

    fn center(&self, start: &DimPoint3, plane: Plane, sizes: &mut Dimensions) -> Center {
        Center {
            near: plane.to_local(self.moved(start)),
            x: self.coordinate(start, plane.x(), sizes),
            y: self.coordinate(start, plane.y(), sizes),
        }
    }
}

fn blind_mouth(mut base: &Recipe, outward: Direction, sizes: &mut Dimensions) -> Option<Formula> {
    let mut shifts = Shifts::default();
    loop {
        match base {
            Recipe::Named { base: parent, .. } => base = parent,
            Recipe::Shift { base: parent, by } => {
                shifts.0.push(by);
                base = parent;
            }
            _ => return stock_plane(base, &shifts, outward, sizes),
        }
    }
}

fn stock_plane(
    base: &Recipe,
    shifts: &Shifts<'_>,
    outward: Direction,
    sizes: &mut Dimensions,
) -> Option<Formula> {
    let normal = outward.vector();
    Some(match base {
        Recipe::Imported(stock) => {
            let bounds = stock.bounds();
            Formula::mm(bounds.low.dot(normal).max(bounds.high.dot(normal)))
        }
        Recipe::Block { size, center } => {
            let (label, span) = if normal.x != 0. {
                ("width", &size.x)
            } else if normal.y != 0. {
                ("depth", &size.y)
            } else {
                ("height", &size.z)
            };
            let center = shifts.coordinate(center, outward, sizes);
            center + sizes.size(base, label, span) / 2.
        }
        Recipe::Cylinder {
            axis,
            at,
            height,
            radius,
        } => {
            rigid::cardinal(*axis)?;
            let start = shifts.coordinate(at, outward, sizes);
            if *axis == outward {
                start + sizes.size(base, "height", height)
            } else if axis.reversed() == outward {
                start
            } else {
                start + sizes.size(base, "radius", radius)
            }
        }
        Recipe::Extrude {
            drawing,
            plane,
            height,
        } => {
            let start = shifts.coordinate(&Point3::from(plane.origin()).into(), outward, sizes);
            if plane.normal() == outward {
                start + sizes.size(base, "height", height)
            } else if plane.normal().reversed() == outward {
                start
            } else {
                // Side extents are only known in a principal sketch frame.
                rigid::cardinal(plane.normal())?;
                rigid::cardinal(plane.x())?;
                let axis = v2(
                    plane.x().vector().dot(normal),
                    plane.y().vector().dot(normal),
                );
                start + drawing.outer.extent(axis, sizes)?
            }
        }
        _ => return None,
    })
}

fn stock_entry(mut base: &Recipe, outward: Direction, sizes: &mut Dimensions) -> Option<Formula> {
    enum Growth {
        Boss(Formula),
        Join(Formula),
    }
    let mut shifts = Shifts::default();
    let mut growth = Vec::new();
    let mut entry = loop {
        match base {
            Recipe::Block { .. }
            | Recipe::Cylinder { .. }
            | Recipe::Extrude { .. }
            | Recipe::Imported(_) => {
                break stock_plane(base, &shifts, outward, sizes)?;
            }
            Recipe::Boolean {
                op: Boolean::Join,
                tools,
                ..
            } => {
                for tool in tools {
                    growth.push(Growth::Join(stock_entry(tool, outward, sizes)?));
                }
            }
            Recipe::OnFace {
                plane,
                work: FaceWork::Boss(height),
                ..
            } => {
                if plane.normal() == outward {
                    growth.push(Growth::Boss(sizes.size(base, "height", height)));
                } else if plane.normal().reversed() != outward {
                    return None;
                }
            }
            Recipe::Shift { by, .. } => shifts.0.push(by),
            Recipe::Named { .. }
            | Recipe::Boolean {
                op: Boolean::Cut | Boolean::Common,
                ..
            }
            | Recipe::Drill { .. }
            | Recipe::Finish { .. }
            | Recipe::Punch { .. }
            | Recipe::OnFace {
                work: FaceWork::Pocket(_),
                ..
            } => {}
            Recipe::Pattern { .. }
            | Recipe::CylinderBetween { .. }
            | Recipe::Mechanical(_)
            | Recipe::Shape(_)
            | Recipe::Op { .. }
            | Recipe::Edit { .. }
            | Recipe::Hull(_)
            | Recipe::Blend { .. }
            | Recipe::ShapeOp { .. }
            | Recipe::Turn { .. }
            | Recipe::Placed { .. }
            | Recipe::Unsupported { .. } => {
                return None;
            }
        }
        base = base.base()?;
    };
    for addition in growth.into_iter().rev() {
        entry = match addition {
            Growth::Boss(height) => entry + height,
            Growth::Join(upper) => entry.max(upper),
        };
    }
    Some(entry)
}

fn datum(normal: Direction) -> Result<(PlaneName, Plane)> {
    use PlaneName::*;
    [Xy, Xz, Yz, Yx, Zx, Zy]
        .into_iter()
        .find_map(|name| {
            let plane = Plane::named(name, 0.).ok()?;
            (plane.normal() == normal).then_some((name, plane))
        })
        .ok_or_else(|| Error::unsupported("axis is not parallel to a principal axis"))
}

#[path = "freeform_topo.rs"]
pub(crate) mod freeform_topo;
#[path = "joinery.rs"]
pub(crate) mod joinery;
#[path = "recorded.rs"]
pub(crate) mod recorded;
#[path = "solid_recipe.rs"]
pub(crate) mod solid_recipe;
#[path = "surface_detail.rs"]
pub(crate) mod surface_detail;
