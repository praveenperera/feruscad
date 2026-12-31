//! Texts, fonts and drawing files as inputs, what is drawn and measured from them, and parts that a
//! `match` chooses

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use feruscad_files::parametric::{
    Boolean, ContentInput, DrawingInput, DrawnBound, DrawnRule, FontInput, Formula, FormulaError,
    IntentKind, Key, Occurrence, Parameters, PlannedDirection, PlannedDrawing, PlannedPart,
    Reference, TextInput, Words,
};
use feruscad_kernel::{Placement, TextAlign};
use feruscad_units::{Dimension, Quantity};

use super::printer::Rule;
use super::{Kind, Lower, Node, Owner, Resolved, Site, Value, choices, expand, sketch::is_zero};
use crate::check::InputKind;
use crate::source::Span;

/// Drawings inside of one another, below what a project file takes
const MOST_NESTED: usize = 15;

/// An input that is no number
pub(super) struct Content {
    span: Span,
    input: ContentInput,
}

/// A flat drawing that depends on inputs, with the call that makes it
pub(super) struct Drawing {
    plan: PlannedDrawing,
    /// The row that holds it
    name: Option<Key>,
    pub(super) source: Value,
}

type Row = (Key, Formula);

impl Node {
    fn drawing(&self) -> Option<&Drawing> {
        match &self.kind {
            Kind::Drawing(own) => Some(own),
            _ => None,
        }
    }

    /// The call as the model has it, also when a drawing took its place
    pub(super) fn authored(&self) -> &Self {
        self.drawing().map_or(self, |own| &own.source)
    }

    /// What the model draws here. A drawing with a row of its own goes by its name
    pub(super) fn outline(&self) -> Option<PlannedDrawing> {
        self.outline_within(MOST_NESTED)
    }

    fn outline_within(&self, depth: usize) -> Option<PlannedDrawing> {
        if let Some(own) = self.drawing() {
            return Some(match &own.name {
                Some(name) => PlannedDrawing::Named(Reference::new(name)),
                None => own.plan.clone(),
            });
        }
        if let Some(sketch) = self.profile_sketch() {
            return Some(sketch.into());
        }
        if let Some(strokes) = self.strokes() {
            return Some(strokes.into());
        }
        let next = depth.checked_sub(1)?;
        let base = || self.arg(0)?.outline_within(next).map(Box::new);
        Some(match self.call() {
            "drawing" => *base()?,
            "centered" if !self.extra(1) => PlannedDrawing::Centered(base()?),
            "moved" if !self.extra(2) => {
                let by = self.arg(1)?.coords::<2>()?;
                let base = base()?;
                if by.iter().all(is_zero) {
                    *base
                } else {
                    PlannedDrawing::Moved {
                        base,
                        by: Box::new(by),
                    }
                }
            }
            "join" | "cut" | "common" if !self.extra(2) => {
                let mut first = self;
                let mut tools = vec![];
                while first.drawing().is_none() && first.call() == self.call() && !first.extra(2) {
                    tools.push(first.arg(1)?.outline_within(next)?);
                    first = first.arg(0)?;
                    if tools.len() > expand::MAX_ITEMS {
                        return None;
                    }
                }
                tools.reverse();
                PlannedDrawing::Combined {
                    base: Box::new(first.outline_within(next)?),
                    op: self.set_operation(),
                    tools,
                }
            }
            _ => return None,
        })
    }

    fn set_operation(&self) -> Boolean {
        match self.call() {
            "join" => Boolean::Join,
            "cut" => Boolean::Cut,
            _ => Boolean::Common,
        }
    }

