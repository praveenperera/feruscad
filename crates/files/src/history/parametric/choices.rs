//! Authored choices stay separate from the active arithmetic graph.
use super::{BTreeMap, BTreeSet, Formula, FormulaError, Key, Parameters};
use crate::history::parametric::{ModelError, ParametricModel, formula_error};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Choice {
    variants: Vec<String>,
    selected: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Binding {
    pub(super) choice: Key,
    // A printer gap has one implicit arm for each fit class.
    arms: Option<Vec<(String, Formula)>>,
}

impl Choice {
    pub(super) fn index(&self) -> usize {
        self.variants
            .iter()
            .position(|v| v == &self.selected)
            .expect("validated selection")
    }
}

impl Binding {
    pub(super) fn renamed(&self, from: &Key, to: &Key) -> Self {
        let mut next = self.clone();
        if next.choice == *from {
            next.choice = to.clone();
        }
        for (_, f) in next.arms.iter_mut().flatten() {
            *f = f.renamed(from, to);
        }
        next
    }

    pub(super) fn lower(&self, p: &Parameters) -> Result<Formula, FormulaError> {
        let name = &self.choice;
        let choice = p
            .choices
            .get(name)
            .ok_or_else(|| FormulaError::Unknown { name: name.clone() })?;
        if let Some(arms) = &self.arms {
            let table: BTreeMap<_, _> = arms.iter().map(|(k, v)| (k, v)).collect();
            if arms.len() != choice.variants.len()
                || choice.variants.iter().any(|k| !table.contains_key(k))
            {
                return Err(FormulaError::Choice(
                    name.clone(),
                    "expected one formula per variant",
                ));
            }
            Ok(table[&choice.selected].clone())
        } else {
            let printer = p
                .printer
                .ok_or(FormulaError::Printer("gap requires calibration"))?;
            for fit in &choice.variants {
                Parameters::gap(&fit.to_ascii_lowercase())?;
            }
            Ok(Parameters::gap(&choice.selected.to_ascii_lowercase())?.equation(printer))
        }
    }
}

type Arms = [(String, Formula)];
type SavedRule = (Key, Key, Option<Vec<(String, Formula)>>);

impl Parameters {
    /// Declare a choice with unique, nonempty labels and an initial selection.
    pub fn with_choice(
        mut self,
        name: Key,
        variants: Vec<String>,
        selected: &str,
    ) -> Result<Self, FormulaError> {
        if self.choices.contains_key(&name) || self.values.contains_key(&name) {
            return Err(FormulaError::Twice { name });
        }
        let mut labels = BTreeSet::new();
        if variants
            .iter()
            .any(|v| v.trim().is_empty() || !labels.insert(v))
            || !variants.iter().any(|v| v == selected)
        {
            return Err(FormulaError::Choice(name, "invalid labels or selection"));
        }
        self.choices.insert(
            name,
            Choice {
                variants,
                selected: selected.into(),
            },
        );
        Ok(self)
    }

    /// Choice names, labels in declaration order, and current selections.
    pub fn choices(&self) -> impl Iterator<Item = (&Key, &[String], &str)> {
        self.choices
            .iter()
            .map(|(k, c)| (k, c.variants.as_slice(), c.selected.as_str()))
    }

    /// Current label of a choice.
    pub fn selected(&self, key: &Key) -> Option<&str> {
        self.choices.get(key).map(|c| c.selected.as_str())
    }

    /// Add a named equation selected by a complete table of formulas.
    pub fn with_lookup(
        self,
        name: Key,
        choice: Key,
        arms: Vec<(String, Formula)>,
    ) -> Result<Self, FormulaError> {
        self.derive(
            name,
            Binding {
                choice,
                arms: Some(arms),
            },
        )
    }

    /// Add the per-side printer gap selected by a choice of fit classes.
    pub fn with_fit_gap(self, name: Key, choice: Key) -> Result<Self, FormulaError> {
        self.derive(name, Binding { choice, arms: None })
    }

    fn derive(mut self, name: Key, binding: Binding) -> Result<Self, FormulaError> {
        let formula = binding.lower(&self)?;
        self.bindings.insert(name.clone(), binding);
        self.with_equations(vec![(name, formula)])
    }

    /// Append ordinary equations that may depend on earlier lookups or each other.
    pub fn with_equations(mut self, rows: Vec<(Key, Formula)>) -> Result<Self, FormulaError> {
        let mut formulas = std::mem::take(&mut self.formulas);
        // Project archives list printer definitions separately, after the
        // ordinary equations. Preserve that order as new rows are appended.
        let ordinary = formulas.len() - self.rules.len();
        formulas.splice(ordinary..ordinary, rows);
        self.resolved(formulas)
    }

    /// Choice behind a lowered equation and its arms, absent for a printer gap.
    pub fn choice_rule(&self, name: &Key) -> Option<(&Key, Option<&Arms>)> {
        self.bindings
            .get(name)
            .map(|b| (&b.choice, b.arms.as_deref()))
    }

    /// Recover authored rules from an archive, checking the supplied active equations.
    pub fn restore_choice_rules(mut self, rules: Vec<SavedRule>) -> Result<Self, FormulaError> {
        for (name, choice, arms) in rules {
            if self.rules.contains_key(&name)
                || self
                    .bindings
                    .insert(name.clone(), Binding { choice, arms })
                    .is_some()
            {
                return Err(FormulaError::Twice { name });
            }
        }
        self.validate_bindings()?;
        Ok(self)
    }

    pub(super) fn validate_bindings(&self) -> Result<(), FormulaError> {
        if self.bindings.is_empty() {
            return Ok(());
        }
        let formulas: BTreeMap<_, _> = self.formulas.iter().map(|(k, f)| (k, f)).collect();
        for (name, b) in &self.bindings {
            let dimension = self.value(name)?.dimension;
            let active = b.lower(self)?;
            if formulas.get(name).copied() != Some(&active) {
                return Err(FormulaError::Choice(
                    name.clone(),
                    "inconsistent active formula",
                ));
            }
            for (_, formula) in b.arms.iter().flatten() {
                self.as_kind(formula, dimension)?;
            }
        }
        Ok(())
    }
}

impl ParametricModel {
    /// Switch a choice, re-solve the equations, and invalidate previous verdicts.
    pub fn with_choice(&self, name: &Key, selected: &str) -> Result<Self, ModelError> {
        let mut own = self.own.clone();
        let p = &mut own.parameters;
        let choice = p
            .choices
            .get_mut(name)
            .filter(|c| c.variants.iter().any(|v| v == selected))
            .ok_or_else(|| {
                formula_error(
                    name.as_str(),
                    FormulaError::Choice(name.clone(), "unknown selection"),
                )
            })?;
        choice.selected = selected.into();
        own.parameters = p
            .resolved(p.formulas.clone())
            .map_err(|e| formula_error(name.as_str(), e))?;
        self.changed(own, &format!("{name} = {selected}"))
    }
}
