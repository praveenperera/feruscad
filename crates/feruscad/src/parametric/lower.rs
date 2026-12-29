use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use feruscad_files::Finish;
use feruscad_files::parametric::{
    Boolean, CardinalAxis, Depth, EdgeName, FirstFeature, FirstWork, Formula, Key, ModelParts,
    Operand, ParametricModel, PlannedBody, PlannedDirection, PlannedFeature, PlannedPart,
    PlannedPlane, StepOrigin, Support, Work,
};
use feruscad_kernel::{Direction, FaceName, FacePart, Plane, PlaneName, V3, v2};

use super::capture::loss;
use super::sketch::{Center, Dimensions, Profile};
use super::{
    EdgeOrigin, FaceOrigin, FaceWork, NameScope, ParametricCapture, ParametricError as Error,
    SolidRecipe as Recipe,
};
use crate::{DepthPolicy, DrillHead, Name};

type Result<T> = std::result::Result<T, Error>;

const POSITION_MM: f64 = 1e-6;

pub(super) fn capture(root: &Recipe, name: &Name) -> Result<ParametricCapture> {
    let name: Key = name.as_str().replace('-', "_").parse()?;
    let mut plan = Plan::default();
    plan.reserve(root)?;
    let body = plan.body(root, name.clone(), &mut Names::default())?;
    let part = PlannedPart::from_body(name.clone(), body);
    let parameters = plan.sizes.parameters()?;
    for (entry, mouth) in plan.blind_mouths {
        if (parameters.value_of(&entry)?.value - mouth).abs() > POSITION_MM {
            return Err(Error::unsupported(
                "blind drill mouth is not on the stock entry plane",
            ));
        }
    }
    let mut model = ParametricModel::new(
        name,
        ModelParts {
            parts: vec![part],
            parameters,
            ..ModelParts::default()
        },
    )?;
    for omission in plan.omissions {
        model = model.with_note(loss(omission))?;
    }
    Ok(ParametricCapture::from_model(model))
}

#[derive(Default)]
struct Plan {
    reserved: BTreeMap<Key, String>,
    used: BTreeSet<Key>,
    next: usize,
    sizes: Dimensions,
    blind_mouths: Vec<(Formula, f64)>,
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

#[derive(Default)]
struct Names(BTreeMap<String, Binding>);

impl Names {
    fn merge(&mut self, other: Self) {
        for (raw, binding) in other.0 {
            self.0
                .entry(raw)
                .and_modify(|b| *b = Binding::Multiple)
                .or_insert(binding);
        }
    }