    fn drawing_of_call(&self) -> Option<PlannedDrawing> {
        let base = || self.arg(0)?.drawing().map(|own| Box::new(own.plan.clone()));
        Some(match self.call() {
            "draw" if !self.extra(4) => PlannedDrawing::Text {
                font: match &self.arg(0)?.kind {
                    Kind::Font(name) => Reference::new(name),
                    _ => return None,
                },
                words: match &self.arg(1)?.kind {
                    Kind::Input(name) => Words::Input(Reference::new(name)),
                    Kind::Text(letters) => Words::Fixed(letters.clone()),
                    _ => return None,
                },
                size: self.arg(2)?.length()?,
                align: match self.arg(3).map(Self::call) {
                    None | Some("Left") => TextAlign::Left,
                    Some("Center") => TextAlign::Center,
                    Some("Right") => TextAlign::Right,
                    Some(_) => return None,
                },
            },
            "drawing" if !self.extra(1) => {
                let file = self.arg(0)?;
                let Kind::Input(name) = &file.arg(0)?.kind else {
                    return None;
                };
                if file.call() != "read_svg" || file.extra(1) {
                    return None;
                }
                PlannedDrawing::File(Reference::new(name))
            }
            "centered" if !self.extra(1) => PlannedDrawing::Centered(base()?),
            "moved" if !self.extra(2) => PlannedDrawing::Moved {
                base: base()?,
                by: Box::new(self.arg(1)?.coords()?),
            },
            "join" | "cut" | "common" if !self.extra(2) && self.profile_sketch().is_none() => {
                let plan = |i| {
                    let own = self.arg(i)?;
                    match own.drawing() {
                        Some(own) => Some(own.plan.clone()),
                        None => own.outline(),
                    }
                };
                PlannedDrawing::Combined {
                    base: Box::new(plan(0)?),
                    op: self.set_operation(),
                    tools: vec![plan(1)?],
                }
            }
            _ => return None,
        })
    }

    /// Whether this rounded rectangle ends in half circles, wherever it lies
    ///
    /// Its place may follow the index of a loop, which no sketch can hold
    pub(super) fn is_capsule(&self) -> bool {
        let Kind::Call(name, args) = &self.kind else {
            return false;
        };
        let sizes = args.iter().take(3).cloned().collect();
        super::profiles2d::capsule(&self.with_kind(Kind::Call(name, sizes))).is_some()
    }

    /// Where the open end of a shell looks, which `faces().facing(Z)` names without `flat()`
    ///
    /// No side of an upright box with round corners looks along it, nor does a bevel, so all it
    /// finds is flat
    pub(super) fn open_end(&self) -> Option<PlannedDirection> {
        let faces = self.arg(1)?;
        faces.cap_direction()?;
        let mut stock = self.arg(0)?;
        while stock.call() == "chamfer" {
            stock = stock.arg(0)?;
        }
        let is_upright = stock.call() == "extrude"
            && stock.arg(0)?.call() == "rounded_rectangle"
            && stock.arg(2).is_none();
        is_upright.then(|| faces.arg(1)?.direction()).flatten()
    }

    /// The first of the parts that a choice switches between, which all have one name
    pub(super) fn first_arm(&self) -> Option<&Self> {
        match &self.kind {
            Kind::Arms(_, arms) => arms.first().map(|(_, part)| part.as_ref()),
            _ => None,
        }
    }
}

fn bound_name(drawing: &Key, bound: DrawnBound) -> String {
    let side = match bound {
        DrawnBound::Width => "width",
        DrawnBound::Height => "height",
        DrawnBound::Left => "left",
        DrawnBound::Bottom => "bottom",
        DrawnBound::Right => "right",
        DrawnBound::Top => "top",
    };
    format!("{drawing}_{side}")
}

/// What stands in the row of a rule until the solver draws it
pub(super) fn placeholder(rule: &DrawnRule) -> Formula {
    let dimension = match rule {
        DrawnRule::Drawing(_) => Dimension::AREA,
        DrawnRule::Bound { .. } | DrawnRule::CapitalSize { .. } => Dimension::LENGTH,
    };
    Formula::value(Quantity::new(1., dimension))
}

