//! Which assembly relationships stay live in a native document, and which are only a fixed place
//!
//! The SOLIDWORKS and Inventor assembly writers share these types. A mate is either functioning or
//! unsupported, and an occurrence is either driven by functioning mates or fixed, so a saved
//! transform never counts as a working relationship

use super::{
    Anchor, AssemblyReport, NativeJoint, RelationshipLoss, RelationshipLosses, RelationshipSource,
};
use crate::{Origin, Outcome, Transfer};
use feruscad_files::parametric::{
    Formula, Key, OccurrenceFace, PlannedMate, PlannedMateRule, Rebuilt,
};
use feruscad_kernel::{
    Affine, Axis, Direction, MateGeometry, Placement, Plane, Solid, Surface, V3, v3,
};
use std::collections::BTreeSet;
use std::{fmt, sync::Arc};
use thiserror::Error;

/// How far saved geometry may be from its rule, in mm and in degrees
const SLACK: f64 = 1e-5;

/// Whether two faces or axes point the same way
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sense {
    /// The same way
    Aligned,
    /// Opposite ways
    Opposed,
}

impl Sense {
    pub(crate) fn of(a: V3, b: V3) -> Self {
        if a.dot(b) < 0. {
            Self::Opposed
        } else {
            Self::Aligned
        }
    }
}

/// A mate written as a native record on two named faces
#[derive(Clone, Debug, PartialEq)]
pub struct NativeMate {
    /// The mate in the model
    pub mate: Key,
    /// The name of the native record
    pub native_name: String,
    /// The face that stays
    pub stays: OccurrenceFace,
    /// The face that moves to it
    pub moves: OccurrenceFace,
    /// The direction in which the native record pairs them
    pub sense: Sense,
}

/// What an edit of the native document can reach through the value of a mate
#[derive(Clone, Debug, PartialEq)]
pub enum ValueLink {
    /// A number that belongs to this mate alone
    Constant,
    /// A native equation that reads assembly parameters
    Formula {
        /// Whether the equation lacks a verified dimension handle
        unverified: bool,
        /// The native right side
        expression: String,
        /// The model parameters it reads directly
        parameters: BTreeSet<Key>,
    },
}

/// The value of a distance or an angle and what drives it
#[derive(Clone, Debug, PartialEq)]
pub struct DrivenValue {
    /// In mm or in degrees
    pub value: f64,
    /// Where it comes from in the native document
    pub link: ValueLink,
}

/// An occurrence whose place follows from functioning mates
#[derive(Clone, Debug, PartialEq)]
pub struct DrivenPlacement {
    /// The occurrence
    pub occurrence: Key,
    /// The native name of its component
    pub component: String,
    /// Where the mates put it
    pub place: Placement,
    /// The functioning mates on it
    pub by: Vec<Key>,
    /// The mates on it that the native document lost. Its saved place still satisfies them, but
    /// nothing holds it there
    pub lost: Vec<Key>,
    /// In how many ways it can still move, known only if the document kept every mate
    pub freedom: Option<usize>,
}

/// A relationship that the native document holds as a live record
#[derive(Clone, Debug, PartialEq)]
pub enum FunctioningRelationship {
    /// Flat faces in one plane
    Coincident(NativeMate),
    /// Round faces on one axis
    Concentric(NativeMate),
    /// Flat faces with a gap
    Distance(NativeMate, DrivenValue),
    /// Flat faces at an angle
    Angle(NativeMate, DrivenValue),
    /// A place that follows from such mates
    DrivenPlacement(DrivenPlacement),
}

impl FunctioningRelationship {
    /// The native record, which a placement doesn't have
    pub fn mate(&self) -> Option<&NativeMate> {
        match self {
            Self::Coincident(mate)
            | Self::Concentric(mate)
            | Self::Distance(mate, _)
            | Self::Angle(mate, _) => Some(mate),
            Self::DrivenPlacement(_) => None,
        }
    }

    /// The value of a distance or an angle
    pub fn value(&self) -> Option<&DrivenValue> {
        match self {
            Self::Distance(_, value) | Self::Angle(_, value) => Some(value),
            _ => None,
        }
    }
}

/// Why no live mate places an occurrence
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixedReason {
    /// The solver holds it still
    Held,
    /// No mate names it
    NoRelationship,
    /// The document couldn't keep any of its mates
    LostRelationships(Vec<Key>),
}

