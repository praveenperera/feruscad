use std::collections::{BTreeMap, BTreeSet};

use super::{Kind, Lower, Node, Owner, Resolved, Scope, Site, Value, key, provenance::Switches};
use crate::source::Span;
use feruscad_files::parametric::{
    Boolean, CardinalAxis, Check, Depth, EdgeName, FirstFeature, FirstWork, Formula, IntentKind,
    Key, Limit, Measurement, Occurrence, OccurrenceFace, Operand, Parameters, PatternOp,
    PlannedBody, PlannedDirection, PlannedDrillHead, PlannedFeature, PlannedInsertStep,
    PlannedMate, PlannedMateRule, PlannedPart, PlannedPlane, PlannedTransform, StepOrigin, Support,
    Work,
};
use feruscad_kernel::{Affine, Axis, Direction, FaceName, Placement, v3};

// PartFit::clearance validates this tolerance before any call to within.
const GAP_WITHIN: f64 = 0.02;

// authored labels have priority over generated keys, even on later steps
#[derive(Clone)]
pub(super) struct FeatureNames {
    reserved: BTreeSet<Key>,
    seen: BTreeSet<Key>,
    next: usize,
}

impl FeatureNames {
    pub(super) fn new(body: &Node) -> Option<Self> {
        Some(Self {
            reserved: body.feature_names()?.collect(),
            seen: BTreeSet::new(),
            next: 0,
        })
    }

    pub(super) fn reserve(&mut self, name: Key) -> Option<()> {
        self.reserved.insert(name).then_some(())
    }