    fn face(&self, face: &FaceName) -> Result<FaceName> {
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

impl Plan {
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
                            "imported stock cannot be a Boolean tool",
                        ));
                    }
                    for name in stock.face_names() {
                        if let Ok(key) = name.parse() {
                            self.used.insert(key);
                        }
                    }
                }
                Recipe::Boolean { tools, .. } => {
                    if tools.len() > 1000 - count {
                        return Err(Error::unsupported("too many Boolean tools"));
                    }
                    pending.extend(tools.iter().map(|t| (&**t, depth + 1)));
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
                        NameScope::Whole => stock(base) || matches!(&**base, Recipe::Imported(_)),
                        NameScope::New(before) => {
                            base.base().is_some_and(|own| Arc::ptr_eq(own, before))
                        }
                        NameScope::Selected(_) => false,
                    };
                    if feature {
                        label = Some(name.as_str());
                    } else {
                        chain.push((current, None));
                    }
                }
                Recipe::Shift { by, .. } => shifts.0.push(by),
                _ => {
                    if !stock(current) && !shifts.0.is_empty() {
                        return Err(Error::unsupported(
                            "move of a compound or imported solid needs a placement",
                        ));
                    }
                    chain.push((current, label.take()));
                }
            }
            let Some(base) = current.base() else { break };
            current = base;
        }
        let (first, label) = chain.pop().expect("construction starts with stock");
        let first = FirstFeature {
            name: self.step(label, names)?,
            work: self.first(first, &shifts)?,
        };
        let mut then = Vec::with_capacity(chain.len());
        for (recipe, label) in chain.into_iter().rev() {
            if let Recipe::Named { name, scope, .. } = recipe {
                names.0.insert(name.clone(), Binding::Omitted);
                self.omissions.push(match scope {
                    NameScope::Selected(FaceOrigin::Named(face)) => {
                        format!("{name}: the model has no separate alias for {face}")
                    }
                    NameScope::Selected(FaceOrigin::Geometric) => {
                        format!("{name}: a geometric face selection has no persistent reference")
                    }
                    NameScope::Whole | NameScope::New(_) => {
                        format!("{name}: the named faces are not one feature")
                    }
                });
            } else if let Recipe::Boolean { op, tools, .. } = recipe {
                if label.is_some() && tools.len() != 1 {
                    return Err(Error::unsupported("one name spans multiple Boolean tools"));
                }
                for tool in tools {
                    let mut local = Names::default();
                    let plan = self.body(tool, name.clone(), &mut local)?;
                    let named_tool = !local.0.is_empty();
                    names.merge(local);
                    let (key, tool) = if plan.then.is_empty() && (label.is_none() || !named_tool) {
                        let FirstWork::Pad {
                            on, sketch, height, ..
                        } = plan.first.work
                        else {
                            return Err(Error::unsupported("imported Boolean tool"));
                        };
                        let key = if label.is_some() {
                            self.step(label, names)?
                        } else {
                            plan.first.name
                        };
                        (key, Operand::Prism { on, sketch, height })
                    } else {
                        (
                            self.step(label, names)?,
                            Operand::Construction(Box::new(plan)),
                        )
                    };
                    then.push(PlannedFeature {
                        name: key,
                        origin: StepOrigin::Authored,
                        work: Work::Boolean { op: *op, tool },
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

    fn first(&mut self, recipe: &Recipe, shifts: &Shifts<'_>) -> Result<FirstWork> {
        let sizes = &mut self.sizes;
        let mut profile = Profile::default();
        let (on, sketch, height) = match recipe {
            Recipe::Imported(stock) => return Ok(FirstWork::Imported(stock.clone())),
            Recipe::Block(block) => {
                let at = V3::from(block.center);
                let size = V3::from(block.size);
                let w = sizes.size(recipe, "width", size.x);
                let d = sizes.size(recipe, "depth", size.y);
                let height = sizes.size(recipe, "height", size.z);
                let center = shifts.center(at, datum(Direction::Z)?.1, sizes);
                let outer = profile.rectangle(center, w, d);
                let offset = shifts.coordinate(at, Direction::Z, sizes) - height.clone() / 2.;
                (
                    PlannedPlane::xy_offset(offset),
                    profile.finish(outer, vec![])?,
                    height,
                )
            }
            Recipe::Cylinder {
                radius,
                height,
                at,
                axis,
            } => {
                let (on, plane) = datum(*axis)?;
                let outer = profile.circle(
                    shifts.center(*at, plane, sizes),
                    sizes.size(recipe, "radius", radius.in_mm()),
                );
                let sketch = profile.finish(outer, vec![])?;
                let on = PlannedPlane::canonical_offset(on, shifts.coordinate(*at, *axis, sizes));
                (on, sketch, sizes.size(recipe, "height", height.in_mm()))
            }
            Recipe::Extrude {
                drawing,
                plane,
                height,
            } => {
                if height.in_mm() <= 0. {
                    return Err(Error::unsupported(
                        "negative extrusion would reverse the named caps",
                    ));
                }
                let on = shifts.plane(*plane, sizes)?;
                let sketch = drawing.sketch(sizes)?;
                (on, sketch, sizes.size(recipe, "height", height.in_mm()))
            }
            _ => return Err(Error::unsupported("expected editable stock")),
        };
        Ok(FirstWork::Pad {
            on,
            sketch,
            height,
            origin: StepOrigin::Authored,
        })
    }

    fn work(&mut self, recipe: &Recipe, names: &Names) -> Result<Work> {
        let sizes = &mut self.sizes;
        Ok(match recipe {
            Recipe::Drill { base, drill } => {
                if drill.head != DrillHead::Plain {
                    return Err(Error::unsupported("a drill head requires a separate seat"));
                }
                let axis = drill.axis.direction.0;
                let (on, plane) = datum(axis.reversed())?;
                let at = V3::from(drill.axis.through);
                let mut profile = Profile::default();
                let outer = profile.circle(
                    plane.to_local(at),
                    sizes.size(recipe, "radius", drill.radius.in_mm()),
                );
                let (offset, depth) = match drill.depth {
                    DepthPolicy::Through => (
                        stock_entry(base, plane.normal(), sizes).ok_or_else(|| {
                            Error::unsupported("drill has no entry plane that follows stock edits")
                        })?,
                        Depth::Through,
                    ),
                    DepthPolicy::Blind(d) => {
                        let offset = blind_mouth(base, plane.normal(), sizes).ok_or_else(|| {
                            Error::unsupported("blind drill mouth has no unique stock entry plane")
                        })?;
                        self.blind_mouths
                            .push((offset.clone(), at.dot(plane.normal().vector())));
                        (offset, Depth::Blind(sizes.size(recipe, "depth", d.in_mm())))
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
                face,
                plane,
                drawing,
                work,
                ..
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
                let sketch = drawing.sketch(sizes)?;
                match work {
                    FaceWork::Pocket(d) => Work::Pocket {
                        on,
                        sketch,
                        depth: Depth::Blind(sizes.size(recipe, "depth", d.in_mm())),
                    },
                    FaceWork::Boss(h) => Work::Pad {
                        on,
                        sketch,
                        height: sizes.size(recipe, "height", h.in_mm()),
                    },
                }
            }
            Recipe::Punch {
                plane,
                drawing,
                depth,
                ..
            } => {
                let on = Shifts::default().plane(*plane, sizes)?;
                let sketch = drawing.sketch(sizes)?;
                let depth = depth.map_or(Depth::Through, |d| {
                    Depth::Blind(sizes.size(recipe, "depth", d.in_mm()))
                });
                Work::Pocket {
                    on: Support::Plane(on),
                    sketch,
                    depth,
                }
            }
            Recipe::Finish { edges, finish, .. } => {
                let EdgeOrigin::Named(edges) = edges else {
                    return Err(Error::unsupported(
                        "geometric edge selection has no persistent EdgeName",
                    ));
                };
                let edges = edges
                    .iter()
                    .map(|EdgeName([a, b])| Ok(EdgeName([names.face(a)?, names.face(b)?])))
                    .collect::<Result<_>>()?;
                match finish {
                    Finish::Round(r) => Work::Round {
                        edges,
                        radius: sizes.size(recipe, "radius", *r),
                    },
                    Finish::Chamfer(w) => Work::Chamfer {
                        edges,
                        size: sizes.size(recipe, "size", *w),
                    },
                }
            }
            _ => return Err(Error::unsupported("expected a feature on stock")),
        })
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
struct Shifts<'a>(Vec<&'a V3>);

impl Shifts<'_> {
    fn plane(&self, plane: Plane, sizes: &mut Dimensions) -> Result<PlannedPlane> {
        let (name, frame) = datum(plane.normal())?;
        let at = plane.origin();
        if self.0.is_empty() && plane.x() == frame.x() && frame.to_local(at) == v2(0., 0.) {
            return Ok(PlannedPlane::canonical_offset(
                name,
                Formula::mm(at.dot(plane.normal().vector())),
            ));
        }
        let origin =
            [Direction::X, Direction::Y, Direction::Z].map(|axis| self.coordinate(at, axis, sizes));
        Ok(PlannedPlane::facing(origin, cardinal(plane.normal())?).with_x(cardinal(plane.x())?))
    }

    fn moved(&self, start: V3) -> V3 {
        self.0.iter().rev().fold(start, |at, &by| at + *by)
    }

    fn coordinate(&self, start: V3, axis: Direction, sizes: &mut Dimensions) -> Formula {
        let direction = axis.vector();
        let (label, sign) = if direction.x != 0. {
            ("move_x", direction.x)
        } else if direction.y != 0. {
            ("move_y", direction.y)
        } else {
            ("move_z", direction.z)
        };
        let mut at = Formula::mm(start.dot(direction));
        for &by in self.0.iter().rev() {
            let amount = by.dot(direction) * sign;
            if amount != 0. {
                at = at + sizes.size(by, label, amount) * sign;
            }
        }
        at
    }

    fn center(&self, start: V3, plane: Plane, sizes: &mut Dimensions) -> Center {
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
        Recipe::Block(block) => {
            let size = V3::from(block.size);
            let (label, span) = if normal.x != 0. {
                ("width", size.x)
            } else if normal.y != 0. {
                ("depth", size.y)
            } else {
                ("height", size.z)
            };
            let center = shifts.coordinate(block.center.into(), outward, sizes);
            center + sizes.size(base, label, span) / 2.
        }
        Recipe::Cylinder {
            axis,
            at,
            height,
            radius,
        } => {
            let start = shifts.coordinate(*at, outward, sizes);
            if *axis == outward {
                start + sizes.size(base, "height", height.in_mm())
            } else if axis.reversed() == outward {
                start
            } else {
                start + sizes.size(base, "radius", radius.in_mm())
            }
        }
        Recipe::Extrude {
            drawing,
            plane,
            height,
        } => {
            let start = shifts.coordinate(plane.origin(), outward, sizes);
            if plane.normal() == outward {
                start + sizes.size(base, "height", height.in_mm())
            } else if plane.normal().reversed() == outward {
                start
            } else {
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
            Recipe::Block(_)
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
                    growth.push(Growth::Boss(sizes.size(base, "height", height.in_mm())));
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
            Recipe::Unsupported { .. } => return None,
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

fn stock(mut recipe: &Recipe) -> bool {
    while let Recipe::Shift { base, .. } = recipe {
        recipe = base;
    }
    matches!(
        recipe,
        Recipe::Block(_) | Recipe::Cylinder { .. } | Recipe::Extrude { .. }
    )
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

fn cardinal(direction: Direction) -> Result<PlannedDirection> {
    use CardinalAxis::*;
    [PosX, NegX, PosY, NegY, PosZ, NegZ]
        .into_iter()
        .find(|axis| axis.direction() == direction)
        .map(PlannedDirection::Cardinal)
        .ok_or_else(|| Error::unsupported("sketch axes differ from the principal plane"))
}