/// An occurrence with a saved transform and no live mate that places it
#[derive(Clone, Debug, PartialEq)]
pub struct FixedPlacement {
    /// The occurrence
    pub occurrence: Key,
    /// The native name of its component
    pub component: String,
    /// Its saved place
    pub place: Placement,
    /// Why
    pub reason: FixedReason,
    /// What holds it there
    pub anchor: Anchor,
}

/// The property that keeps a mate out of the native document
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsupportedReason {
    /// The faces are no pair that the target's record can hold
    Geometry,
    /// The value is outside the range with a known native form
    Value,
    /// The target has no equation for the formula
    Formula,
    /// The native part has no single persistent name for a face
    Face,
    /// No surviving path to a stationary occurrence
    Unanchored,
    /// No native hold flag
    Held,
    /// The component transform has no native placement expression
    Placement,
}

impl UnsupportedReason {
    fn code(self) -> &'static str {
        match self {
            Self::Geometry => "mate_geometry",
            Self::Value => "mate_value",
            Self::Formula => "mate_formula",
            Self::Face => "mate_face_name",
            Self::Unanchored => "unanchored_mate",
            Self::Held => "hold_unsupported",
            Self::Placement => "placement_formula",
        }
    }
}

/// A mate, hold or placement expression that the native document lacks
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsupportedRelationship {
    /// The original relationship
    pub source: RelationshipSource,
    /// The property that keeps it out
    pub reason: UnsupportedReason,
    /// What was found
    pub detail: String,
}

/// Reject device names even on hosts that can create these files.
pub(crate) fn check_part_name(name: &Key) -> eyre::Result<()> {
    let stem = name.as_str().to_ascii_uppercase();
    eyre::ensure!(
        !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !matches!(
                stem.as_bytes(),
                [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
            ),
        "rename part {name}, a reserved Windows device name"
    );
    Ok(())
}

/// A disconnected group has no reference for its saved position.
pub(crate) fn retain_anchored<T>(
    rebuilt: &Rebuilt,
    mates: &mut Vec<T>,
    planned: impl Fn(&T) -> &PlannedMate,
    refused: &mut Vec<UnsupportedRelationship>,
) {
    let reached = rebuilt.reached_from_holds(mates.iter().map(|m| &planned(m).name));
    mates.retain(|item| {
        let mate = planned(item);
        if reached.contains(&mate.stays.of) {
            return true;
        }
        refused.push(refuse(
            mate,
            UnsupportedReason::Unanchored,
            "no surviving mate path to a stationary occurrence",
        ));
        false
    });
}

/// Both commercial writers store a transform without a placement equation.
pub(crate) fn placement_losses(rebuilt: &Rebuilt) -> Vec<UnsupportedRelationship> {
    rebuilt
        .placed()
        .iter()
        .filter(|p| rebuilt.model().parts()[p.part].has_driven_placement())
        .map(|p| UnsupportedRelationship {
            source: RelationshipSource::Placement(p.name.clone()),
            reason: UnsupportedReason::Placement,
            detail: "the saved component transform loses its placement formula".into(),
        })
        .collect()
}

impl fmt::Display for UnsupportedRelationship {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.source, self.detail)
    }
}

/// Every mate and occurrence of an assembly, each in one group
#[derive(Clone, Debug, PartialEq)]
pub struct RelationshipAccount {
    functioning: Vec<FunctioningRelationship>,
    fixed: Vec<FixedPlacement>,
    unsupported: Vec<UnsupportedRelationship>,
}

/// The faces of a mate in the coordinates of their parts, the one that stays first
#[derive(Clone, Copy, Debug)]
pub(crate) enum Pair {
    Coincident([Plane; 2]),
    Concentric([Axis; 2]),
    Distance([Plane; 2], f64),
    Angle([Plane; 2], f64),
}

/// A mate whose faces have the geometry of its rule
#[derive(Clone, Debug)]
pub(crate) struct Candidate<'a> {
    pub planned: &'a PlannedMate,
    /// The occurrences, by their place in [`Rebuilt::placed`]
    pub components: [usize; 2],
    pub pair: Pair,
    pub sense: Sense,
}