    pub(super) fn identify<'a>(&mut self, node: &'a Node, default: Key) -> Option<(Key, &'a Node)> {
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

fn placement(motion: &PlannedTransform, parameters: &Parameters) -> Option<Placement> {
    let value = |f| parameters.value_of(f).ok().map(|q| q.value);
    match motion {
        PlannedTransform::Translate([x, y, z]) => {
            Placement::shift(v3(value(x)?, value(y)?, value(z)?)).ok()
        }
        PlannedTransform::RotateAxis { axis, angle } => Placement::new(Affine::turn(
            value(angle)?,
            Axis {
                direction: axis.direction(),
                ..Default::default()
            },
        ))
        .ok(),
        PlannedTransform::Compose(steps) => steps.iter().try_fold(Placement::STILL, |p, s| {
            Some(p.then(placement(s, parameters)?))
        }),
        PlannedTransform::ShapeOp(_) => None,
    }
}

impl Node {
    pub(super) fn motion(&self) -> Option<PlannedTransform> {
        let mut pending = vec![self];
        let mut steps = Vec::new();
        let mut remaining = 4096usize;
        while let Some(value) = pending.pop() {
            remaining = remaining.checked_sub(1)?;
            match value.call() {
                "place" if value.arg(0)?.call() == "screw" => steps.extend(value.screw_place()?),
                "place" | "ring_place" | "planet_position" => steps.extend(value.drive_place()?),
                "mesh_place" => steps.extend(value.arg(0)?.mesh_place()?),
                "turn" => value.turn(&mut steps)?,
                "then" => pending.extend([value.arg(1)?, value.arg(0)?]),
                _ => steps.push(PlannedTransform::Translate(value.coords()?)),
            }
        }
        if steps.len() == 1 {
            steps.pop()
        } else {
            Some(PlannedTransform::Compose(steps))
        }
    }

    fn turn(&self, steps: &mut Vec<PlannedTransform>) -> Option<()> {
        use CardinalAxis::{PosY, PosZ};
        use PlannedTransform::{RotateAxis, Translate};

        let angle = self.arg(0)?.scalar()?;
        let around = self.arg(1)?;
        let (pivot, direction) = if around.call() == "axis" {
            (
                Some(around.arg(0)?.coords::<3>()?),
                around.arg(1)?.direction()?,
            )
        } else {
            (None, around.direction()?)
        };
        if let Some(point) = &pivot {
            steps.push(Translate(point.clone().map(|x| -x)));
        }
        match direction {
            PlannedDirection::Cardinal(axis) => steps.push(RotateAxis { axis, angle }),
            PlannedDirection::Vector([x, y, z]) => {
                // Align a fixed direction with Z, turn, then undo the alignment.
                // A changing direction needs inverse trig, unavailable in Formula.
                let fixed = |f| Parameters::default().value_of(f).ok().map(|q| q.value);
                let dir = Direction::new(v3(fixed(&x)?, fixed(&y)?, fixed(&z)?)).ok()?;
                let v = dir.vector();
                let azimuth = feruscad_trig::atan2(v.y, v.x).to_degrees();
                let tilt = Direction::Z.angle_to(dir);
                let rotate = |axis, a| RotateAxis {
                    axis,
                    angle: Formula::degrees(a),
                };
                steps.extend([
                    rotate(PosZ, -azimuth),
                    rotate(PosY, -tilt),
                    RotateAxis { axis: PosZ, angle },
                    rotate(PosY, tilt),
                    rotate(PosZ, azimuth),
                ]);
            }
        }
        if let Some(point) = pivot {
            steps.push(Translate(point));
        }
        Some(())
    }

    pub(super) fn drill_head(&self) -> Option<PlannedDrillHead> {
        let Some(head) = self.arg(5) else {
            return Some(PlannedDrillHead::Plain);
        };
        let radius = head.arg(0)?.length()?;
        let other = head.arg(1)?;
        match head.call() {
            "Counterbore" if !head.extra(2) => Some(PlannedDrillHead::Counterbore {
                radius,
                depth: other.length()?,
            }),
            "Countersink" if !head.extra(2) => Some(PlannedDrillHead::Countersink {
                radius,
                angle: other.scalar()?,
            }),
            _ => None,
        }
    }

    pub(super) fn index(&self) -> Option<usize> {
        let value = Parameters::default().value_of(&self.scalar()?).ok()?.value;
        (value >= 0. && value.fract() == 0.).then_some(value as usize)
    }

    pub(super) fn face(&self, body: &Node) -> Option<FaceName> {
        let name = self.arg(0)?.key()?;
        if self.call() == "feature"
            && body.call() == "with_new_faces_named"
            && body.arg(1)?.key()? == name
        {
            return Some(FaceName::feature(name.as_str()));
        }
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
        if face.call() != "named_face" || face.arg(0)?.site() != part.arg(1)?.site() {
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
            "pattern" | "moved" | "cut" | "join" | "common" | "punch" | "drill" | "fillet"
            | "round" | "blend" | "shell_around" | "thicken" | "draft" | "stretched"
            | "stretch" | "move_faces" | "push_faces" | "chamfer" | "offset" | "shell"
            | "hollow" | "resized" => step.arg(0),
            _ => None,
        })
    }

    fn tool(&self) -> Option<&Node> {
        match self.call() {
            "cut" | "join" if self.arg(1)?.call() == "pattern" => self.arg(1)?.arg(0),
            "cut" | "join" | "common" | "blend" => self.arg(1),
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
                    if tool.call() == "hull" {
                        let tools = tool.arg(0)?.items()?;
                        if tools.len() > remaining {
                            return None;
                        }
                        pending.extend(tools.iter().map(|v| (v.as_ref(), depth + 1)));
                    } else if tool.call() == "named" {
                        labels.extend(tool.arg(1).and_then(Node::key));
                        pending.push((tool.arg(0)?, depth + 1));
                    } else if matches!(step.call(), "cut" | "join" | "common" | "blend") {
                        pending.push((tool, depth + 1));
                    }
                }
            }
        }
        Some(labels.into_iter())
    }

    pub(super) fn body(&self, name: Key) -> Option<PlannedBody> {
        self.chain(name, &mut FeatureNames::new(self)?)
    }

    pub(super) fn pad_height(&self, height: Formula) -> Formula {
        match self.call() {
            "box" | "cylinder" => height.positive_length(),
            _ => height,
        }
    }

    pub(super) fn chain(&self, name: Key, names: &mut FeatureNames) -> Option<PlannedBody> {
        let mut steps: Vec<_> = self.steps().collect();
        let (first, base) = names.identify(steps.pop()?, key("base"))?;
        let origin = StepOrigin::Authored;
        let mut end_z = None;
        let mut then = vec![];
        let work = if base.call() == "extrude"
            && base.arg(0)?.call() == "with_holes"
            && let Kind::Lists(rows) = &base.arg(0)?.arg(1)?.kind
        {
            let on = match base.arg(2) {
                Some(p) => p.plane()?,
                None => PlannedPlane::xy(),
            };
            let height = base.arg(1)?.length()?;
            for sketch in rows.holes()? {
                then.push(PlannedFeature {
                    name: names.identify(base, key("hole"))?.0,
                    origin,
                    work: Work::Boolean {
                        op: Boolean::Cut,
                        tool: Operand::Prism {
                            on: on.clone(),
                            sketch,
                            height: height.clone(),
                        },
                    },
                });
            }
            FirstWork::Pad {
                on,
                sketch: base.arg(0)?.arg(0)?.profile_sketch()?,
                height,
                origin,
            }
        } else if let Some((on, sketch, height)) = base.pad() {
            end_z = on.is_canonical_xy().then(|| height.clone());
            FirstWork::Pad {
                on,
                sketch,
                height: base.pad_height(height),
                origin,
            }
        } else if let Some(work) = base.hardware(names, &mut then) {
            work
        } else if let Some(work) = base.drive_component(names, &mut then) {
            work
        } else if let Some(m) = base.mechanical() {
            FirstWork::Mechanical(m)
        } else if let Some(shape) = base.advanced_shape() {
            FirstWork::Advanced(shape)
        } else if let Some(solid) = base.given_solid() {
            FirstWork::Imported(solid)
        } else {
            FirstWork::Shape(base.shape(names)?)
        };
        let mut body = PlannedBody {
            name,
            first: FirstFeature { name: first, work },
            then,
        };
        if base.call() == "pipe" {
            body.then
                .push(base.pipe_bore(names.identify(base, key("bore"))?.0)?);
        }
        for (i, step) in steps.into_iter().rev().enumerate() {
            let (name, tool) = names.identify(step.tool()?, key(&format!("step_{}", i + 1)))?;
            let work = match step.call() {
                "pattern" => {
                    end_z = None;
                    step.pattern_work(PatternOp::Body)?
                }
                "shell" | "hollow" | "offset" | "resized" => {
                    end_z = None;
                    Work::ShapeOp(step.shape_op(&body.first.name)?)
                }
                "moved" => {
                    end_z = None;
                    step.arg(1)?.move_work()?
                }
                "punch" if !step.extra(4) => Work::Pocket {
                    on: Support::Plane(step.arg(2)?.plane()?),
                    sketch: step.arg(1)?.profile_sketch()?,
                    depth: match step.arg(3) {
                        Some(d) => Depth::Blind(d.length()?.positive_length()),
                        None => Depth::Through,
                    },
                },
                "drill" => {
                    let (on, sketch) = step.drill(end_z.as_ref())?;
                    Work::Pocket {
                        on: Support::Plane(on),
                        sketch,
                        depth: Depth::Drill {
                            depth: match step.arg(4) {
                                Some(d) => Some(d.length()?),
                                None => None,
                            },
                            head: step.drill_head()?,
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
                        end_z = None;
                    }
                    let tool = tool.operand(name.clone(), names)?;
                    step.arg(1)?.boolean_work(op, tool)?
                }
                "fillet" | "round" | "chamfer"
                    if !step.extra(3) && step.arg(1)?.call() == "named_edges" =>
                {
                    let choice = step.arg(1)?;
                    if choice.arg(0)?.site() != step.arg(0)?.site() {
                        return None;
                    }
                    let stock = step.arg(0)?;
                    let edges = vec![EdgeName([
                        choice.arg(1)?.face(stock)?,
                        choice.arg(2)?.face(stock)?,
                    ])];
                    let size = step.arg(2)?.length()?;
                    if step.call() != "chamfer" {
                        Work::Round {
                            edges,
                            radius: size,
                        }
                    } else {
                        Work::Chamfer { edges, size }
                    }
                }
                _ => {
                    end_z = None;
                    Work::Advanced(step.advanced_op(&body.first.name, tool, name.clone(), names)?)
                }
            };
            body.then.push(PlannedFeature { name, work, origin });
        }
        Some(body)
    }
}

