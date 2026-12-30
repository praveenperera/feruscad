//! Which switches decided a value, so that a part or a check taken out of it still names them.
use std::collections::HashMap;

use super::{
    BTreeMap, BTreeSet, Expr, ExprKind, Key, Kind, Lower, Node, Owner, Rc, Resolved, Scope, Site,
    Value, bare,
    expand::{self, Expansion},
};

pub(super) type Switches = BTreeSet<Key>;

/// How an expression reads its operands
#[derive(Clone, Copy)]
pub(super) enum Reading {
    /// Takes one value out of another
    Extract,
    /// Arranges or inspects the outer list, whose items keep their own switches
    Arrange,
    /// Joins inner lists, whose switches decide where items after them go
    Flatten,
    /// Works out a value from everything in its operands
    Compute,
    /// Passes on or chooses values, which already have their switches
    Pass,
}

/// Each call that assembles a value, with the switch sets under which it appears
type Calls = BTreeMap<Site, BTreeSet<Switches>>;

impl Node {
    /// Whether a list or a call holds a part, which can be taken out later
    pub(super) fn holds_part(kind: &Kind) -> bool {
        match kind {
            Kind::Call("part" | "split_part" | "part_of_bodies", _) => true,
            Kind::Call(_, args) => args.iter().flatten().any(|arg| arg.value.holds_part),
            _ => kind.members().any(|value| value.holds_part),
        }
    }

    pub(super) fn is_part(&self) -> bool {
        matches!(self.call(), "part" | "split_part" | "part_of_bodies")
    }

    pub(super) fn with_switches(self: Rc<Self>, switches: &Switches) -> Value {
        if switches.is_subset(&self.chosen_by) {
            return self;
        }
        let mut chosen_by = self.chosen_by.clone();
        chosen_by.extend(switches.iter().cloned());
        let own =
            Rc::try_unwrap(self).unwrap_or_else(|shared| shared.with_kind(shared.kind.clone()));
        Rc::new(own.with_chosen_by(chosen_by))
    }

    /// The switches of a value and of everything in its lists and fields
    fn switches_within(&self) -> Switches {
        let mut found = self.chosen_by.clone();
        let mut seen = BTreeSet::new();
        let mut pending: Vec<_> = self.kind.members().collect();
        while let Some(value) = pending.pop() {
            if value.is_decided && seen.insert(Rc::as_ptr(value)) {
                found.extend(value.chosen_by.iter().cloned());
                pending.extend(value.kind.members());
            }
        }
        found
    }

    fn is_same_as(&self, other: &Self) -> bool {
        let same = match (&self.kind, &other.kind) {
            (Kind::Whole(a), Kind::Whole(b)) => a == b,
            (Kind::Truth(a), Kind::Truth(b)) => a == b,
            (Kind::Text(a), Kind::Text(b)) => a == b,
            (Kind::Switch(a, on), Kind::Switch(b, other)) => (a, on) == (b, other),
            (Kind::Choice(a), Kind::Choice(b)) => a == b,
            (Kind::Scalar(a), Kind::Scalar(b)) => a == b,
            (Kind::Integer(a, _), Kind::Integer(b, _)) => a == b,
            (Kind::Call(..), Kind::Call(..)) => self.site() == other.site(),
            _ => false,
        };
        same && other.chosen_by.is_subset(&self.chosen_by)
    }
}

impl Kind {
    fn members(&self) -> Box<dyn Iterator<Item = &Value> + '_> {
        match self {
            Kind::Items(items) => Box::new(items.iter()),
            Kind::Record(fields) => Box::new(fields.values()),
            Kind::Lists(rows) => Box::new(rows.cases.iter().flatten()),
            Kind::Arms(_, parts) => Box::new(parts.iter().map(|(_, part)| part)),
            _ => Box::new(std::iter::empty()),
        }
    }

    pub(super) fn is_decided(&self) -> bool {
        self.members().any(|value| value.is_decided)
    }
}