impl Candidate<'_> {
    pub fn unsupported(
        &self,
        reason: UnsupportedReason,
        detail: impl fmt::Display,
    ) -> UnsupportedRelationship {
        refuse(self.planned, reason, detail)
    }

    /// The formula of a distance or an angle
    pub fn formula(&self) -> Option<&Formula> {
        match &self.planned.rule {
            PlannedMateRule::Distance(formula) | PlannedMateRule::Angle(formula) => Some(formula),
            PlannedMateRule::Coincident | PlannedMateRule::Concentric => None,
        }
    }

    /// The account entry for a native record with this name, and with the native right side of its value
    pub fn functioning(
        &self,
        native_name: String,
        expression: Option<String>,
        unverified: bool,
    ) -> FunctioningRelationship {
        let mate = NativeMate {
            mate: self.planned.name.clone(),
            native_name,
            stays: self.planned.stays.clone(),
            moves: self.planned.moves.clone(),
            sense: self.sense,
        };
        let driven = |value| DrivenValue {
            value,
            link: match (expression, self.formula()) {
                (Some(expression), Some(formula)) if !formula.is_fixed() => ValueLink::Formula {
                    expression,
                    unverified,
                    parameters: formula.parameters(),
                },
                _ => ValueLink::Constant,
            },
        };
        match self.pair {
            Pair::Coincident(_) => FunctioningRelationship::Coincident(mate),
            Pair::Concentric(_) => FunctioningRelationship::Concentric(mate),
            Pair::Distance(_, value) => FunctioningRelationship::Distance(mate, driven(value)),
            Pair::Angle(_, value) => FunctioningRelationship::Angle(mate, driven(value)),
        }
    }
}

fn refuse(
    mate: &PlannedMate,
    reason: UnsupportedReason,
    detail: impl fmt::Display,
) -> UnsupportedRelationship {
    UnsupportedRelationship {
        source: RelationshipSource::Mate(mate.name.clone()),
        reason,
        detail: detail.to_string(),
    }
}

/// Looks up the faces of every mate on the rebuilt parts
pub(crate) fn candidates(rebuilt: &Rebuilt) -> Vec<Result<Candidate<'_>, UnsupportedRelationship>> {
    let mates = rebuilt.model().mates().iter();
    mates.map(|mate| candidate(rebuilt, mate)).collect()
}

fn candidate<'a>(
    rebuilt: &Rebuilt,
    mate: &'a PlannedMate,
) -> Result<Candidate<'a>, UnsupportedRelationship> {
    use UnsupportedReason::{Geometry, Value};
    let side = |side: &OccurrenceFace| -> Result<(usize, MateGeometry), UnsupportedRelationship> {
        let lost = |why: &dyn fmt::Display| refuse(mate, Geometry, format!("{}: {why}", side.of));
        let at = rebuilt.placed().iter().position(|own| own.name == side.of);
        let at = at.ok_or_else(|| lost(&"no such occurrence"))?;
        let part = &rebuilt.parts()[rebuilt.placed()[at].part];
        let body = part
            .single_body()
            .ok_or_else(|| lost(&"a part with several bodies"))?;
        let faces = body
            .solid
            .choose_named(&side.face)
            .map_err(|why| lost(&why))?;
        let geometry = body.solid.mate_faces(&faces).map_err(|why| lost(&why))?;
        Ok((at, geometry))
    };
    let ((a, stays), (b, moves)) = (side(&mate.stays)?, side(&mate.moves)?);
    let value = |formula: &Formula| {
        let found = rebuilt.model().parameters().value_of(formula);
        let found = found.map_err(|why| refuse(mate, UnsupportedReason::Formula, why))?;
        Ok(found.value)
    };
    let pair = match (&mate.rule, stays, moves) {
        (PlannedMateRule::Coincident, MateGeometry::Flat(a), MateGeometry::Flat(b)) => {
            Pair::Coincident([a, b])
        }
        (PlannedMateRule::Concentric, MateGeometry::Line(a), MateGeometry::Line(b)) => {
            Pair::Concentric([a, b])
        }
        (PlannedMateRule::Distance(gap), MateGeometry::Flat(a), MateGeometry::Flat(b)) => {
            Pair::Distance([a, b], value(gap)?)
        }
        (PlannedMateRule::Angle(turn), MateGeometry::Flat(a), MateGeometry::Flat(b)) => {
            let turn = value(turn)?;
            if !(0. ..=180.).contains(&turn) {
                let detail = format!("an angle of {turn} degrees is outside 0 to 180");
                return Err(refuse(mate, Value, detail));
            }
            Pair::Angle([a, b], turn)
        }
        _ => {
            let detail = "the rule needs two flat faces, or two round faces for a concentric mate";
            return Err(refuse(mate, Geometry, detail));
        }
    };
    let world = |at: usize, direction: Direction| {
        let place = rebuilt.placed()[at].place;
        place.direction(direction).vector()
    };
    let sense = match pair {
        Pair::Coincident([p, q]) | Pair::Distance([p, q], _) => {
            Sense::of(world(a, p.normal()), world(b, q.normal()))
        }
        Pair::Concentric([p, q]) => Sense::of(world(a, p.direction), world(b, q.direction)),
        // the value itself says how far apart the normals are
        Pair::Angle(..) => Sense::Aligned,
    };
    Ok(Candidate {
        planned: mate,
        components: [a, b],
        pair,
        sense,
    })
}

