//! Keep calibration rules live across edits and part selection.
use super::{Formula, FormulaError, Key, Kind, Lower, Node, Parameters, Value};
use crate::host::Registry;
use feruscad::{Fault, FaultCode, Fit, Printer};
use feruscad_files::parametric::PrinterDerived;

pub(super) fn register(all: &mut Registry) {
    all.function(
        "gap",
        "Clearance for a named fit.",
        ["printer", "fit"],
        |printer: Printer, fit: String| {
            let (_, class) = fit_class(&fit)
                .ok_or_else(|| Fault::new(FaultCode::BadCount, "gap", "unknown fit"))?;
            Ok(printer.gap(class))
        },
    );
    all.function(
        "hole_compensation",
        "Upright hole diameter allowance.",
        ["printer"],
        |p: Printer| p.hole(feruscad::mm(0.)),
    );
    all.function(
        "layer_height",
        "First layer thickness.",
        ["printer"],
        |p: Printer| p.first_layer(),
    );
}

fn fit_class(name: &str) -> Option<(&'static str, Fit)> {
    Some(match name {
        "press" | "Press" => ("press", Fit::Press),
        "snug" | "Snug" => ("snug", Fit::Snug),
        "sliding" | "Sliding" => ("sliding", Fit::Sliding),
        "loose" | "Loose" => ("loose", Fit::Loose),
        _ => return None,
    })
}

#[derive(Clone)]
pub(super) enum Rule {
    Hole(Formula),
    Drawn(feruscad_files::parametric::DrawnRule),
    Gap(&'static str),
    FitGap(Key),
    Lookup(Key, Vec<(String, Formula)>),
    FirstLayer,
    Nozzle,
    BedRoom,
}

impl Lower<'_> {
    pub(super) fn printer_rule(&mut self, node: &Node) -> Option<Value> {
        let rule = match node.call() {
            "hole" | "hole_compensation" => {
                // A 2 mm reference stays positive throughout the IR's allowed
                // compensation range, including negative allowances.
                let nominal = if node.call() == "hole" {
                    node.arg(1)?.length()?
                } else {
                    Formula::mm(2.)
                };
                // the holes are known before the drawings
                if self.follows_drawing(&nominal) {
                    return None;
                }
                Rule::Hole(nominal)
            }
            "gap" => {
                let k = self.gap_key(node.arg(1)?)?;
                return Some(self.node(node.span, Kind::Scalar(Formula::of(&k))));
            }
            "first_layer" | "layer_height" => Rule::FirstLayer,
            "nozzle" => Rule::Nozzle,
            _ => return None,
        };
        let k = self.derived(node.span, &format!("printer_{}", node.call()), rule);
        let value = Formula::of(&k);
        let value = if node.call() == "hole_compensation" {
            value - Formula::mm(2.)
        } else {
            value
        };
        Some(self.node(node.span, Kind::Scalar(value)))
    }

    pub(super) fn gap_key(&mut self, arg: &Node) -> Option<Key> {
        let rule = match &arg.kind {
            Kind::Choice(k) => {
                let choice = self.choices.get(k)?;
                if !choice.fit {
                    return None;
                }
                fit_class(&choice.selected)?;
                Rule::FitGap(k.clone())
            }
            _ => {
                let (name, _) = fit_class(if let Kind::Text(text) = &arg.kind {
                    text
                } else {
                    arg.call()
                })?;
                Rule::Gap(name)
            }
        };
        Some(self.derived(arg.span, "printer_gap", rule))
    }

