//! Reusable, scoped assembly definitions.

use super::super::{
    CardinalAxis, KeyError, ModelError, ModelParts, Parameters, ParametricModel, PlannedTransform,
    has_face, unique,
};
use super::{CouplingError, Formula, Key, PlannedCoupling, PlannedMate, Sized};
use feruscad_kernel::Placement;
use std::collections::{BTreeMap, BTreeSet};
use std::{fmt, str::FromStr};
use thiserror::Error;

/// Maximum number of nested definition instances along a path.
pub const MAX_SUBASSEMBLY_DEPTH: usize = 32;
/// Maximum total occurrences, local mates and couplings after expansion.
pub const MAX_EXPANDED_ITEMS: usize = 65_536;

/// A part or an instance of another definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OccurrenceTarget {
    /// A part held in its authored pose.
    Part(Key),
    /// A part free to move in a local mate solve.
    MovingPart(Key),
    /// A reusable assembly.
    Subassembly(Key),
}

impl OccurrenceTarget {
    pub(in super::super) fn part(&self) -> Option<&Key> {
        match self {
            Self::Part(key) | Self::MovingPart(key) => Some(key),
            Self::Subassembly(_) => None,
        }
    }
}

/// Nonempty path relative to an assembly scope.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OccurrencePath(Vec<Key>);

impl OccurrencePath {
    /// Reject an empty path.
    pub fn new(keys: Vec<Key>) -> Result<Self, SubassemblyError> {
        if keys.is_empty() {
            Err(SubassemblyError::EmptyPath)
        } else {
            Ok(Self(keys))
        }
    }
    /// From outermost to innermost occurrence.
    pub fn keys(&self) -> &[Key] {
        &self.0
    }
    pub(in super::super) fn child(prefix: &[Key], key: &Key) -> Self {
        Self(prefix.iter().chain([key]).cloned().collect())
    }
    pub(super) fn rename_root(&mut self, from: &Key, to: &Key) {
        if &self.0[0] == from {
            self.0[0] = to.clone();
        }
    }
    pub(super) fn prefixed(&self, prefix: &[Key]) -> Self {
        Self(prefix.iter().chain(&self.0).cloned().collect())
    }
}
impl FromStr for OccurrencePath {
    type Err = SubassemblyError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.is_empty() {
            return Err(SubassemblyError::EmptyPath);
        }
        Self::new(s.split('/').map(Key::from_str).collect::<Result<_, _>>()?)
    }
}
impl fmt::Display for OccurrencePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, key) in self.0.iter().enumerate() {
            if i != 0 {
                f.write_str("/")?;
            }
            write!(f, "{key}")?;
        }
        Ok(())
    }
}

/// A rigid local pose, evaluated before mates.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedPlacement {
    /// Constant placement.
    Static(Placement),
    /// Rotate about a local cardinal axis, then translate in parent coordinates.
    Driven {
        /// Signed lengths in mm.
        translation: [Formula; 3],
        /// Right-handed angle in degrees.
        rotation: Option<(CardinalAxis, Formula)>,
    },
}
impl PlannedPlacement {
    fn sizes(&self) -> Vec<Sized<'_>> {
        let Self::Driven {
            translation: [x, y, z],
            rotation,
        } = self
        else {
            return vec![];
        };
        let mut sizes = vec![
            Sized::length("tx", x),
            Sized::length("ty", y),
            Sized::length("tz", z),
        ];
        if let Some((_, angle)) = rotation {
            sizes.push(Sized::angle("angle", angle));
        }
        sizes
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let Self::Driven {
            translation,
            rotation,
        } = self
        else {
            return vec![];
        };
        translation
            .iter_mut()
            .chain(rotation.iter_mut().map(|(_, angle)| angle))
            .collect()
    }
    pub(in super::super) fn resolve(
        &self,
        p: &Parameters,
        name: &Key,
    ) -> Result<Placement, SubassemblyError> {
        match self {
            Self::Static(place) => Ok(*place),
            Self::Driven {
                translation,
                rotation,
            } => {
                let mut motions = Vec::new();
                if let Some((axis, angle)) = rotation {
                    motions.push(PlannedTransform::RotateAxis {
                        axis: *axis,
                        angle: angle.clone(),
                    });
                }
                motions.push(PlannedTransform::Translate(translation.clone()));
                PlannedTransform::Compose(motions)
                    .resolve(p)
                    .map_err(|error| match error {
                        super::super::frame::FrameError::Formula(e) => {
                            SubassemblyError::Placement(name.clone(), e)
                        }
                        super::super::frame::FrameError::Shape(e) => {
                            SubassemblyError::Reach(name.clone(), e)
                        }
                    })
            }
        }
    }
}