impl RelationshipAccount {
    /// Sorts what a writer did with each mate, and derives every occurrence from that
    ///
    /// `components` has the native names in the order of [`Rebuilt::placed`]. `held` says how the
    /// target keeps an occurrence that no mate places
    pub(crate) fn new(
        rebuilt: &Rebuilt,
        components: &[String],
        mates: impl IntoIterator<Item = Result<FunctioningRelationship, UnsupportedRelationship>>,
        held: Anchor,
    ) -> Self {
        let mut functioning = Vec::new();
        let mut unsupported = Vec::new();
        for mate in mates {
            match mate {
                Ok(mate) => functioning.push(mate),
                Err(mate) => unsupported.push(mate),
            }
        }
        let model = rebuilt.model();
        let lost: BTreeSet<_> = unsupported
            .iter()
            .filter_map(|own| match &own.source {
                RelationshipSource::Mate(name) => Some(name.clone()),
                _ => None,
            })
            .collect();
        let stationary = model.stationary();
        let mut fixed = Vec::new();
        let mut driven = Vec::new();
        for (placed, component) in rebuilt.placed().iter().zip(components) {
            let name = &placed.name;
            let (gone, by): (Vec<Key>, Vec<Key>) = model
                .mates()
                .iter()
                .filter(|mate| mate.stays.of == *name || mate.moves.of == *name)
                .map(|mate| mate.name.clone())
                .partition(|mate| lost.contains(mate));
            let is_held = stationary.contains(name);
            let reason = match (is_held, by.is_empty(), gone.is_empty()) {
                (true, ..) => FixedReason::Held,
                (false, false, _) => {
                    driven.push(FunctioningRelationship::DrivenPlacement(DrivenPlacement {
                        occurrence: name.clone(),
                        component: component.clone(),
                        place: placed.place,
                        by,
                        lost: gone,
                        freedom: lost.is_empty().then_some(placed.freedom),
                    }));
                    continue;
                }
                (false, true, true) => FixedReason::NoRelationship,
                (false, true, false) => FixedReason::LostRelationships(gone),
            };
            fixed.push(FixedPlacement {
                occurrence: name.clone(),
                component: component.clone(),
                place: placed.place,
                reason,
                anchor: held,
            });
        }
        functioning.extend(driven);
        Self {
            functioning,
            fixed,
            unsupported,
        }
    }

    /// The mates and the placements that follow from them
    pub fn functioning(&self) -> &[FunctioningRelationship] {
        &self.functioning
    }

    /// The occurrences that only have a saved place
    pub fn fixed(&self) -> &[FixedPlacement] {
        &self.fixed
    }

    /// The mates, holds and placement formulas that the document lacks
    pub fn unsupported(&self) -> &[UnsupportedRelationship] {
        &self.unsupported
    }

    /// The functioning mates without the placements
    pub fn mates(&self) -> impl Iterator<Item = &FunctioningRelationship> {
        self.functioning.iter().filter(|own| own.mate().is_some())
    }

