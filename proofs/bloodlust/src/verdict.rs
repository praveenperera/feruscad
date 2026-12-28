//! Compares what the checker found with what is expected

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display, Formatter};

use thiserror::Error;

use crate::contract::{Contract, Service};
use crate::expected::{Expected, Fault, Outcome, Unit};
use crate::report::{Requests, Root, UnknownReason};

struct List<'a, T>(&'a BTreeSet<T>);

impl<T: Display> Display for List<'_, T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        for (i, one) in self.0.iter().enumerate() {
            let comma = if i > 0 { ", " } else { "" };
            write!(f, "{comma}{one}")?;
        }
        Ok(())
    }
}

/// A difference between a judgement and what is expected
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Problem {
    /// Nobody judged the function
    #[error("has not been judged")]
    Missing,
    /// Nobody knows this function
    #[error("has a contract that nobody expects")]
    Unexpected,
    /// The contract in the source is another one
    #[error("has the contract {0:?}")]
    OtherContract(Box<Contract>),
    /// A planted fault passed, so a pass of this checker means nothing
    #[error("passes, but has to fail with {}", List(.0))]
    FalsePass(BTreeSet<Fault>),
    /// A planted fault was found for another reason
    #[error("fails with {}, but has to fail with {}", List(found), List(expected))]
    OtherFaults {
        /// What has to be found
        expected: BTreeSet<Fault>,
        /// What was found
        found: BTreeSet<Fault>,
    },
    /// It does not keep its contract, or a clean control is called broken
    #[error("fails with {}", List(.0))]
    Fails(BTreeSet<Fault>),
    /// It uses services
    #[error("can use {}", List(.0))]
    Uses(BTreeSet<Service>),
    /// The checker could not follow it
    #[error("cannot be followed because of {}", List(.0))]
    Open(BTreeSet<UnknownReason>),
    /// A generic function leaves a part to its caller
    #[error("leaves {0} operations to its caller")]
    LeftToCaller(usize),
    /// It can ask for memory
    #[error("can ask for memory: {0:?}")]
    Allocates(Requests),
}

fn problems_of(expected: &Expected, root: &Root) -> Vec<Problem> {
    let mut problems = Vec::new();
    if root.contract != expected.contract {
        problems.push(Problem::OtherContract(Box::new(root.contract.clone())));
    }
    let found = &root.faults;
    let clean = match &expected.outcome {
        Outcome::Faults(faults) => {
            if found.is_empty() {
                problems.push(Problem::FalsePass(faults.clone()));
            } else if found != faults {
                problems.push(Problem::OtherFaults {
                    expected: faults.clone(),
                    found: found.clone(),
                });
            }
            return problems;
        }
        clean => clean,
    };
    if !found.is_empty() {
        problems.push(Problem::Fails(found.clone()));
    }
    if !root.effects.is_empty() {
        problems.push(Problem::Uses(root.effects.clone()));
    }
    if !root.unknowns.is_empty() {
        problems.push(Problem::Open(root.unknowns.clone()));
    }
    if root.left_to_caller > 0 {
        problems.push(Problem::LeftToCaller(root.left_to_caller));
    }
    let is_zero = root.requests == Requests::AtMost(0) && !root.may_allocate;
    if *clean == Outcome::NoHeap && !is_zero {
        problems.push(Problem::Allocates(root.requests));
    }
    problems
}

fn compare<T>(
    unit: &Unit,
    found: &BTreeMap<String, T>,
    problems_of: impl Fn(&Expected, &T) -> Vec<Problem>,
) -> Vec<(String, Problem)> {
    let mut all = Vec::new();
    for (&path, expected) in &unit.roots {
        let problems = match found.get(path) {
            Some(root) => problems_of(expected, root),
            None => vec![Problem::Missing],
        };
        all.extend(problems.into_iter().map(|p| (path.to_owned(), p)));
    }
    let strange = found
        .keys()
        .filter(|path| !unit.roots.contains_key(path.as_str()));
    all.extend(strange.map(|path| (path.clone(), Problem::Unexpected)));
    all
}

/// Every way in which the contracts in the source are not those of `unit`
pub fn of_inventory(unit: &Unit, found: &BTreeMap<String, Contract>) -> Vec<(String, Problem)> {
    compare(unit, found, |expected, contract| {
        if *contract == expected.contract {
            Vec::new()
        } else {
            vec![Problem::OtherContract(Box::new(contract.clone()))]
        }
    })
}

/// Every way in which a judgement is not the one that `unit` expects
pub fn of_judgement(unit: &Unit, found: &BTreeMap<String, Root>) -> Vec<(String, Problem)> {
    compare(unit, found, problems_of)
}
