use std::collections::{BTreeMap, BTreeSet};

use super::{Lower, Node, Owner, Scope, key};
use crate::source::Span;
use feruscad_files::parametric::{
    Boolean, Check, Depth, EdgeName, FirstFeature, FirstWork, IntentKind, Key, Limit, Measurement,
    Occurrence, OccurrenceFace, Operand, Parameters, PlannedBody, PlannedFeature, PlannedMate,
    PlannedMateRule, PlannedPart, StepOrigin, Support, Work,
};
use feruscad_kernel::{FaceName, Placement};

// authored labels have priority over generated keys, even on later steps
struct FeatureNames {
    reserved: BTreeSet<Key>,
    seen: BTreeSet<Key>,
    next: usize,
}

impl FeatureNames {
    fn new(body: &Node) -> Option<Self> {
        Some(Self {
            reserved: body.feature_names()?.collect(),
            seen: BTreeSet::new(),
            next: 0,
        })
    }

    fn identify<'a>(&mut self, node: &'a Node, default: Key) -> Option<(Key, &'a Node)> {
        let mut shape = node;
        if node.call() == "named" {
            let label = node.arg(1)?.key()?;
            shape = node.arg(0)?;
            if self.seen.insert(label.clone()) {
                return Some((label, shape));
            }
        }
        let mut name = default;
        while !self.reserved.insert(name.clone()) {
            self.next += 1;
            name = key(&format!("feature_{}", self.next));
        }
        Some((name, shape))
    }
}

impl Node {
    pub(super) fn index(&self) -> Option<usize> {
        let value = Parameters::default().value_of(&self.scalar()?).ok()?.value;
        (value >= 0. && value.fract() == 0.).then_some(value as usize)
    }

    fn face(&self, body: &Node) -> Option<FaceName> {
        let name = self.arg(0)?.key()?;
        // a shared label can select faces on multiple tools, never silently pick the first
        if body.feature_names()?.filter(|label| *label == name).count() != 1 {
            return None;
        }
        let base = FaceName::feature(name.as_str());
        Some(match self.call() {
            "start" => base.start(),
            "end" => base.end(),
            "side" => base.side(self.arg(1)?.index()?, self.arg(2)?.index()?),
            _ => return None,
        })
    }

    fn seat(&self) -> Option<OccurrenceFace> {
        if self.call() != "seat" {
            return None;
        }
        let face = self.arg(0)?;
        let part = self.arg(1)?;
        if face.call() != "named_face" || face.arg(0)?.span != part.arg(1)?.span {
            return None;
        }
        Some(OccurrenceFace {
            of: part.part_name()?,
            face: face.arg(1)?.face(part.arg(1)?)?,
        })
    }

    fn mate(&self, name: Key) -> Option<PlannedMate> {
        let rule = match self.call() {
            "distance" => PlannedMateRule::Distance(self.arg(2)?.length()?),
            "angle" => PlannedMateRule::Angle(self.arg(2)?.scalar()?),
            "coincident" => PlannedMateRule::Coincident,
            "concentric" => PlannedMateRule::Concentric,
            _ => return None,
        };
        Some(PlannedMate {
            name,
            stays: self.arg(0)?.seat()?,
            moves: self.arg(1)?.seat()?,
            rule,
        })
    }

    fn steps(&self) -> impl Iterator<Item = &Node> {
        std::iter::successors(Some(self), |step| match step.call() {
            "cut" | "join" | "common" | "drill" | "fillet" | "chamfer" => step.arg(0),
            _ => None,
        })
    }

    fn tool(&self) -> Option<&Node> {
        match self.call() {
            "cut" | "join" | "common" => self.arg(1),
            _ => Some(self),
        }
    }

    // the syntax shares let bindings, but each use needs its own feature IDs.
    // bound the entire expanded tree before chain allocates any sketches
    fn feature_names(&self) -> Option<impl Iterator<Item = Key>> {
        const MAX_VISITS: usize = 1024;
        const MAX_TOOL_DEPTH: usize = 32;
        let mut remaining = MAX_VISITS;
        let mut labels = Vec::new();
        let mut pending = vec![(self, 0)];
        while let Some((body, depth)) = pending.pop() {
            if depth > MAX_TOOL_DEPTH {
                return None;
            }
            for step in body.steps() {
                remaining = remaining.checked_sub(1)?;
                if let Some(tool) = step.tool() {
                    if tool.call() == "named" {
                        labels.extend(tool.arg(1).and_then(Node::key));
                        pending.push((tool.arg(0)?, depth + 1));
                    } else if matches!(step.call(), "cut" | "join" | "common") {
                        pending.push((tool, depth + 1));
                    }
                }
            }
        }
        Some(labels.into_iter())
    }

