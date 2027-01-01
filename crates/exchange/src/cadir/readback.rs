//! What a written document gives back, compared with the model that it came from
//!
//! The comparison is about values, geometry, places, mates and order. Another spelling of the same
//! formula or sketch is no difference.
use super::{
    is_assembly,
    losses::{is_loss, omit},
    primitive::Primitive,
    same_geometry,
    size::Equations,
};
use crate::{Outcome, Transfer, brep::same_place};
use feruscad_files::parametric::{
    Formula, FormulaExpr, FormulaOp, Key, ParametricModel, PlannedMate, PlannedMateRule,
    PlannedPart, Rebuilt,
};
use feruscad_kernel::{Placement, Solid};
use std::sync::Arc;

const REASON: &str = "readback_difference";

/// Adds each difference that the ledger does not list
pub(super) fn compare(source: &Rebuilt, read: &Rebuilt, ledger: &mut Vec<Transfer>) {
    let mut found = Comparison {
        source,
        read,
        ledger,
    };
    found.parameters();
    found.parts();
    found.places();
    found.mates();
    if source.model().name() != read.model().name() {
        found.differs(source.model().name(), "name", "another model name");
    }
}

struct Comparison<'a> {
    source: &'a Rebuilt,
    read: &'a Rebuilt,
    ledger: &'a mut Vec<Transfer>,
}

impl Comparison<'_> {
    fn differs(&mut self, item: impl ToString, property: &'static str, what: &str) {
        self.ledger.push(omit(item, property, REASON).detail(what));
    }

    fn is_lost(&self, item: &str, property: &str) -> bool {
        (self.ledger.iter()).any(|t| t.item == item && t.property == property && is_loss(t))
    }

    fn parameters(&mut self) {
        let [source, read] = [self.source, self.read].map(|built| built.model().parameters());
        let expected: Vec<_> = (source.formulas().iter())
            .filter(|(name, _)| !self.is_lost(name.as_str(), "parameter"))
            .collect();
        if !(expected.iter().map(|(name, _)| name)).eq(read.formulas().iter().map(|(name, _)| name))
        {
            self.differs(
                self.source.model().name(),
                "parameters",
                "other parameters or order",
            );
        }
        for (name, formula) in expected {
            let found = read.formulas().iter().find(|(own, _)| own == name);
            let Some((_, found)) = found else { continue };
            if source.value(name).ok() != read.value(name).ok() {
                self.differs(name, "value", "another value");
            } else if !self.is_lost(name.as_str(), "expression")
                && !is_same_formula(formula.view(), found.view())
            {
                self.differs(name, "expression", "another equation");
            }
        }
    }

    fn parts(&mut self) {
        let [source, read] = [self.source, self.read].map(|built| built.model().parts());
        let names = |parts: &[PlannedPart]| -> Vec<Key> {
            parts.iter().map(|part| part.name.clone()).collect()
        };
        if names(source) != names(read) {
            self.differs(self.source.model().name(), "parts", "other parts or order");
        }
        for part in source {
            let Some(found) = read.iter().find(|own| own.name == part.name) else {
                continue;
            };
            let [bodies, others] =
                [(self.source, part), (self.read, found)].map(|(built, part)| {
                    let own = built.part(&part.name).into_iter();
                    own.flat_map(|own| own.bodies())
                        .map(|body| (body.name.clone(), Arc::clone(&body.solid)))
                        .collect::<Vec<_>>()
                });
            if !(bodies.iter().map(|(name, _)| name)).eq(others.iter().map(|(name, _)| name)) {
                self.differs(&part.name, "bodies", "other bodies or order");
            }
            let place = if !is_assembly(self.source.model()) {
                self.source
                    .place(&part.name)
                    .filter(|_| part.place.is_some())
            } else {
                None
            };
            for (name, solid) in bodies {
                let Some((_, other)) = others.iter().find(|(own, _)| *own == name) else {
                    continue;
                };
                self.geometry(part, &name, place, &solid, other);
                self.editability(part, found, &name);
            }
        }
    }

    /// A body that came back as another solid has no exact geometry, whatever its writer saw
    fn geometry(
        &mut self,
        part: &PlannedPart,
        body: &Key,
        place: Option<Placement>,
        source: &Solid,
        read: &Solid,
    ) {
        let item = format!("{}/{body}", part.name);
        if self.is_lost(&item, "geometry") {
            return;
        }
        let is_same = match place {
            None => same_geometry(source, read),
            Some(place) => {
                (source.moved(place.map())).is_ok_and(|source| same_geometry(&source, read))
            }
        };
        if is_same {
            return;
        }
        let record = (self.ledger.iter_mut()).find(|t| t.item == item && t.property == "geometry");
        match record {
            Some(record) => {
                record.outcome = Outcome::Approximated;
                record.reason = REASON;
            }
            None => self.differs(item, "geometry", "another solid"),
        }
    }

    fn editability(&mut self, source: &PlannedPart, read: &PlannedPart, body: &Key) {
        let [Some(own), Some(found)] = [source, read].map(|part| part.body(body)) else {
            return;
        };
        let item = format!("{}/{body}/{}", source.name, own.first.name);
        let is_written = (self.ledger.iter())
            .any(|t| t.item == item && t.property == "feature" && t.reason == super::EDITABLE);
        if !is_written {
            // the document has no place for the name of a solid without steps
            if own.first.name != found.first.name && !self.is_lost(&item, "feature") {
                self.differs(item, "feature", "another step name");
            }
            return;
        }
        let meaning = |built: &Rebuilt, body: &feruscad_files::parametric::PlannedBody| {
            let parameters = built.model().parameters();
            Primitive::of(&body.first.work, &Equations::new(parameters))
        };
        let is_same = own.first.name == found.first.name
            && found.then.is_empty()
            && meaning(self.source, own) == meaning(self.read, found);
        if !is_same {
            self.differs(item, "feature", "another step");
        }
    }

    fn places(&mut self) {
        let [source, read] = [self.source, self.read].map(|built| built.model());
        if !is_assembly(source) {
            if !read.occurrences().is_empty() {
                self.differs(source.name(), "occurrences", "other occurrences");
            }
            return;
        }
        let [Ok(placed), Ok(others)] =
            [self.source, self.read].map(|built| built.resolved_occurrences())
        else {
            return self.differs(source.name(), "occurrences", "no places");
        };
        if placed.len() != others.len() {
            self.differs(source.name(), "occurrences", "other occurrences");
        }
        for (own, other) in placed.iter().zip(others) {
            if own.part != other.part || !same_place(own.world, other.world) {
                self.differs(&own.path, "placement", "another part or place");
                continue;
            }
            // an occurrence of a nested assembly comes back on its own, which its loss says
            let [name] = own.path.keys() else { continue };
            let Some(flat) = source.occurrences().iter().find(|o| o.name == *name) else {
                continue;
            };
            let found = read.occurrences().iter().find(|o| o.name == *name);
            if other.path != own.path || found.is_none_or(|o| o.is_held != flat.is_held) {
                self.differs(&own.path, "occurrence", "another name or freedom");
            }
        }
    }

    fn mates(&mut self) {
        let [source, read] = [self.source, self.read].map(|built| built.model());
        let expected: Vec<_> = (source.mates().iter())
            .filter(|mate| !self.is_lost(mate.name.as_str(), "mate"))
            .collect();
        if !(expected.iter().map(|m| &m.name)).eq(read.mates().iter().map(|m| &m.name)) {
            self.differs(source.name(), "mates", "other mates or order");
        }
        for mate in expected {
            let found = read.mates().iter().find(|own| own.name == mate.name);
            if found.is_some_and(|found| !is_same_mate([source, read], mate, found)) {
                self.differs(&mate.name, "mate", "another mate");
            }
        }
    }
}