impl Lower<'_> {
    /// Takes a text or a drawing file as an input that a drawing can follow
    pub(super) fn content_input(
        &mut self,
        input: &crate::check::ProgramInput,
        name: &Key,
        span: Span,
    ) -> Option<Kind> {
        let read = |own: &Self| (own.read)(crate::FileName::OfModel(&input.default)).ok();
        let (kind, content) = match &input.kind {
            InputKind::Text(least, most) => {
                let own = TextInput::new(&*input.default, *least..=*most).ok()?;
                (Kind::Input(name.clone()), ContentInput::Text(own))
            }
            InputKind::File(parse) => {
                let bytes = read(self)?;
                parse(&bytes).ok()?;
                if input.ty == "Font" {
                    let own = FontInput::new(bytes.clone()).ok()?;
                    (Kind::Font(name.clone()), ContentInput::Font(own))
                } else {
                    let own = DrawingInput::svg(bytes).ok()?;
                    (Kind::Input(name.clone()), ContentInput::Drawing(own))
                }
            }
            _ => return None,
        };
        let input = content;
        self.contents.insert(name.clone(), Content { span, input });
        Some(kind)
    }

    /// Puts a drawing or its measures in the place of the call that makes them
    pub(super) fn drawn_value(&mut self, node: &Value) -> Option<Value> {
        let rows = |bounds: [DrawnBound; 2]| Some((node.arg(0)?.drawn_bounds()?, bounds));
        match node.call() {
            "size_for_capitals" if !node.extra(2) => {
                let Kind::Font(font) = &node.arg(0)?.kind else {
                    return None;
                };
                let font = Reference::new(font);
                let height = node.arg(1)?.length()?;
                let height = self.while_in_arms(node.span, height);
                let rule = DrawnRule::CapitalSize { font, height };
                let name = self.drawn_row(node.span, "capital_size", rule);
                return Some(self.node(node.span, Kind::Scalar(Formula::of(&name))));
            }
            "low" => {
                let (own, all) = rows([DrawnBound::Left, DrawnBound::Bottom])?;
                return Some(self.corner(node.span, own, all));
            }
            "high" => {
                let (own, all) = rows([DrawnBound::Right, DrawnBound::Top])?;
                return Some(self.corner(node.span, own, all));
            }
            "center" => {
                let (own, low) = rows([DrawnBound::Left, DrawnBound::Bottom])?;
                let middle = low.into_iter().zip([DrawnBound::Right, DrawnBound::Top]);
                let middle = middle.map(|(low, high)| {
                    let sum =
                        self.bound_of(node.span, own, low) + self.bound_of(node.span, own, high);
                    self.node(node.span, Kind::Scalar(sum / Formula::number(2.)))
                });
                let middle = middle.collect();
                return Some(self.node(node.span, Kind::Items(middle)));
            }
            "width" | "height" => return self.drawn_size(node.span, node.arg(0)?, node.call()),
            "bounds" | "extrude" => return self.with_named_drawing(node, 0),
            "raised" | "engraved" | "pierced" => return self.with_named_drawing(node, 1),
            _ => {}
        }
        let plan = self.plan_in_arms(node.span, node.drawing_of_call()?)?;
        let own = Drawing {
            plan,
            name: None,
            source: node.clone(),
        };
        Some(self.node(node.span, Kind::Drawing(Rc::new(own))))
    }

    /// The width or the height of the bounds of a drawing
    pub(super) fn drawn_size(&mut self, span: Span, bounds: &Node, side: &str) -> Option<Value> {
        let drawing = bounds.drawn_bounds()?;
        let bound = match side {
            "width" => DrawnBound::Width,
            "height" => DrawnBound::Height,
            _ => return None,
        };
        let size = self.bound_of(span, drawing, bound);
        Some(self.node(span, Kind::Scalar(size)))
    }

    fn corner(&mut self, span: Span, drawing: &Key, bounds: [DrawnBound; 2]) -> Value {
        let corner = bounds.map(|bound| {
            let own = self.bound_of(span, drawing, bound);
            self.node(span, Kind::Scalar(own))
        });
        self.node(span, Kind::Items(corner.into()))
    }

    fn bound_of(&mut self, span: Span, drawing: &Key, bound: DrawnBound) -> Formula {
        let rule = DrawnRule::Bound {
            drawing: Reference::new(drawing),
            bound,
        };
        Formula::of(&self.drawn_row(span, &bound_name(drawing, bound), rule))
    }

    /// An arm is drawn for every selection, so its sizes must work while another one is selected
    fn plan_in_arms(&mut self, span: Span, plan: PlannedDrawing) -> Option<PlannedDrawing> {
        if !self.is_in_arm() {
            return Some(plan);
        }
        match plan {
            PlannedDrawing::Text {
                font,
                words,
                size,
                align,
            } => Some(PlannedDrawing::Text {
                font,
                words,
                size: self.while_in_arms(span, size),
                align,
            }),
            PlannedDrawing::Combined { .. } => None,
            other => Some(other),
        }
    }

    /// Gives the drawing in an argument its row
    fn with_named_drawing(&mut self, node: &Value, place: usize) -> Option<Value> {
        let own = node.arg(place)?.drawing()?;
        if own.name.is_some() {
            return None;
        }
        let Kind::Call(call, mut args) = node.kind.clone() else {
            return None;
        };
        let given = args[place].take()?;
        args[place] = Some(Resolved {
            written: given.written,
            value: self.named_drawing("drawing", given.value),
        });
        Some(self.node(node.span, Kind::Call(call, args)))
    }

    /// Gives a drawing a row with this name, unless it has one
    pub(super) fn named_drawing(&mut self, name: &str, value: Value) -> Value {
        let Some(own) = value.drawing().filter(|own| own.name.is_none()) else {
            return value;
        };
        let rule = DrawnRule::Drawing(own.plan.clone());
        let row = self.drawn_row(value.span, name, rule);
        self.drawing_calls.insert(row.clone(), own.source.clone());
        let own = Drawing {
            plan: own.plan.clone(),
            name: Some(row),
            source: own.source.clone(),
        };
        let own = self.node(value.span, Kind::Drawing(Rc::new(own)));
        own.with_switches(&value.chosen_by)
    }

    fn drawn_row(&mut self, span: Span, name: &str, rule: DrawnRule) -> Key {
        let known = self.rules.iter().find_map(|(name, own)| match own {
            Rule::Drawn(own) if *own == rule => Some(name.clone()),
            _ => None,
        });
        if let Some(name) = known {
            return name;
        }
        let names = std::iter::once(name.to_owned())
            .chain((2..).map(|n| format!("{name}_{n}")))
            .map(|own| own.parse().unwrap_or_else(|_| super::key("drawing")))
            .chain((2..).map(|n| super::key(&format!("drawing_{n}"))));
        let mut names = names.filter(|own| !self.parameter_names.contains(own));
        let name: Key = names.next().expect("there is always another number");
        self.parameter_names.insert(name.clone());
        self.formulas.push((span, name.clone(), placeholder(&rule)));
        self.rules.insert(name.clone(), Rule::Drawn(rule));
        name
    }

    /// Whether a size changes with a drawing, so that it is known only after all drawings
    pub(super) fn follows_drawing(&self, formula: &Formula) -> bool {
        let rows = self.formulas.iter();
        let rows = rows.map(|(_, name, own)| (name, own));
        !formula
            .parameters()
            .is_disjoint(&self.behind_drawings(rows))
    }

    fn behind_drawings<'a>(
        &self,
        rows: impl Iterator<Item = (&'a Key, &'a Formula)>,
    ) -> BTreeSet<Key> {
        let mut behind = BTreeSet::new();
        for (name, formula) in rows {
            if matches!(self.rules.get(name), Some(Rule::Drawn(_)))
                || !choices::dependencies(&self.rules, name, formula).is_disjoint(&behind)
            {
                behind.insert(name.clone());
            }
        }
        behind
    }

    /// Takes out the rows that wait for a drawing
    pub(super) fn split_drawn(&self, rows: Vec<Row>) -> (Vec<Row>, Vec<Row>) {
        let behind = self.behind_drawings(rows.iter().map(|(name, own)| (name, own)));
        rows.into_iter()
            .partition(|(name, _)| !behind.contains(name))
    }

    /// Adds the inputs that the drawings need, and then the rows that wait for them in their order
    pub(super) fn with_drawn(
        &self,
        mut parameters: Parameters,
        rows: Vec<Row>,
    ) -> Result<Parameters, FormulaError> {
        let rules = rows.iter().filter_map(|(name, _)| self.rules.get(name));
        let mut needed: BTreeSet<Key> = rules
            .filter_map(|rule| match rule {
                Rule::Drawn(rule) => Some(rule.needs()),
                _ => None,
            })
            .flatten()
            .collect();
        needed.extend(self.asked_parameters());
        for name in needed {
            if let Some(own) = self.contents.get(&name) {
                parameters = parameters.with_content(name, own.input.clone())?;
            }
        }
        for (name, formula) in rows {
            parameters = match self.rules.get(&name) {
                Some(Rule::Drawn(rule)) => parameters.with_drawn(name, rule.clone())?,
                Some(Rule::Lookup(choice, arms)) => {
                    parameters.with_lookup(name, choice.clone(), arms.clone())?
                }
                _ => parameters.with_equations(vec![(name, formula)])?,
            };
        }
        Ok(parameters)
    }

    /// What the parts and the checks follow
    fn asked_parameters(&self) -> BTreeSet<Key> {
        let parts = self.parts.parts.iter().flat_map(|own| own.all_parameters());
        let checks = self.parts.requirements.iter();
        let checks = checks.flat_map(|own| own.check.parameters());
        let gaps = self.clearances.iter();
        let gaps = gaps.flat_map(|(_, own)| own.parameters());
        parts.chain(checks).chain(gaps).collect()
    }

    /// The choices that the parts and the rows that wait for a drawing need
    pub(super) fn waiting_choices(&self, rows: &[Row]) -> BTreeSet<Key> {
        let rows = rows
            .iter()
            .filter_map(|(name, _)| match self.rules.get(name) {
                Some(Rule::Lookup(choice, _)) => Some(choice.clone()),
                _ => None,
            });
        let parts = self.parts.parts.iter();
        let parts = parts.filter_map(|part| Some(part.chosen_by()?.0.clone()));
        rows.chain(parts).collect()
    }

    /// Drops the drawings that nothing uses, and reports each input that no drawing follows. The
    /// calls behind the others are captured
    pub(super) fn keep_used_drawings(&mut self) -> BTreeMap<Site, (&'static str, Owner)> {
        let mut captured = BTreeMap::new();
        let is_optional = |own: Option<&Rule>| {
            matches!(
                own,
                Some(Rule::Drawn(DrawnRule::Drawing(_) | DrawnRule::Bound { .. }))
            )
        };
        let mut used = self.asked_parameters();
        for (_, name, formula) in self.formulas.iter().rev() {
            if used.contains(name) || !is_optional(self.rules.get(name)) {
                used.extend(choices::dependencies(&self.rules, name, formula));
            }
        }
        let rules = &self.rules;
        self.formulas
            .retain(|(_, name, _)| used.contains(name) || !is_optional(rules.get(name)));
        for (name, source) in &self.drawing_calls {
            if used.contains(name) {
                source.calls(&mut captured, &Owner::Global);
            }
        }
        let is_unused = |(name, own): &(&Key, &Content)| {
            !used.contains(*name) && !matches!(own.input, ContentInput::Font(_))
        };
        let unused = self.contents.iter().filter(is_unused);
        let unused: Vec<_> = unused.map(|(_, own)| own.span).collect();
        for span in unused {
            self.omitted(Owner::Binding(span), IntentKind::Equations, span);
        }
        captured
    }

    /// One value for the parts of all arms of a `match`
    pub(super) fn part_arms(
        &mut self,
        span: Span,
        choice: &Key,
        labels: &[String],
        values: &[Value],
    ) -> Option<Value> {
        if !values.iter().all(|own| own.is_part()) {
            return None;
        }
        let arms = labels.iter().cloned().zip(values.iter().cloned());
        let node = self.node(span, Kind::Arms(choice.clone(), arms.collect()));
        let active = self.active.clone();
        self.expansion.record_part(node.site(), &active);
        Some(node)
    }

    /// Adds a part that a choice switches, and names all of its calls
    pub(super) fn switched_part<'a>(
        &mut self,
        item: &'a Node,
        raw_parts: &mut BTreeMap<Key, &'a str>,
        held: &[(Key, &str, Span)],
        captured: &mut BTreeMap<Site, Key>,
    ) {
        let Kind::Arms(choice, arms) = &item.kind else {
            return;
        };
        let first = item.first_arm().and_then(Node::any_part_raw_and_key);
        let is_same = |(_, part): &(String, Value)| part.any_part_raw_and_key() == first;
        let has_one_name = arms.iter().all(is_same);
        let Some((raw, name)) = first.filter(|_| has_one_name) else {
            self.omitted(Owner::Global, IntentKind::Features, item.span);
            return;
        };
        let owner = Owner::Part(name.clone());
        if self.scope.includes(&owner) {
            self.reach_origin(item);
        }
        if let Some(prev) = raw_parts.insert(name.clone(), raw) {
            let line = self.source.place(item.span.start).line;
            let why =
                format!("line {line}: part name {raw:?} collides with {prev:?} as key {name}");
            self.loss_why(Owner::Global, IntentKind::Features, why);
            return;
        }
        if !self.scope.includes(&owner) {
            return;
        }
        let Some((part, place)) = self.chosen_part(choice, arms, &name, &owner) else {
            self.omitted(owner, IntentKind::Features, item.span);
            return;
        };
        captured.insert(item.site(), name.clone());
        captured.extend(arms.iter().map(|(_, own)| (own.site(), name.clone())));
        let is_held = |(key, held_raw, _): &(Key, &str, Span)| *key == name && *held_raw == raw;
        self.parts.occurrences.push(Occurrence {
            name: name.clone(),
            part: name.clone(),
            place,
            is_held: held.iter().any(is_held),
        });
        self.parts.parts.push(part);
    }

    fn chosen_part(
        &mut self,
        choice: &Key,
        arms: &[(String, Value)],
        name: &Key,
        owner: &Owner,
    ) -> Option<(PlannedPart, Placement)> {
        let mut parts = Vec::with_capacity(arms.len());
        let mut places = Vec::with_capacity(arms.len());
        for (label, item) in arms {
            let body = item.argument(1)?;
            self.reach(body.written);
            let mut part = if item.call() == "part_of_bodies" {
                self.lower_multi_body_part(name.clone(), item, &body.value, owner)?
            } else {
                body.value.part_body(name)?
            };
            places.push(self.settings(item, &mut part, owner)?);
            parts.push((label.clone(), part));
        }
        let place = places.pop()?;
        if places.iter().any(|own| *own != place) {
            return None;
        }
        let selected = self.choices.get(choice)?.selected.clone();
        let part = PlannedPart::by_choice(choice, &selected, parts).ok()?;
        Some((part, place))
    }
}

impl Node {
    /// The drawing whose bounds this call takes
    pub(super) fn drawn_bounds(&self) -> Option<&Key> {
        let drawing = self.arg(0)?.drawing()?;
        drawing.name.as_ref().filter(|_| self.call() == "bounds")
    }
}