    pub(crate) fn transfers(&self) -> Vec<Transfer> {
        let item = |item: &Key, property, outcome, reason| Transfer {
            item: item.to_string(),
            property,
            origin: Origin::Authored,
            outcome,
            reason,
            consequence: None,
            remedy: None,
        };
        let names = |keys: &[Key]| keys.iter().map(Key::as_str).collect::<Vec<_>>().join(", ");
        let functioning = self.functioning.iter().map(|own| match own {
            FunctioningRelationship::DrivenPlacement(own) => {
                let text = format!("Placed by {}", names(&own.by));
                item(
                    &own.occurrence,
                    "placement",
                    Outcome::Translated,
                    "mate_driven_placement",
                )
                .detail(if own.lost.is_empty() {
                    text
                } else {
                    format!("{text}. Free where {} held it", names(&own.lost))
                })
            }
            own => {
                let mate = own.mate().expect("only a placement has no record");
                let link = match own.value().map(|value| &value.link) {
                    Some(ValueLink::Formula { expression, .. }) => format!(" = {expression}"),
                    _ => String::new(),
                };
                item(&mate.mate, "mate", Outcome::Translated, "native_mate")
                    .detail(format!("{}{link}", mate.native_name))
            }
        });
        let fixed = self.fixed.iter().map(|own| {
            let (outcome, reason) = match own.reason {
                FixedReason::Held if own.anchor == Anchor::Grounded => {
                    (Outcome::Translated, "held_occurrence")
                }
                FixedReason::Held => (Outcome::Invalidated, "fixed_transform"),
                FixedReason::NoRelationship => (Outcome::Translated, "fixed_transform"),
                FixedReason::LostRelationships(_) => (Outcome::Invalidated, "fixed_transform"),
            };
            let place = item(&own.occurrence, "placement", outcome, reason);
            match (&own.reason, own.anchor) {
                (FixedReason::LostRelationships(lost), _) => place.detail(format!(
                    "An edit no longer moves it, because {} is missing",
                    names(lost)
                )),
                (_, Anchor::Grounded) => place,
                (_, Anchor::TransformOnly) => {
                    place.detail("Its saved place has no native flag that holds it still")
                }
            }
        });
        let unsupported = self.unsupported.iter().map(|own| {
            let (name, property) = match &own.source {
                RelationshipSource::Held(name) => (name, "held"),
                RelationshipSource::Placement(name) => (name, "placement_formula"),
                RelationshipSource::Mate(name) => (name, "mate"),
            };
            item(name, property, Outcome::Unsupported, own.reason.code()).detail(own.detail.clone())
        });
        functioning.chain(fixed).chain(unsupported).collect()
    }

    /// Every occurrence with its native name and its place
    fn components(&self) -> Vec<(&Key, &str, Placement)> {
        let driven = self.functioning.iter().filter_map(|own| match own {
            FunctioningRelationship::DrivenPlacement(own) => {
                Some((&own.occurrence, own.component.as_str(), own.place))
            }
            _ => None,
        });
        let fixed = self.fixed.iter();
        let fixed = fixed.map(|own| (&own.occurrence, own.component.as_str(), own.place));
        driven.chain(fixed).collect()
    }

    /// Compares a read document with this account. Every functioning mate has to be there once with
    /// its kind, value, direction and occurrences, and every occurrence at its place
    pub fn check(&self, read: &ReadAssembly) -> Result<(), RelationshipError> {
        use RelationshipError::{Changed, Count, Missing};
        let expected: Vec<_> = self.mates().collect();
        if expected.len() != read.mates.len() {
            return Err(Count {
                expected: expected.len(),
                found: read.mates.len(),
            });
        }
        let placed = self.components();
        if placed.len() != read.components.len() {
            return Err(Count {
                expected: placed.len(),
                found: read.components.len(),
            });
        }
        for (_, component, place) in &placed {
            let found = read.components.iter().find(|own| own.name == *component);
            let found = found.ok_or_else(|| Missing((*component).to_owned()))?;
            if !same_place(found.place, *place) {
                return Err(Changed((*component).to_owned(), "place"));
            }
            let mut fixed = self.fixed.iter();
            let grounded =
                fixed.any(|own| own.component == *component && own.anchor == Anchor::Grounded);
            if found.grounded != grounded {
                return Err(Changed((*component).to_owned(), "ground flag"));
            }
        }
        for own in expected {
            let mate = own.mate().expect("only a placement has no record");
            let missing = || Missing(mate.native_name.clone());
            let changed = |what| Changed(mate.native_name.clone(), what);
            let found = read.mates.iter().find(|read| read.name == mate.native_name);
            let found = found.ok_or_else(missing)?;
            let value = |a: f64, b: f64| (a - b).abs() <= SLACK;
            let same = match (own, found.rule) {
                (FunctioningRelationship::Coincident(_), ReadRule::Coincident)
                | (FunctioningRelationship::Concentric(_), ReadRule::Concentric) => true,
                // a target can store both in the same way
                (FunctioningRelationship::Distance(_, a), ReadRule::Coincident) => {
                    a.link == ValueLink::Constant && a.value == 0.
                }
                (FunctioningRelationship::Distance(_, a), ReadRule::Distance(b))
                | (FunctioningRelationship::Angle(_, a), ReadRule::Angle(b)) => value(a.value, b),
                _ => false,
            };
            if !same {
                return Err(changed("rule or value"));
            }
            if found.sense != mate.sense {
                return Err(changed("direction"));
            }
            for (side, wanted) in found.sides.iter().zip([&mate.stays, &mate.moves]) {
                let found = &read.components[side.component].name;
                let of = placed.iter().find(|(_, component, _)| component == found);
                if of.is_none_or(|(occurrence, ..)| **occurrence != wanted.of) {
                    return Err(changed("occurrence"));
                }
            }
            let link = match own.value().map(|value| &value.link) {
                Some(ValueLink::Formula { expression, .. }) => Some(expression),
                _ => None,
            };
            if found.expression.as_ref() != link {
                return Err(changed("equation"));
            }
        }
        Ok(())
    }
}