fn is_same_mate(models: [&ParametricModel; 2], a: &PlannedMate, b: &PlannedMate) -> bool {
    let is_same_size = |a: &Formula, b: &Formula| {
        let [a, b] = [(models[0], a), (models[1], b)]
            .map(|(model, own)| Equations::new(model.parameters()).size(own));
        a.is_some() && a == b
    };
    a.stays == b.stays
        && a.moves == b.moves
        && match (&a.rule, &b.rule) {
            (PlannedMateRule::Coincident, PlannedMateRule::Coincident)
            | (PlannedMateRule::Concentric, PlannedMateRule::Concentric) => true,
            (PlannedMateRule::Distance(a), PlannedMateRule::Distance(b))
            | (PlannedMateRule::Angle(a), PlannedMateRule::Angle(b)) => is_same_size(a, b),
            _ => false,
        }
}

/// Whether two formulas do the same steps, where a negated or scaled constant is a constant
fn is_same_formula(a: &FormulaExpr, b: &FormulaExpr) -> bool {
    use FormulaExpr as E;
    if let (Some(a), Some(b)) = (constant(a), constant(b)) {
        return a == b;
    }
    match (a, b) {
        (E::Parameter(a), E::Parameter(b)) => a == b,
        (E::Negative(a), E::Negative(b))
        | (E::Absolute(a), E::Absolute(b))
        | (E::Squared(a), E::Squared(b))
        | (E::Sin(a), E::Sin(b))
        | (E::Cos(a), E::Cos(b))
        | (E::Tan(a), E::Tan(b))
        | (E::PositiveLength(a), E::PositiveLength(b))
        | (E::Sqrt(a), E::Sqrt(b))
        | (E::Floor(a), E::Floor(b)) => is_same_formula(a, b),
        (E::Both(a, op, b), E::Both(c, other, d)) => {
            op == other && is_same_formula(a, c) && is_same_formula(b, d)
        }
        _ => false,
    }
}

/// The value and the units of a formula that is one number
fn constant(of: &FormulaExpr) -> Option<(f64, [i8; 5])> {
    match of {
        FormulaExpr::Value(own) => Some((own.value, own.dimension.exponents())),
        FormulaExpr::Negative(own) => {
            let (value, units) = constant(own)?;
            Some((-value, units))
        }
        FormulaExpr::Both(a, FormulaOp::Times, b) => {
            let ((a, units), (b, others)) = (constant(a)?, constant(b)?);
            Some((a * b, std::array::from_fn(|i| units[i] + others[i])))
        }
        _ => None,
    }
}
