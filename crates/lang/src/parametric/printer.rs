//! Keep calibration rules live across edits and part selection.
use super::{Formula, FormulaError, Key, Kind, Lower, Node, Parameters, Value, key};
use crate::host::Registry;
use feruscad::{Fault, FaultCode, Fit, Printer};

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
    all.function("nozzle", "Nozzle diameter.", ["printer"], |p: Printer| {
        p.nozzle()
    });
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

pub(super) enum Rule {
    Hole(Formula),
    Gap(&'static str),
}

impl Lower<'_> {
    pub(super) fn printer_rule(&mut self, node: &Node) -> Option<Value> {
        let (rule, equation) = match node.call() {
            "hole" | "hole_compensation" => {
                // A 2 mm reference stays positive throughout the IR's allowed
                // compensation range, including negative allowances.
                let nominal = if node.call() == "hole" {
                    node.arg(1)?.length()?
                } else {
                    Formula::mm(2.)
                };
                let allowance = self.printer.hole(feruscad::mm(0.)).in_mm();
                (
                    Rule::Hole(nominal.clone()),
                    nominal + Formula::mm(allowance),
                )
            }
            "gap" => {
                let arg = node.arg(1)?;
                let (name, fit) = fit_class(if let Kind::Text(text) = &arg.kind {
                    text
                } else {
                    arg.call()
                })?;
                (Rule::Gap(name), Formula::mm(self.printer.gap(fit).in_mm()))
            }
            _ => return None,
        };
        let mut n = self.rules.len();
        let k = loop {
            let k = key(&format!("printer_{}_{n}", node.call()));
            if self.parameter_names.insert(k.clone()) {
                break k;
            }
            n += 1;
        };
        // Participate in the same dependency walk as local equations, even
        // for a call nested in another expression or expanded helper.
        self.formulas.push((node.span, k.clone(), equation));
        self.rules.insert(k.clone(), rule);
        let value = Formula::of(&k);
        let value = if node.call() == "hole_compensation" {
            value - Formula::mm(2.)
        } else {
            value
        };
        Some(self.node(node.span, Kind::Scalar(value)))
    }

    pub(super) fn solve(&self, formulas: Vec<(Key, Formula)>) -> Result<Parameters, FormulaError> {
        let mut ordinary = vec![];
        let mut rules = vec![];
        for (key, formula) in formulas {
            match self.rules.get(&key) {
                Some(Rule::Hole(nominal)) => rules.push((key, Parameters::hole(nominal.clone()))),
                Some(Rule::Gap(name)) => rules.push((key, Parameters::gap(name)?)),
                None => ordinary.push((key, formula)),
            }
        }
        if rules.is_empty() {
            return Parameters::new(ordinary);
        }
        let p = self.printer;
        let printer = Parameters::calibration(
            p.nozzle().in_mm(),
            p.first_layer().in_mm(),
            p.hole(feruscad::mm(0.)).in_mm(),
            [Fit::Press, Fit::Snug, Fit::Sliding, Fit::Loose].map(|f| p.gap(f).in_mm()),
        )?;
        Parameters::for_printer(ordinary, printer, rules)
    }
}