impl From<&RelationshipAccount> for AssemblyReport {
    fn from(account: &RelationshipAccount) -> Self {
        let mut report = Self::default();
        for item in account.functioning() {
            use FunctioningRelationship::*;
            let (mate, kind) = match item {
                Coincident(mate) => (mate, "Coincident"),
                Concentric(mate) => (mate, "Concentric"),
                Distance(mate, _) => (mate, "Distance"),
                Angle(mate, _) => (mate, "Angle"),
                DrivenPlacement(placed) => {
                    report.driven_placements.push(placed.occurrence.clone());
                    continue;
                }
            };
            report.functioning_joints.push(NativeJoint {
                name: mate.mate.clone(),
                object: mate.native_name.clone(),
                kind,
                is_driven: matches!(
                    item.value().map(|v| &v.link),
                    Some(ValueLink::Formula {
                        unverified: false,
                        ..
                    })
                ),
            });
        }
        report.anchors = account
            .fixed()
            .iter()
            .map(|p| (p.occurrence.to_string(), p.anchor))
            .collect();
        report.fixed_placements = account
            .fixed()
            .iter()
            .map(|p| p.occurrence.to_string())
            .collect();
        report.relationships = RelationshipLosses::Known(
            account
                .unsupported()
                .iter()
                .map(|lost| RelationshipLoss {
                    of: lost.source.clone(),
                    why: lost.detail.clone(),
                })
                .collect(),
        );
        report
    }
}