impl Lower<'_> {
    pub(super) fn reading(&self, e: &Expr) -> Reading {
        if self.syntax.helper(e).is_some() {
            return Reading::Pass;
        }
        if let Some((name, _)) = self
            .syntax
            .builtin(e)
            .or_else(|| expand::additional_builtin(e))
        {
            return match name {
                "len" | "is_empty" | "reversed" | "concat" => Reading::Arrange,
                "flat" => Reading::Flatten,
                _ => Reading::Compute,
            };
        }
        match &e.kind {
            ExprKind::Index { .. } | ExprKind::Field { .. } => Reading::Extract,
            ExprKind::Call { name, .. }
                if name.text.as_ref() == "Ok" || self.syntax.record_fields(e.span).is_some() =>
            {
                Reading::Pass
            }
            ExprKind::Name(_)
            | ExprKind::Match { .. }
            | ExprKind::If { .. }
            | ExprKind::Block(_)
            | ExprKind::For(_)
            | ExprKind::List(_)
            | ExprKind::Tuple(_)
            | ExprKind::Bool(_)
            | ExprKind::Real(_)
            | ExprKind::Whole(_) => Reading::Pass,
            // the parts and checks of a design are read one by one
            _ if self
                .syntax
                .call(e)
                .is_some_and(|(name, _)| name == "design") =>
            {
                Reading::Pass
            }
            _ => Reading::Compute,
        }
    }

    pub(super) fn expr(&mut self, expr: &Expr) -> Value {
        let outer = std::mem::take(&mut self.expansion.operands);
        let value = self.lowered(expr);
        let operands = std::mem::replace(&mut self.expansion.operands, outer);
        let value = if operands.is_empty() {
            value
        } else {
            let reading = self.reading(bare(expr));
            self.decided_by_operands(value, reading, &operands)
        };
        if value.is_decided {
            self.expansion.operands.push(value.clone());
        }
        value
    }

    fn decided_by_operands(&mut self, value: Value, reading: Reading, operands: &[Value]) -> Value {
        let mut switches = Switches::new();
        for operand in operands {
            match reading {
                Reading::Pass => return value,
                Reading::Extract | Reading::Arrange => {
                    switches.extend(operand.chosen_by.iter().cloned());
                }
                Reading::Flatten => {
                    switches.extend(operand.chosen_by.iter().cloned());
                    // the lists that `flat` joins decide where the items after them go
                    for group in operand.items().into_iter().flatten() {
                        if group.items().is_some() {
                            switches.extend(group.chosen_by.iter().cloned());
                        }
                    }
                }
                Reading::Compute => switches.extend(operand.switches_within()),
            }
        }
        let is_group = matches!(value.kind, Kind::Call(..))
            || matches!(reading, Reading::Arrange | Reading::Flatten);
        if is_group && !matches!(reading, Reading::Extract) {
            value.with_switches(&switches)
        } else {
            self.decided(value, &switches)
        }
    }

    /// Record the switches on a value and on every part in it, as another selection can take
    /// another value
    pub(super) fn decided(&mut self, value: Value, switches: &Switches) -> Value {
        self.decided_over(value, switches, None)
    }

    /// Record the switches on what the other value replaces or leaves out
    pub(super) fn decided_over(
        &mut self,
        value: Value,
        switches: &Switches,
        other: Option<&Value>,
    ) -> Value {
        // a whole design reports every switch that it fixes
        if switches.is_empty() || !matches!(self.scope, Scope::Part { .. }) {
            return value;
        }
        let span = value.span;
        let mut marking = Marking {
            switches,
            expansion: &mut self.expansion,
            compared: HashMap::new(),
        };
        marking
            .over(&value, other)
            .unwrap_or_else(|| Resolved::unknown(span).value)
    }

    /// Whether the capture has every switch that decided a value
    pub(super) fn keeps_switches_of(&self, value: &Node) -> bool {
        self.keeps(&value.switches_within())
    }

    pub(super) fn keeps(&self, switches: &Switches) -> bool {
        switches.iter().all(|switch| {
            let choice = self.choices.get(switch);
            choice.is_some_and(|c| self.scope.retains_loss(&Owner::Binding(c.span)))
        })
    }
}

/// Records switches on a value, visiting a list or call that is used in several places only once
struct Marking<'a> {
    switches: &'a Switches,
    expansion: &'a mut Expansion,
    compared: HashMap<(*const Node, Option<*const Node>), Value>,
}