    fn body(&self, name: Key) -> Option<PlannedBody> {
        self.chain(name, &mut FeatureNames::new(self)?)
    }

    fn chain(&self, name: Key, names: &mut FeatureNames) -> Option<PlannedBody> {
        let mut steps: Vec<_> = self.steps().collect();
        let (first, base) = names.identify(steps.pop()?, key("base"))?;
        let (on, sketch, height) = base.pad()?;
        // only an unoffset XY base pad has a simple scalar top Z for downward drills
        let mut top = on.is_canonical_xy().then(|| height.clone());
        let origin = StepOrigin::Authored;
        let work = FirstWork::Pad {
            on,
            sketch,
            height,
            origin,
        };
        let mut body = PlannedBody {
            name,
            first: FirstFeature { name: first, work },
            then: vec![],
        };
        for (i, step) in steps.into_iter().rev().enumerate() {
            let (name, tool) = names.identify(step.tool()?, key(&format!("step_{}", i + 1)))?;
            let work = match step.call() {
                "drill" => {
                    let (on, sketch) = step.drill(top.as_ref()?)?;
                    Work::Pocket {
                        on: Support::Plane(on),
                        sketch,
                        depth: match step.arg(4) {
                            Some(d) => Depth::Blind(d.length()?),
                            None => Depth::Through,
                        },
                    }
                }
                "cut" | "join" | "common" => {
                    let op = match step.call() {
                        "cut" => Boolean::Cut,
                        "join" => Boolean::Join,
                        _ => Boolean::Common,
                    };
                    if op != Boolean::Cut {
                        top = None;
                    }
                    let tool = if let Some((on, sketch, height)) = tool.pad() {
                        Operand::Prism { on, sketch, height }
                    } else {
                        Operand::Construction(Box::new(tool.chain(name.clone(), names)?))
                    };
                    Work::Boolean { op, tool }
                }
                "fillet" | "chamfer" if !step.extra(3) => {
                    let choice = step.arg(1)?;
                    if choice.call() != "named_edges" || choice.arg(0)?.span != step.arg(0)?.span {
                        return None;
                    }
                    let stock = step.arg(0)?;
                    let edges = vec![EdgeName([
                        choice.arg(1)?.face(stock)?,
                        choice.arg(2)?.face(stock)?,
                    ])];
                    let size = step.arg(2)?.length()?;
                    if step.call() == "fillet" {
                        Work::Round {
                            edges,
                            radius: size,
                        }
                    } else {
                        Work::Chamfer { edges, size }
                    }
                }
                _ => return None,
            };
            body.then.push(PlannedFeature { name, work, origin });
        }
        Some(body)
    }
}