    /// The equation of a rule for the current printer and selections
    pub(super) fn equation(&self, rule: &Rule) -> Formula {
        let gap = |label: &str| {
            let (_, fit) = fit_class(label).expect("a rule has a known fit");
            Formula::mm(self.printer.gap(fit).in_mm())
        };
        match rule {
            Rule::Hole(nominal) => {
                nominal.clone() + Formula::mm(self.printer.hole(feruscad::mm(0.)).in_mm())
            }
            Rule::Gap(name) => gap(name),
            Rule::FirstLayer => Formula::mm(self.printer.first_layer().in_mm()),
            Rule::Nozzle => Formula::mm(self.printer.nozzle().in_mm()),
            Rule::BedRoom => Formula::mm(self.bed_room()),
            Rule::FitGap(choice) => gap(&self.choices[choice].selected),
            Rule::Lookup(choice, arms) => {
                let selected = &self.choices[choice].selected;
                let mut active = arms.iter().filter(|(label, _)| label == selected);
                let (_, formula) = active.next().expect("a table has every label");
                formula.clone()
            }
            Rule::Drawn(rule) => super::text_inputs::placeholder(rule),
        }
    }

    pub(super) fn solve(&self, formulas: Vec<(Key, Formula)>) -> Result<Parameters, FormulaError> {
        let (formulas, waiting) = self.split_drawn(formulas);
        let mut rows = vec![];
        let mut rules = vec![];
        let waiting_choices = self.waiting_choices(&waiting);
        let mut needed: std::collections::BTreeSet<_> = waiting_choices.iter().collect();
        let mut calibrated = false;
        let mut hole = false;
        let mut room = None;
        for (key, formula) in formulas {
            match self.rules.get(&key) {
                Some(Rule::Hole(nominal)) => {
                    hole = true;
                    rules.push((key, Parameters::hole(nominal.clone())));
                }
                Some(Rule::Gap(name)) => rules.push((key, Parameters::gap(name)?)),
                Some(Rule::FirstLayer) => rules.push((key, PrinterDerived::FirstLayer)),
                Some(Rule::Nozzle) => rules.push((key, PrinterDerived::Nozzle)),
                Some(Rule::BedRoom) => {
                    room = Some(self.bed_room());
                    rules.push((key, PrinterDerived::BedRoom));
                }
                rule => {
                    if let Some(Rule::Lookup(choice, _) | Rule::FitGap(choice)) = rule {
                        needed.insert(choice);
                        calibrated |= matches!(rule, Some(Rule::FitGap(_)));
                    }
                    rows.push((key, formula));
                }
            }
        }
        let mut parameters = if rules.is_empty() && !calibrated {
            Parameters::default()
        } else {
            let p = self.printer;
            let mut printer = Parameters::calibration(
                p.nozzle().in_mm(),
                p.first_layer().in_mm(),
                p.hole(feruscad::mm(0.)).in_mm(),
                [Fit::Press, Fit::Snug, Fit::Sliding, Fit::Loose].map(|f| p.gap(f).in_mm()),
            )?;
            if let Some(room) = room {
                printer = printer.with_bed_room(room)?;
            }

            // Hole diameters can themselves depend on choice tables. Solve that
            // graph together, then verify and restore its active bindings.
            Parameters::for_printer(if hole { rows.clone() } else { vec![] }, printer, rules)?
        };
        for (k, c) in &self.choices {
            let owner = super::Owner::Binding(c.span);
            if needed.contains(k)
                || self.scope.includes(&owner)
                || (c.pinned && self.scope.retains_loss(&owner))
            {
                parameters = parameters.with_choice(k.clone(), c.domain(), &c.selected)?;
            }
        }
        let mut ordinary = vec![];
        let mut bindings = vec![];
        for (key, formula) in rows {
            let (choice, arms) = match self.rules.get(&key) {
                Some(Rule::Lookup(choice, arms)) => (choice.clone(), Some(arms.clone())),
                Some(Rule::FitGap(choice)) => (choice.clone(), None),
                _ => {
                    ordinary.push((key, formula));
                    continue;
                }
            };
            if hole {
                bindings.push((key, choice, arms));
                continue;
            }
            if !ordinary.is_empty() {
                parameters = parameters.with_equations(std::mem::take(&mut ordinary))?;
            }
            parameters = match arms {
                Some(arms) => parameters.with_lookup(key, choice, arms)?,
                None => parameters.with_fit_gap(key, choice)?,
            };
        }
        let parameters = if hole {
            parameters.restore_choice_rules(bindings)?
        } else {
            parameters.with_equations(ordinary)?
        };
        self.with_drawn(parameters, waiting)
    }
}