/// Why a read document doesn't have the relationships of an account
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum RelationshipError {
    /// A list has another length
    #[error("expected {expected} records and found {found}")]
    Count {
        /// In the account
        expected: usize,
        /// In the document
        found: usize,
    },
    /// No record of this name
    #[error("{0} is missing")]
    Missing(String),
    /// A record of this name with another content
    #[error("{0} has another {1}")]
    Changed(String, &'static str),
    /// The saved faces don't satisfy the saved rule
    #[error("the saved faces of {0} don't satisfy its rule")]
    Broken(String),
    /// The bytes are no complete assembly of this kind
    #[error("the assembly can't be read: {0}")]
    Unreadable(String),
}

/// An assembly as its native records give it
#[derive(Clone, Debug, PartialEq)]
pub struct ReadAssembly {
    /// The components in stored order
    pub components: Vec<ReadComponent>,
    /// The mates in stored order
    pub mates: Vec<ReadMate>,
    /// The assembly parameters by name, in mm, degrees or plain numbers
    pub parameters: Vec<(String, f64)>,
}

impl ReadAssembly {
    /// Whether every mate holds, on faces that the bodies of the part files really have
    pub(crate) fn verified(
        self,
        body: impl Fn(&ReadComponent) -> Result<Arc<Solid>, RelationshipError>,
    ) -> Result<Self, RelationshipError> {
        let mut bodies = Vec::with_capacity(self.components.len());
        for own in &self.components {
            bodies.push((body(own)?, own.place.inverse()));
        }
        for mate in &self.mates {
            mate.check()?;
            for side in &mate.sides {
                let (body, home) = &bodies[side.component];
                if !side.geometry.placed(*home).is_on(body) {
                    return Err(RelationshipError::Broken(mate.name.clone()));
                }
            }
        }
        Ok(self)
    }
}

/// One component
#[derive(Clone, Debug, PartialEq)]
pub struct ReadComponent {
    /// Its native name
    pub name: String,
    /// The file it shows
    pub document: String,
    /// Its saved place
    pub place: Placement,
    /// Whether a native flag holds it still
    pub grounded: bool,
}

/// What a read mate asks for
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReadRule {
    /// Planes lie in each other
    Coincident,
    /// Axes lie in each other
    Concentric,
    /// A gap in mm along the normal of the side that stays
    Distance(f64),
    /// Degrees between the normals
    Angle(f64),
}

/// One side of a read mate
#[derive(Clone, Debug, PartialEq)]
pub struct ReadSide {
    /// The component, by its place in the list
    pub component: usize,
    /// The saved geometry in assembly coordinates
    pub geometry: ReadGeometry,
}

/// Saved geometry in mm
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReadGeometry {
    /// A flat face
    Plane {
        /// A point on it
        through: V3,
        /// Out of the material
        normal: V3,
    },
    /// The axis of a round face
    Axis {
        /// A point on it
        through: V3,
        /// Along it
        direction: V3,
    },
    /// The direction of a flat face without its place
    Normal(V3),
}

impl ReadGeometry {
    /// Whether a face of this body has this geometry, which is in the coordinates of the part
    pub(crate) fn is_on(self, body: &Solid) -> bool {
        let faces: BTreeSet<_> = body.face_numbers().iter().copied().collect();
        let mut surfaces = faces.into_iter().filter_map(|face| body.surface(face));
        surfaces.any(|surface| match (self, surface) {
            (
                Self::Plane { through, normal },
                Surface::Flat {
                    through: on,
                    outward,
                },
            ) => {
                let same = (outward.vector() - normal).len() <= SLACK;
                same && (on - through).dot(normal).abs() <= SLACK
            }
            (Self::Normal(normal), Surface::Flat { outward, .. }) => {
                (outward.vector() - normal).len() <= SLACK
            }
            (Self::Axis { through, direction }, Surface::Cylinder { axis, .. }) => {
                let along = axis.direction.vector();
                let same = along.cross(direction).len() <= SLACK;
                same && (axis.through - through).cross(direction).len() <= SLACK
            }
            _ => false,
        })
    }

    pub(crate) fn placed(self, place: Placement) -> Self {
        let map = place.map();
        match self {
            Self::Plane { through, normal } => Self::Plane {
                through: map.point(through),
                normal: map.vector(normal),
            },
            Self::Axis { through, direction } => Self::Axis {
                through: map.point(through),
                direction: map.vector(direction),
            },
            Self::Normal(normal) => Self::Normal(map.vector(normal)),
        }
    }
}

/// One mate
#[derive(Clone, Debug, PartialEq)]
pub struct ReadMate {
    /// Its native name
    pub name: String,
    /// What it holds
    pub rule: ReadRule,
    /// How it pairs the directions
    pub sense: Sense,
    /// The side that stays and then the one that moves
    pub sides: [ReadSide; 2],
    /// The native equation of its value
    pub expression: Option<String>,
}

impl ReadMate {
    /// Whether the saved faces are where the rule wants them
    pub(crate) fn check(&self) -> Result<(), RelationshipError> {
        use ReadGeometry::{Axis, Normal, Plane};
        let [stays, moves] = self.sides.each_ref().map(|side| side.geometry);
        let parallel =
            |a: V3, b: V3| a.cross(b).len().to_degrees() <= SLACK && Sense::of(a, b) == self.sense;
        let holds = match (self.rule, stays, moves) {
            (
                ReadRule::Coincident,
                Plane {
                    through: p,
                    normal: a,
                },
                Plane {
                    through: q,
                    normal: b,
                },
            ) => parallel(a, b) && (q - p).dot(a).abs() <= SLACK,
            (
                ReadRule::Distance(gap),
                Plane {
                    through: p,
                    normal: a,
                },
                Plane {
                    through: q,
                    normal: b,
                },
            ) => parallel(a, b) && ((q - p).dot(a) - gap).abs() <= SLACK,
            (
                ReadRule::Angle(turn),
                Plane { normal: a, .. } | Normal(a),
                Plane { normal: b, .. } | Normal(b),
            ) => {
                let found = v3(a.dot(b), a.cross(b).len(), 0.);
                let wanted = Affine::turn_z(turn).vector(v3(1., 0., 0.));
                (found - wanted).len().to_degrees() <= SLACK
            }
            (
                ReadRule::Concentric,
                Axis {
                    through: p,
                    direction: a,
                },
                Axis {
                    through: q,
                    direction: b,
                },
            ) => parallel(a, b) && (q - p).cross(a).len() <= SLACK,
            _ => false,
        };
        if holds {
            Ok(())
        } else {
            Err(RelationshipError::Broken(self.name.clone()))
        }
    }
}

pub(crate) fn same_place(a: Placement, b: Placement) -> bool {
    let (a, b) = (a.map(), b.map());
    [a.x - b.x, a.y - b.y, a.z - b.z, a.origin - b.origin]
        .into_iter()
        .all(|gap| gap.len() <= SLACK)
}

/// Drops the reports that a lone part doesn't carry the assembly, which stands beside it here
pub(crate) fn without_assembly_refusals(transfers: &mut Vec<Transfer>) {
    transfers.retain(|own| {
        own.reason != "other_definition"
            && !(own.reason == "local_definition_only"
                && matches!(own.property, "occurrence" | "mate"))
    });
}

/// A part document that an assembly refers to by this file name
#[derive(Debug)]
pub struct AssemblyPart<P> {
    /// The part of the model
    pub part: Key,
    /// The name that the assembly stores
    pub file_name: String,
    /// The document and its own evidence
    pub export: P,
}

/// An assembly document with the parts it refers to, checked offline only
///
/// The files have to stay together in one directory
#[derive(Debug)]
pub struct AssemblyExport<P> {
    /// The name of the assembly file
    pub file_name: String,
    /// The assembly document
    pub bytes: Vec<u8>,
    /// Each part once
    pub parts: Vec<AssemblyPart<P>>,
    /// Which relationships stay live
    pub relationships: RelationshipAccount,
    /// Evidence for the assembly. Each part has its own
    pub transfers: Vec<Transfer>,
    /// Scope of the validation
    pub native_validation: &'static str,
    /// What only a run of the native program can confirm
    pub native_checks: &'static [&'static str],
}