/// A named instance in a parent assembly.
#[derive(Clone, Debug, PartialEq)]
pub struct NestedOccurrence {
    /// Local name.
    pub name: Key,
    /// Definition to instantiate.
    pub target: OccurrenceTarget,
    /// Starting pose.
    pub place: PlannedPlacement,
}

/// A reusable assembly with its own local namespace.
#[derive(Clone, Debug, PartialEq)]
pub struct Subassembly {
    /// Definition name.
    pub name: Key,
    /// Immediate children.
    pub occurrences: Vec<NestedOccurrence>,
    /// Face constraints on immediate part children.
    pub mates: Vec<PlannedMate>,
    /// Relations on paths starting in this definition.
    pub couplings: Vec<PlannedCoupling>,
}

/// Additional root instances and mechanical relations alongside the flat model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssemblyPlan {
    /// Reusable definitions, including any unused ones.
    pub subassemblies: Vec<Subassembly>,
    /// Root instances.
    pub occurrences: Vec<NestedOccurrence>,
    /// Root relations.
    pub couplings: Vec<PlannedCoupling>,
}

/// An invalid assembly definition or instance.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum SubassemblyError {
    /// A placed check needs flat instances to address.
    #[error("{0} requires flat occurrences in a nested assembly")]
    NestedCheck(Key),
    /// No occurrence was supplied.
    #[error("empty occurrence path")]
    EmptyPath,
    /// A path component is not a key.
    #[error(transparent)]
    Key(#[from] KeyError),
    /// Cycle in reference order, including the repeated key.
    #[error("recursive subassembly {0:?}")]
    Cycle(Vec<Key>),
    /// The longest path exceeds the nesting limit.
    #[error("assembly exceeds {MAX_SUBASSEMBLY_DEPTH} levels")]
    Depth,
    /// Instantiating the tree would exceed the expansion limit.
    #[error("assembly exceeds {MAX_EXPANDED_ITEMS} expanded items")]
    TooManyInstances,
    /// Missing part or definition.
    #[error("unknown target {0:?}")]
    Unknown(OccurrenceTarget),
    /// A path leaves its scope or a face is not on a part.
    #[error("unknown occurrence path {0}")]
    Path(OccurrencePath),
    /// A driven transform cannot be represented.
    #[error("invalid placement of {0}: {1}")]
    Placement(Key, #[source] super::super::FormulaError),
    /// The resolved transform exceeds the kernel's reach.
    #[error("invalid placement of {0}: {1}")]
    Reach(Key, #[source] feruscad_kernel::ShapeError),
    /// Only parts participating in local mates can move.
    #[error("{0} must be held without a local mate")]
    Unmated(Key),
    /// A mechanical rule failed.
    #[error(transparent)]
    Coupling(#[from] CouplingError),
}

type Definitions<'a> = BTreeMap<&'a Key, &'a Subassembly>;

#[derive(Default, Clone, Copy)]
pub(in super::super) struct Expansion(usize);

impl Expansion {
    pub(in super::super) fn add(&mut self, count: usize) -> Result<(), SubassemblyError> {
        self.0 = self
            .0
            .checked_add(count)
            .filter(|&n| n <= MAX_EXPANDED_ITEMS)
            .ok_or(SubassemblyError::TooManyInstances)?;
        Ok(())
    }
}

fn postorder<'a>(defs: &Definitions<'a>) -> Result<Vec<&'a Subassembly>, SubassemblyError> {
    let mut order = Vec::new();
    let mut done = BTreeSet::new();
    let mut active = BTreeMap::new();
    let mut path = Vec::new();
    for &start in defs.values() {
        let mut pending = vec![(start, false)];
        while let Some((def, exiting)) = pending.pop() {
            if exiting {
                path.pop();
                active.remove(&def.name);
                done.insert(&def.name);
                order.push(def);
            } else if !done.contains(&def.name) {
                if let Some(start) = active.insert(&def.name, path.len()) {
                    let mut cycle = path[start..].to_vec();
                    cycle.push(def.name.clone());
                    return Err(SubassemblyError::Cycle(cycle));
                }
                path.push(def.name.clone());
                pending.push((def, true));
                for child in def.occurrences.iter().rev() {
                    if let OccurrenceTarget::Subassembly(key) = &child.target {
                        let next = defs
                            .get(key)
                            .ok_or_else(|| SubassemblyError::Unknown(child.target.clone()))?;
                        pending.push((*next, false));
                    }
                }
            }
        }
    }
    Ok(order)
}

fn expansion(
    children: &[NestedOccurrence],
    mates: usize,
    rules: usize,
    known: &BTreeMap<&Key, (usize, Expansion)>,
) -> Result<(usize, Expansion), SubassemblyError> {
    let mut items = Expansion::default();
    items.add(children.len())?;
    items.add(mates)?;
    items.add(rules)?;
    let mut depth = 0;
    for child in children {
        if let OccurrenceTarget::Subassembly(key) = &child.target {
            let &(levels, count) = known
                .get(key)
                .ok_or_else(|| SubassemblyError::Unknown(child.target.clone()))?;
            depth = depth.max(levels);
            items.add(count.0)?;
        }
    }
    Ok((depth, items))
}

impl AssemblyPlan {
    pub(in super::super) fn check(&self, own: &ModelParts) -> Result<(), ModelError> {
        if self == &Self::default() {
            return Ok(());
        }
        if own.occurrences.is_empty()
            && !self.occurrences.is_empty()
            && let Some(req) = own
                .requirements
                .iter()
                .find(|r| !r.check.placed().is_empty())
        {
            return Err(SubassemblyError::NestedCheck(req.name.clone()).into());
        }
        unique(
            own.parts
                .iter()
                .map(|p| &p.name)
                .chain(self.subassemblies.iter().map(|d| &d.name)),
        )?;
        let defs: Definitions<'_> = self.subassemblies.iter().map(|d| (&d.name, d)).collect();
        let mut known = BTreeMap::new();
        for def in postorder(&defs)? {
            let (depth, count) = expansion(
                &def.occurrences,
                def.mates.len(),
                def.couplings.len(),
                &known,
            )?;
            if depth >= MAX_SUBASSEMBLY_DEPTH {
                return Err(SubassemblyError::Depth.into());
            }
            known.insert(&def.name, (depth + 1, count));
        }
        let (_, mut total) = expansion(&self.occurrences, 0, self.couplings.len(), &known)?;
        let flat: BTreeSet<_> = if own.occurrences.is_empty() && self.occurrences.is_empty() {
            own.parts.iter().map(|p| &p.name).collect()
        } else {
            own.occurrences.iter().map(|o| &o.name).collect()
        };
        total.add(flat.len())?;
        unique(
            flat.iter()
                .copied()
                .chain(self.occurrences.iter().map(|o| &o.name)),
        )?;
        let scopes = std::iter::once((&self.occurrences, &self.couplings, None)).chain(
            self.subassemblies
                .iter()
                .map(|d| (&d.occurrences, &d.couplings, Some(d))),
        );
        for (children, rules, definition) in scopes {
            unique(children.iter().map(|o| &o.name))?;
            unique(rules.iter().map(|r| &r.name))?;
            for child in children {
                if let Some(part) = child.target.part()
                    && !own.parts.iter().any(|p| p.name == *part)
                {
                    return Err(SubassemblyError::Unknown(child.target.clone()).into());
                }
                if matches!(child.target, OccurrenceTarget::MovingPart(_))
                    && !definition.is_some_and(|d| {
                        d.mates
                            .iter()
                            .any(|m| m.moves.of == child.name || m.stays.of == child.name)
                    })
                {
                    return Err(SubassemblyError::Unmated(child.name.clone()).into());
                }
                own.check_sizes(child.name.as_str(), child.place.sizes())?;
                child.place.resolve(&own.parameters, &child.name)?;
            }
            for rule in rules {
                let paths = rule.paths();
                if (matches!(rule.rule, super::CouplingRule::RigidGroup { .. }) && paths.len() < 2)
                    || paths.iter().copied().collect::<BTreeSet<_>>().len() != paths.len()
                {
                    return Err(SubassemblyError::Coupling(CouplingError::Members(
                        rule.name.clone(),
                    ))
                    .into());
                }
                for path in paths {
                    if definition.is_none() && path.0.len() == 1 && flat.contains(&path.0[0]) {
                        continue;
                    }
                    let mut scope = children.as_slice();
                    for key in &path.0 {
                        let child = scope
                            .iter()
                            .find(|o| o.name == *key)
                            .ok_or_else(|| SubassemblyError::Path(path.clone()))?;
                        scope = match &child.target {
                            OccurrenceTarget::Part(_) | OccurrenceTarget::MovingPart(_) => &[],
                            OccurrenceTarget::Subassembly(k) => &defs[k].occurrences,
                        };
                    }
                }
                rule.evaluate(&own.parameters, &[])
                    .map_err(SubassemblyError::from)?;
            }
        }
        for def in &self.subassemblies {
            unique(def.mates.iter().map(|m| &m.name))?;
            for mate in &def.mates {
                for side in [&mate.stays, &mate.moves] {
                    let target = def
                        .occurrences
                        .iter()
                        .find(|o| o.name == side.of)
                        .and_then(|o| o.target.part());
                    let Some(part) = target else {
                        return Err(
                            SubassemblyError::Path(OccurrencePath::child(&[], &side.of)).into()
                        );
                    };
                    has_face(own.part(part, &mate.name)?, &side.face, &mate.name)?;
                }
                own.check_sizes(mate.name.as_str(), mate.sizes())?;
            }
        }
        Ok(())
    }

    pub(in super::super) fn formulas_mut(&mut self) -> impl Iterator<Item = &mut Formula> {
        let definitions = self.subassemblies.iter_mut().flat_map(|def| {
            def.occurrences
                .iter_mut()
                .flat_map(|o| o.place.formulas_mut())
                .chain(def.mates.iter_mut().filter_map(PlannedMate::formula_mut))
                .chain(
                    def.couplings
                        .iter_mut()
                        .flat_map(PlannedCoupling::formulas_mut),
                )
        });
        definitions
            .chain(
                self.occurrences
                    .iter_mut()
                    .flat_map(|o| o.place.formulas_mut()),
            )
            .chain(
                self.couplings
                    .iter_mut()
                    .flat_map(PlannedCoupling::formulas_mut),
            )
    }

    pub(in super::super) fn driven_by(
        &self,
        parameters: &BTreeSet<Key>,
        changed: impl Fn(&Key) -> bool,
    ) -> bool {
        let driven = |s: Sized<'_>| !s.formula.parameters().is_disjoint(parameters);
        let scope = |children: &[NestedOccurrence], rules: &[PlannedCoupling]| {
            children
                .iter()
                .filter_map(|child| child.target.part())
                .any(&changed)
                || children.iter().flat_map(|o| o.place.sizes()).any(driven)
                || rules.iter().flat_map(PlannedCoupling::sizes).any(driven)
        };
        scope(&self.occurrences, &self.couplings)
            || self.subassemblies.iter().any(|d| {
                scope(&d.occurrences, &d.couplings)
                    || d.mates.iter().flat_map(PlannedMate::sizes).any(driven)
            })
    }
}

impl ParametricModel {
    /// Replace the entire assembly extension atomically, allowing forward references.
    pub fn with_assembly(&self, plan: AssemblyPlan) -> Result<Self, ModelError> {
        plan.check(&self.own)?;
        let mut model = self.clone();
        if plan != model.assembly {
            model.assembly = plan;
            model.invalidate_verdicts("changed assembly");
        }
        Ok(model)
    }
    /// All reusable definitions.
    pub fn subassemblies(&self) -> &[Subassembly] {
        &self.assembly.subassemblies
    }
    /// Additional root occurrences.
    pub fn nested_occurrences(&self) -> &[NestedOccurrence] {
        &self.assembly.occurrences
    }
    /// Mechanical relations in the root scope.
    pub fn couplings(&self) -> &[PlannedCoupling] {
        &self.assembly.couplings
    }
    /// Complete assembly extension.
    pub fn assembly(&self) -> &AssemblyPlan {
        &self.assembly
    }
}