impl Lower<'_> {
    pub(super) fn design_parts(&mut self, design: &Node) -> BTreeMap<Span, Key> {
        // Part names alone cannot distinguish an omitted body from a captured
        // one with the same name. Aliases retain the original call span.
        let mut captured = BTreeMap::new();
        if design.call() != "design" || self.assembly(design, &mut captured).is_none() {
            self.loss(IntentKind::Features, design.span);
        }
        captured
    }

    pub(super) fn design_requirements(
        &mut self,
        design: &Node,
        captured: &BTreeMap<Span, Key>,
        checks: &mut super::CheckParams,
    ) {
        for list in [design.arg(1), design.arg(2)].into_iter().flatten() {
            let Some(items) = list.items() else {
                self.outside(list);
                continue;
            };
            for item in items {
                if self.measure(item, captured, checks).is_none() {
                    self.outside(item);
                }
            }
        }
    }

    fn measure(
        &mut self,
        item: &Node,
        captured: &BTreeMap<Span, Key>,
        checks: &mut super::CheckParams,
    ) -> Option<()> {
        let part = captured.get(&item.arg(0)?.span)?;
        let bound = item.arg(1)?;
        let mut record = |measurement, limit, size| {
            self.require(
                self.source.slice(item.span).into(),
                Check::Measured {
                    part: part.clone(),
                    measurement,
                    limit,
                    size,
                },
            );
        };
        match item.call() {
            "fits_in" => {
                let coords = bound.coords::<3>()?;
                let mut params = std::collections::BTreeSet::new();
                for size in &coords {
                    params.extend(size.parameters());
                }
                if !checks.keep_measured(&params) {
                    return None;
                }
                let axes = [Measurement::SizeX, Measurement::SizeY, Measurement::SizeZ];
                for (axis, size) in axes.into_iter().zip(coords) {
                    record(axis, Limit::AtMost, size);
                }
            }
            "volume_at_most" => {
                let size = bound.scalar()?;
                if !checks.keep_measured(&size.parameters()) {
                    return None;
                }
                record(Measurement::Volume, Limit::LessOrEqual, size);
            }
            "volume_at_least" => {
                let size = bound.scalar()?;
                if !checks.keep_measured(&size.parameters()) {
                    return None;
                }
                record(Measurement::Volume, Limit::GreaterOrEqual, size);
            }
            _ => return None,
        }
        Some(())
    }

    fn outside(&mut self, node: &Node) {
        self.loss(IntentKind::Requirements, node.span);
        if matches!(self.scope, Scope::Design) {
            self.require(self.source.slice(node.span).into(), Check::Outside);
        }
    }

    fn assembly(&mut self, design: &Node, captured: &mut BTreeMap<Span, Key>) -> Option<()> {
        let mut parts = design.arg(0)?;
        let mut held: Vec<(Key, &str, Span)> = vec![];
        let mut mates = None;
        if parts.call() == "parts" {
            let mut assembly = parts.arg(0)?;
            if assembly.call() == "mated" {
                if let Some(list) = assembly.arg(2) {
                    for item in list.items()? {
                        let (raw, key) = item
                            .any_part_raw_and_key()
                            .or_else(|| item.text_part_key())?;
                        held.push((key, raw, item.span));
                    }
                }
                mates = Some(assembly.arg(1)?);
                assembly = assembly.arg(0)?;
            }
            if assembly.call() != "assembly" || assembly.extra(2) {
                self.loss(IntentKind::Mates, assembly.span);
                return None;
            }
            parts = assembly.arg(1)?;
        }
        let mut raw_parts: BTreeMap<Key, &str> = BTreeMap::new();
        // `place` (slot 4 in part_call!) moves the assembly occurrence;
        // other optional part settings (filament, supports, print, ...) do not
        const PART_PLACE_ARG: usize = 4;
        for item in parts.items()? {
            let mut owner = Owner::Global;
            if let Some((raw, name)) = item.part_raw_and_key() {
                owner = Owner::Part(name.clone());
                if let Some(prev) = raw_parts.insert(name.clone(), raw) {
                    self.loss_why(
                        Owner::Global,
                        IntentKind::Features,
                        format!(
                            "line {}: part name {raw:?} collides with {prev:?} as key {name}",
                            self.source.place(item.span.start).line,
                        ),
                    );
                    self.loss(IntentKind::Sketches, item.span);
                    continue;
                }
                if !self.scope.includes(&owner) {
                    continue;
                }
                let body = item.argument(1)?;
                self.reach(body.written);
                if let Some(planned_body) = body.value.body(name.clone()) {
                    let part = PlannedPart::from_body(name, planned_body);
                    let has_place = item.arg(PART_PLACE_ARG).is_some();
                    let has_other_option = item.extra_except(2, PART_PLACE_ARG);
                    if has_place {
                        self.omitted(owner.clone(), IntentKind::Places, item.span);
                    }
                    if has_other_option {
                        self.omitted(owner, IntentKind::Requirements, item.span);
                    }
                    if !has_place {
                        captured.insert(item.span, part.name.clone());
                        let mut body = body.value.as_ref();
                        captured.insert(body.span, part.name.clone());
                        while body.call() == "named" {
                            body = body.arg(0)?;
                            captured.insert(body.span, part.name.clone());
                        }
                    }
                    let is_held = held
                        .iter()
                        .any(|(key, held_raw, _)| *key == part.name && *held_raw == raw);
                    self.parts.occurrences.push(Occurrence {
                        name: part.name.clone(),
                        part: part.name.clone(),
                        place: Placement::STILL,
                        is_held,
                    });
                    self.parts.parts.push(part);
                    continue;
                }
                // report the operation behind a name as well as the failed part
                self.omitted(owner.clone(), IntentKind::Features, item.span);
                self.omitted(owner, IntentKind::Sketches, body.value.span);
                continue;
            } else if let Some((raw, name)) = item.part_of_bodies_raw_and_key() {
                owner = Owner::Part(name.clone());
                if let Some(prev) = raw_parts.insert(name.clone(), raw) {
                    self.loss_why(
                        Owner::Global,
                        IntentKind::Features,
                        format!(
                            "line {}: part name {raw:?} collides with {prev:?} as key {name}",
                            self.source.place(item.span.start).line,
                        ),
                    );
                    self.loss(IntentKind::Sketches, item.span);
                    continue;
                }
                if !self.scope.includes(&owner) {
                    continue;
                }
                let bodies_arg = item.argument(1)?;
                self.reach(bodies_arg.written);
                if let Some(part) =
                    self.lower_multi_body_part(name, item, &bodies_arg.value, &owner)
                {
                    let has_place = item.arg(PART_PLACE_ARG).is_some();
                    let has_other_option = item.extra_except(2, PART_PLACE_ARG);
                    if has_place {
                        self.omitted(owner.clone(), IntentKind::Places, item.span);
                    }
                    if has_other_option {
                        self.omitted(owner, IntentKind::Requirements, item.span);
                    }
                    if !has_place {
                        captured.insert(item.span, part.name.clone());
                    }
                    let is_held = held
                        .iter()
                        .any(|(key, held_raw, _)| *key == part.name && *held_raw == raw);
                    self.parts.occurrences.push(Occurrence {
                        name: part.name.clone(),
                        part: part.name.clone(),
                        place: Placement::STILL,
                        is_held,
                    });
                    self.parts.parts.push(part);
                    continue;
                }
                continue;
            } else if matches!(item.call(), "reference" | "split")
                && let Some((_, name)) = item.arg(0).and_then(Node::text_part_key)
            {
                owner = Owner::Part(name);
            }
            self.omitted(owner.clone(), IntentKind::Features, item.span);
            self.omitted(owner, IntentKind::Sketches, item.span);
        }
        for (key, held_raw, span) in &held {
            if let Some(&part_raw) = raw_parts.get(key)
                && part_raw != *held_raw
            {
                self.loss_why(
                    Owner::Global,
                    IntentKind::Mates,
                    format!(
                        "line {}: held name {held_raw:?} collides with part {part_raw:?} as key {key}",
                        self.source.place(span.start).line,
                    ),
                );
            }
        }
        if let Some(mates) = mates {
            if matches!(self.scope, Scope::Part { .. }) {
                self.loss(IntentKind::Mates, mates.span);
                return Some(());
            }
            let Some(all) = mates.items() else {
                self.loss(IntentKind::Mates, mates.span);
                return Some(());
            };
            for (i, item) in all.iter().enumerate() {
                if let Some(mate) = item.mate(key(&format!("mate_{}", i + 1))) {
                    self.parts.mates.push(mate);
                } else {
                    self.loss(IntentKind::Mates, item.span);
                }
            }
        }
        Some(())
    }

    fn lower_multi_body_part(
        &mut self,
        part_name: Key,
        part_node: &Node,
        bodies_node: &Node,
        owner: &Owner,
    ) -> Option<PlannedPart> {
        let Some(items) = bodies_node.items() else {
            self.omitted(owner.clone(), IntentKind::Features, part_node.span);
            self.omitted(owner.clone(), IntentKind::Sketches, bodies_node.span);
            return None;
        };
        if items.is_empty() {
            self.omitted(owner.clone(), IntentKind::Features, part_node.span);
            self.omitted(owner.clone(), IntentKind::Sketches, bodies_node.span);
            return None;
        }
        // reach every body solid first so part-scoped capture keeps all inputs even on failure
        for entry in items {
            if entry.call() == "body"
                && let Some(solid) = entry.argument(1)
            {
                self.reach(solid.written);
            }
        }
        let mut raw_bodies: BTreeMap<Key, &str> = BTreeMap::new();
        let mut planned_bodies = Vec::with_capacity(items.len());
        let mut extra_requirements = Vec::new();
        for entry in items {
            if entry.call() != "body" {
                self.omitted(owner.clone(), IntentKind::Features, part_node.span);
                self.omitted(owner.clone(), IntentKind::Sketches, entry.span);
                return None;
            }
            let Some((raw_body, body_key)) = entry.arg(0).and_then(Node::text_part_key) else {
                self.omitted(owner.clone(), IntentKind::Features, part_node.span);
                self.omitted(owner.clone(), IntentKind::Sketches, entry.span);
                return None;
            };
            if let Some(prev) = raw_bodies.insert(body_key.clone(), raw_body) {
                self.loss_why(
                    owner.clone(),
                    IntentKind::Features,
                    format!(
                        "line {}: body name {raw_body:?} collides with {prev:?} as key {body_key}",
                        self.source.place(entry.span.start).line,
                    ),
                );
                self.omitted(owner.clone(), IntentKind::Sketches, entry.span);
                return None;
            }
            let Some(solid) = entry.argument(1) else {
                self.omitted(owner.clone(), IntentKind::Features, part_node.span);
                self.omitted(owner.clone(), IntentKind::Sketches, entry.span);
                return None;
            };
            let Some(planned_body) = solid.value.body(body_key) else {
                self.omitted(owner.clone(), IntentKind::Features, part_node.span);
                self.omitted(owner.clone(), IntentKind::Sketches, solid.value.span);
                return None;
            };
            if entry.arg(2).is_some() {
                extra_requirements.push(entry.span);
            }
            planned_bodies.push(planned_body);
        }
        let Ok(part) = PlannedPart::new_bodies(part_name, planned_bodies) else {
            self.omitted(owner.clone(), IntentKind::Features, part_node.span);
            self.omitted(owner.clone(), IntentKind::Sketches, bodies_node.span);
            return None;
        };
        for span in extra_requirements {
            self.omitted(owner.clone(), IntentKind::Requirements, span);
        }
        Some(part)
    }
}