impl<P> AssemblyExport<P> {
    /// The reports of the two modes differ only in what they allow, so both come from here
    pub(crate) fn evidence(
        rebuilt: &Rebuilt,
        account: &RelationshipAccount,
        parameters: impl IntoIterator<Item = Key>,
    ) -> Vec<Transfer> {
        let mut items = account.transfers();
        let kept: BTreeSet<Key> = parameters.into_iter().collect();
        for (name, _) in rebuilt.model().parameters().formulas() {
            let is_kept = kept.contains(name);
            items.push(
                Transfer {
                    item: name.to_string(),
                    property: "parameter",
                    origin: Origin::Authored,
                    outcome: if is_kept {
                        Outcome::Translated
                    } else {
                        Outcome::Unsupported
                    },
                    reason: if is_kept {
                        "assembly_equation"
                    } else {
                        "not_used_by_mates"
                    },
                    consequence: None,
                    remedy: None,
                }
                .detail(if is_kept {
                    "Each document has its own copy. An edit in one doesn't reach the others"
                } else {
                    "No mate in the assembly document reads it"
                }),
            );
        }
        items
    }
}

/// Why no complete assembly could be returned
#[derive(Debug, Error)]
pub enum AssemblyExportError<E: std::error::Error + 'static> {
    /// A referenced part has no document
    #[error("part {part}: {source}")]
    Part {
        /// The part of the model
        part: Key,
        /// Why
        source: E,
    },
    /// The user requires every mate, hold and placement expression to stay live
    #[error("the assembly can't keep {}", list(.0))]
    StrictRelationshipsRefused(Vec<UnsupportedRelationship>),
    /// A name or a record has no known encoding
    #[error("assembly encoding failed: {0}")]
    Encoding(String),
    /// The written records don't give the relationships back
    #[error("assembly readback failed: {0}")]
    Readback(#[from] RelationshipError),
}

fn list(refused: &[UnsupportedRelationship]) -> String {
    let refused: Vec<_> = refused.iter().map(ToString::to_string).collect();
    refused.join("; ")
}

#[cfg(test)]
mod tests {
    use super::check_part_name;
    #[test]
    fn windows_device_names_are_reserved() {
        for name in ["con", "PrN", "AuX", "nul", "COM1", "com9", "lpt1", "LpT9"] {
            assert!(check_part_name(&name.parse().unwrap()).is_err());
        }
        for name in ["console", "com0", "lpt10"] {
            assert!(check_part_name(&name.parse().unwrap()).is_ok());
        }
    }
}