impl Lower<'_> {
    pub(super) fn boolean_list(&mut self, call: &Node) -> Option<Value> {
        let (mut body, tools) = if let Some(list) = call.arg(1) {
            (call.argument(0)?.value.clone(), list.items()?)
        } else {
            let (first, rest) = call.arg(0)?.items()?.split_first()?;
            (first.clone(), rest)
        };
        let op = if call.call() == "cut_all" {
            "cut"
        } else {
            "join"
        };
        for tool in tools {
            let arg = |value: Value| {
                Some(Resolved {
                    written: value.span,
                    value,
                })
            };
            body = self.node(
                call.span,
                Kind::Call(op, vec![arg(body), arg(tool.clone())]),
            );
        }
        Some(body)
    }

    pub(super) fn settings(
        &mut self,
        item: &Node,
        part: &mut PlannedPart,
        owner: &Owner,
    ) -> Option<Placement> {
        let plain = item.split_settings();
        let item = plain.as_ref().unwrap_or(item);
        part.reference = item.call() == "reference";
        let place = if part.reference {
            if item.extra(3) {
                self.omitted(owner.clone(), IntentKind::Requirements, item.span);
            }
            2
        } else {
            if let Some(print) = item.argument(2) {
                self.reach(print.written);
                part.print = print.value.motion();
            }
            if !self.print_settings(item, part) || (item.arg(2).is_some() && part.print.is_none()) {
                self.omitted(owner.clone(), IntentKind::Requirements, item.span);
            }
            4
        };
        let Some(arg) = item.argument(place) else {
            return Some(Placement::STILL);
        };
        self.reach(arg.written);
        let Some(motion) = arg.value.motion() else {
            self.omitted(owner.clone(), IntentKind::Places, item.span);
            return None;
        };
        if let Some(fixed) = placement(&motion, &self.constants()) {
            return Some(fixed);
        }
        part.place = Some(motion);
        Some(Placement::STILL)
    }

    pub(super) fn design_parts(&mut self, design: &Node) -> BTreeMap<Site, Key> {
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
        captured: &BTreeMap<Site, Key>,
        checks: &mut super::CheckParams,
    ) {
        let lists = [design.arg(1), design.arg(2)].into_iter().flatten();
        for chosen in std::iter::once(design).chain(lists.clone()) {
            if !self.keeps(&chosen.chosen_by) {
                self.other_requirements(chosen.span, &chosen.chosen_by);
            }
        }
        for (span, switches) in std::mem::take(&mut self.other_guards) {
            if !self.keeps(&switches) {
                self.other_requirements(span, &switches);
            }
        }
        for list in lists {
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

    /// Report the checks that only another selection asks for, which the capture never sees
    fn other_requirements(&mut self, span: Span, switches: &Switches) {
        let switches: Vec<_> = switches
            .iter()
            .filter_map(|switch| Some(format!("{switch} = {}", self.choices.get(switch)?.selected)))
            .collect();
        let why = format!(
            "line {}: only the requirements for {} are captured",
            self.source.place(span.start).line,
            switches.join(", ")
        );
        self.loss_why(Owner::Global, IntentKind::Requirements, why);
    }

    pub(super) fn target(&self, node: &Node, captured: &BTreeMap<Site, Key>) -> Option<Key> {
        // An omitted mate can change the final location of any connected part.
        if self.notes.iter().any(|(_, n)| n.what == IntentKind::Mates) {
            return None;
        }
        // Only the very same part call can target a placement. In particular a
        // body selector, an uncaptured sibling or a namesake cannot stand in.

        node.any_part_raw_and_key()?;
        if !self.keeps_switches_of(node) {
            return None;
        }
        let part = captured.get(&node.site())?;
        if self.parts.occurrences.is_empty() {
            return Some(part.clone());
        }
        let mut places = self.parts.occurrences.iter().filter(|p| p.part == *part);
        let place = places.next()?;
        places.next().is_none().then(|| place.name.clone())
    }
    pub(super) fn placed_check(
        &self,
        item: &Node,
        captured: &BTreeMap<Site, Key>,
    ) -> Option<Check> {
        let target = |node| self.target(node, captured);
        match item.call() {
            // Only an exact length has no dependency on the caller's printer.
            // round_hole, along and around change what the SDK measures.
            "clearance" if !item.extra(5) => Some(Check::Clearance {
                between: [target(item.arg(0)?)?, target(item.arg(1)?)?],
                gap: item.arg(2)?.length()?,
                pulled: match item.arg(3) {
                    Some(by) => Some(by.coords()?),
                    None => None,
                },
                within: match item.arg(4) {
                    Some(limit) => limit.length()?,
                    None => Formula::mm(GAP_WITHIN),
                },
            }),
            "rests_on" if !item.extra(4) => Some(Check::RestsOn {
                upper: target(item.arg(0)?)?,
                lower: target(item.arg(1)?)?,
                down: match item.arg(2) {
                    Some(dir) => dir.direction()?,
                    None => PlannedDirection::Cardinal(CardinalAxis::NegZ),
                },
                within: match item.arg(3) {
                    Some(limit) => limit.length()?,
                    None => Formula::fixed(feruscad::RestOptions::default().within),
                },
            }),
            "with_removal" => self.procedure(item, captured),
            "assembly_order" if !item.extra(2) => {
                let base = item
                    .arg(0)?
                    .items()?
                    .iter()
                    .map(|p| target(p))
                    .collect::<Option<_>>()?;
                let mut steps = Vec::new();
                for step in item.arg(1)?.items()? {
                    if step.call() != "insert_step" || step.extra(3) {
                        return self.procedure(item, captured);
                    }
                    steps.push(PlannedInsertStep {
                        part: target(step.arg(0)?)?,
                        approach: step.arg(1)?.direction()?,
                        distance: step.arg(2)?.length()?,
                    });
                }
                Some(Check::AssemblyOrder { base, steps })
            }
            _ => None,
        }
    }

    fn measure(
        &mut self,
        item: &Node,
        captured: &BTreeMap<Site, Key>,
        checks: &mut super::CheckParams,
    ) -> Option<()> {
        if !self.keeps_switches_of(item) {
            return None;
        }
        if item.call() == "independent_parts" && !item.extra(1) {
            let Kind::Text(reason) = &item.arg(0)?.kind else {
                return None;
            };
            let reason = reason.trim();
            if reason.is_empty() {
                return None;
            }
            self.require(reason.to_owned(), Check::IndependentParts);
            return Some(());
        }
        if item.call() == "fit_of" {
            let parts = [
                self.target(item.arg(0)?, captured)?,
                self.target(item.arg(1)?, captured)?,
            ];
            return self.fit_requirement(item, parts);
        }
        if item.call() == "keeps_clear"
            && let Some(([fixed, moving], travel)) = item.slide()
        {
            let parts = [
                self.target(fixed, captured)?,
                self.target(moving, captured)?,
            ];
            self.defer(
                item,
                super::choices::Clearance::Slide(parts, travel, item.arg(1)?.length()?),
            );
            return Some(());
        }
        if let Some(check) = self
            .placed_check(item, captured)
            .or_else(|| self.motion_requirement(item, captured))
        {
            if !super::keep_check(&check, checks) {
                return None;
            }
            // With a tighter tolerance the default check is independent.
            // The SDK rounds the remaining gap to the nearest 1e-6 mm.
            if let Check::Clearance { gap, within, .. } = &check
                && !Parameters::default()
                    .value_of(within)
                    .is_ok_and(|q| q.value >= GAP_WITHIN)
            {
                self.require(
                    "clearance must exclude contact before applying within".into(),
                    Check::Formula {
                        left: gap.clone() - Formula::mm(GAP_WITHIN),
                        limit: Limit::GreaterOrEqual,
                        right: Formula::mm(0.5e-6),
                    },
                );
            }
            self.require(self.source.slice(item.span).into(), check);
            return Some(());
        }
        if let Some(all) = self.assembly_checks(item, captured) {
            if !all.iter().all(|check| super::keep_check(check, checks)) {
                return None;
            }
            for check in all {
                self.require(self.source.slice(item.span).into(), check);
            }
            return Some(());
        }
        let part = captured.get(&item.arg(0)?.site())?;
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

    fn assembly(&mut self, design: &Node, captured: &mut BTreeMap<Site, Key>) -> Option<()> {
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
        for item in parts.items()? {
            if matches!(item.kind, Kind::Arms(..)) {
                self.switched_part(item, &mut raw_parts, &held, captured);
                continue;
            }
            if let Some((_, name)) = item.any_part_raw_and_key()
                && self.scope.includes(&Owner::Part(name))
            {
                self.reach_origin(item);
            }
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
                let lowered = if item.call() == "split_part" {
                    item.split_part(&name)
                } else {
                    body.value
                        .body(name.clone())
                        .map(|body| PlannedPart::from_body(name.clone(), body))
                        .or_else(|| body.value.wave_part(name.clone()))
                        .or_else(|| body.value.surface_part(name))
                };
                if let Some(mut part) = lowered {
                    let place = self.settings(item, &mut part, &owner);
                    if place.is_some() {
                        captured.insert(item.site(), part.name.clone());
                        let mut body = body.value.as_ref();
                        captured.insert(body.site(), part.name.clone());
                        while body.call() == "named" {
                            body = body.arg(0)?;
                            captured.insert(body.site(), part.name.clone());
                        }
                    }
                    let is_held = held
                        .iter()
                        .any(|(key, held_raw, _)| *key == part.name && *held_raw == raw);
                    self.parts.occurrences.push(Occurrence {
                        name: part.name.clone(),
                        part: part.name.clone(),
                        place: place.unwrap_or(Placement::STILL),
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
                if let Some(mut part) =
                    self.lower_multi_body_part(name, item, &bodies_arg.value, &owner)
                {
                    let place = self.settings(item, &mut part, &owner);
                    if place.is_some() {
                        captured.insert(item.site(), part.name.clone());
                    }
                    let is_held = held
                        .iter()
                        .any(|(key, held_raw, _)| *key == part.name && *held_raw == raw);
                    self.parts.occurrences.push(Occurrence {
                        name: part.name.clone(),
                        part: part.name.clone(),
                        place: place.unwrap_or(Placement::STILL),
                        is_held,
                    });
                    self.parts.parts.push(part);
                    continue;
                }
                continue;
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

    pub(super) fn lower_multi_body_part(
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
        let mut materials = BTreeMap::new();
        let mut recipes = vec![];
        let classic = items
            .iter()
            .all(|entry| entry.arg(1).and_then(|s| s.body(key("stock"))).is_some());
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
            let captured = if classic {
                solid
                    .value
                    .body(body_key.clone())
                    .map(|body| planned_bodies.push(body))
            } else {
                solid
                    .value
                    .surface_body()
                    .or_else(|| solid.value.wave_part(key("body"))?.wave2e_body().cloned())
                    .map(|body| recipes.push((body_key.clone(), body)))
            };
            if captured.is_none() {
                self.omitted(owner.clone(), IntentKind::Features, part_node.span);
                self.omitted(owner.clone(), IntentKind::Sketches, solid.value.span);
                return None;
            }
            if let Some(material) = entry.argument(2) {
                self.reach(material.written);
                if let Some(filament) = material.value.filament() {
                    materials.insert(body_key, filament);
                } else {
                    extra_requirements.push(entry.span);
                }
            }
        }
        let Ok(mut part) = (if classic {
            PlannedPart::new_bodies(part_name, planned_bodies)
        } else {
            PlannedPart::from_recipes(part_name, recipes)
        }) else {
            self.omitted(owner.clone(), IntentKind::Features, part_node.span);
            self.omitted(owner.clone(), IntentKind::Sketches, bodies_node.span);
            return None;
        };
        part.manufacturing.filaments = materials;
        for span in extra_requirements {
            self.omitted(owner.clone(), IntentKind::Requirements, span);
        }
        Some(part)
    }
}