impl Marking<'_> {
    fn over(&mut self, value: &Value, other: Option<&Value>) -> Option<Value> {
        if let Some(other) = other
            && (Rc::ptr_eq(value, other) || value.is_same_as(other))
        {
            return Some(value.clone());
        }
        let pair = (Rc::as_ptr(value), other.map(Rc::as_ptr));
        if let Some(found) = self.compared.get(&pair) {
            return Some(found.clone());
        }
        if !self.expansion.visit() {
            return None;
        }
        let marked = match &value.kind {
            Kind::Items(items) => {
                let others = other.and_then(|other| other.items());
                let mut marked = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    marked.push(self.over(item, others.and_then(|others| others.get(i)))?);
                }
                let is_aligned = others.is_some_and(|others| others.len() == items.len());
                self.arranged(value, Kind::Items(marked), other.filter(|_| is_aligned))
            }
            Kind::Record(fields) => {
                let others = match other.map(|other| &other.kind) {
                    Some(Kind::Record(others)) => Some(others),
                    _ => None,
                };
                let mut marked = BTreeMap::new();
                for (name, field) in fields {
                    let other = others.and_then(|others| others.get(name));
                    marked.insert(name.clone(), self.over(field, other)?);
                }
                self.arranged(
                    value,
                    Kind::Record(marked),
                    other.filter(|_| others.is_some()),
                )
            }
            Kind::Call(..) if value.holds_part && !value.is_part() => {
                let kept = other.map_or(Some(Calls::new()), |other| self.calls_in(other))?;
                let marked = self.group(value, &kept, &mut HashMap::new())?;
                match other {
                    // the parts of a design keep their own switches, its checks have to be all there
                    Some(other) if self.has_all_checks_of(value, other)? => {
                        let own = marked.with_kind(marked.kind.clone());
                        Rc::new(own.with_chosen_by(value.chosen_by.clone()))
                    }
                    _ => marked,
                }
            }
            _ => value.clone().with_switches(self.switches),
        };
        self.compared.insert(pair, marked.clone());
        Some(marked)
    }

    /// The items are compared one by one. What is left is where they are
    fn arranged(&self, value: &Node, kind: Kind, aligned: Option<&Value>) -> Value {
        let marked = Rc::new(value.with_kind(kind));
        if aligned.is_some_and(|other| other.chosen_by.is_subset(&value.chosen_by)) {
            marked
        } else {
            marked.with_switches(self.switches)
        }
    }

    /// The calls down to the parts in a value, but not what a part is made of
    fn calls_in(&mut self, value: &Value) -> Option<Calls> {
        let mut found = Calls::new();
        let mut seen = BTreeSet::new();
        let mut pending = vec![value];
        while let Some(value) = pending.pop() {
            if !value.holds_part || !seen.insert(Rc::as_ptr(value)) {
                continue;
            }
            if !self.expansion.visit() {
                return None;
            }
            if let Kind::Call(_, args) = &value.kind {
                found
                    .entry(value.site())
                    .or_default()
                    .insert(value.chosen_by.clone());
                if !value.is_part() {
                    pending.extend(args.iter().flatten().map(|arg| &arg.value));
                }
            } else {
                pending.extend(value.kind.members());
            }
        }
        Some(found)
    }

    fn has_all_checks_of(&mut self, design: &Value, other: &Value) -> Option<bool> {
        if design.call() != "design" || other.call() != "design" {
            return Some(false);
        }
        for i in [1, 2] {
            let Some(checks) = other.arg(i) else {
                continue;
            };
            let Some(checks) = checks.items() else {
                return Some(false);
            };
            let own = design.arg(i).and_then(Node::items).unwrap_or_default();
            let mut kept = Calls::new();
            for check in own {
                if !self.expansion.visit() {
                    return None;
                }
                kept.entry(check.site())
                    .or_default()
                    .insert(check.chosen_by.clone());
            }
            for check in checks {
                if !self.expansion.visit() {
                    return None;
                }
                let own = kept.get(&check.site());
                if !own.is_some_and(|sets| sets.iter().any(|own| check.chosen_by.is_subset(own))) {
                    return Some(false);
                }
            }
        }
        Some(true)
    }

    /// A call takes its parts as a group, so their order does not matter
    fn group(
        &mut self,
        value: &Value,
        kept: &Calls,
        marked: &mut HashMap<*const Node, Value>,
    ) -> Option<Value> {
        if !value.holds_part {
            return Some(value.clone());
        }
        if let Some(found) = marked.get(&Rc::as_ptr(value)) {
            return Some(found.clone());
        }
        if !self.expansion.visit() {
            return None;
        }
        let kind = match &value.kind {
            Kind::Call(name, args) if !value.is_part() => {
                let mut own = Vec::with_capacity(args.len());
                for arg in args {
                    own.push(match arg {
                        Some(arg) => Some(Resolved {
                            written: arg.written,
                            value: self.group(&arg.value, kept, marked)?,
                        }),
                        None => None,
                    });
                }
                Kind::Call(name, own)
            }
            Kind::Items(items) => Kind::Items(
                items
                    .iter()
                    .map(|item| self.group(item, kept, marked))
                    .collect::<Option<_>>()?,
            ),
            Kind::Record(fields) => Kind::Record(
                fields
                    .iter()
                    .map(|(name, field)| Some((name.clone(), self.group(field, kept, marked)?)))
                    .collect::<Option<_>>()?,
            ),
            other => other.clone(),
        };
        let is_kept = !matches!(kind, Kind::Call(..))
            || kept
                .get(&value.site())
                .is_some_and(|sets| sets.iter().any(|others| others.is_subset(&value.chosen_by)));
        let own = Rc::new(value.with_kind(kind));
        let own = if is_kept {
            own
        } else {
            own.with_switches(self.switches)
        };
        marked.insert(Rc::as_ptr(value), own.clone());
        Some(own)
    }
}
