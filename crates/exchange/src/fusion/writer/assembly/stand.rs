//! What holds each occurrence of a model at its place in the file

use std::collections::BTreeMap;

use eyre::{OptionExt, Result, WrapErr, ensure, eyre};
use feruscad_files::parametric::{Key, Rebuilt};
use feruscad_kernel::Placement;

use super::super::formula::Formula as Equation;
use super::super::joint::{Along, Joint, NoCommonAxis, Role};
use super::super::model::assembly::{Place, place};
use super::super::recipe::{Recipe, Stated};
use super::super::verify::likeness;
use super::super::{Error, encoding, evidence};
use super::mates::{self, Follows, Holds, Mated};
use super::{Refusals, SPECK, Use, distance};
use crate::parametric::{
    AssemblyRelationships, DrivenFormula, DroppedMate, FixedReason, JointSize,
    OccurrenceRelationship, OccurrenceStatus,
};
use crate::{Origin, Outcome};

/// What keeps an occurrence at its place in the file
#[derive(Clone, Debug)]
pub(super) enum Hold {
    /// It is grounded
    Grounded,
    /// Nothing but the step that put it there
    Put,
    /// A joint to the design with formulas of the part
    Driven(Box<Joint<Stated>>),
    /// A joint to another occurrence that keeps mates
    Mated(Box<Mated>),
}

impl Hold {
    /// The joint, if there is one
    pub fn joint(&self) -> Option<&Joint<Stated>> {
        match self {
            Self::Grounded | Self::Put => None,
            Self::Driven(joint) => Some(joint),
            Self::Mated(mated) => Some(&mated.joint),
        }
    }
}

/// One occurrence of a component
#[derive(Debug)]
pub(super) struct Occurrence {
    pub name: Key,
    pub component: usize,
    /// Its record in the design
    pub record: u64,
    /// What keeps it at its place
    pub hold: Hold,
    /// Where the file has it
    pub world: Placement,
}

impl Occurrence {
    /// The formulas of its joint, which the file writes as equations
    pub fn equations(&self) -> impl Iterator<Item = (String, &Equation)> {
        let sizes = self.hold.joint().into_iter().flat_map(Joint::sizes);
        sizes.map(|(_, own)| (self.name.to_string(), own.formula()))
    }
}

/// The occurrences of a model in the file
#[derive(Debug)]
pub(super) struct Standing {
    pub occurrences: Vec<Occurrence>,
    pub relationships: AssemblyRelationships,
}

impl Standing {
    /// Whether all places follow the sizes as they do in the model
    pub fn is_kept(&self) -> bool {
        self.relationships.dropped_mates.is_empty()
            && !self.relationships.occurrences.iter().any(|own| {
                matches!(
                    own.relationship,
                    OccurrenceRelationship::FixedPlacement {
                        reason: FixedReason::FormulasNotWritten { .. }
                            | FixedReason::MatesNotWritten { .. },
                    }
                )
            })
    }
}

/// Where an occurrence goes whose place no mate computes
struct Alone {
    /// Where the model has it
    world: Placement,
    place: Place,
    /// Why formulas of its place are not in the file
    lost: Option<String>,
}

/// Where all occurrences go. Those of refused parts only say what is wrong with their places
pub(super) fn standing(
    rebuilt: &Rebuilt,
    uses: &BTreeMap<usize, Use>,
    follows: &[Option<Follows>],
    shared: &mut Recipe,
    refusals: &mut Refusals,
) -> Result<Standing, Error> {
    let model = rebuilt.model();
    for own in rebuilt.placed() {
        if own.name != model.parts()[own.part].name {
            let lost = evidence(
                own.name.as_str(),
                "name",
                Origin::Authored,
                Outcome::Unsupported,
                "occurrence_name",
            );
            let why = "the file names an occurrence like its component";
            refusals.transfers.push(lost.detail(why));
        }
    }
    let is_moved = |own: &Key| {
        let mut occurrences = model.occurrences().iter();
        !occurrences.any(|other| other.name == *own && other.is_held)
            && model.mates().iter().any(|mate| mate.moves.of == *own)
    };
    let mut alone = Vec::with_capacity(rebuilt.placed().len());
    for row in 0..rebuilt.placed().len() {
        let is_moved = is_moved(&rebuilt.placed()[row].name);
        alone.push(if is_moved {
            None
        } else {
            Some(by_itself(rebuilt, row, uses, shared, refusals)?)
        });
    }
    let is_fixed = |own: &Option<Alone>| {
        let own = own.as_ref();
        own.is_some_and(|own| matches!(own.place, Place::Fixed(_)))
    };
    let stand_fixed: Vec<bool> = alone.iter().map(is_fixed).collect();
    let links = mates::links(rebuilt, shared, follows).map_err(encoding)?;
    let holds = mates::holds(rebuilt, shared, &links, &stand_fixed).map_err(encoding)?;
    let dropped = dropped(rebuilt, &holds, refusals);
    if !rebuilt
        .placed()
        .iter()
        .all(|own| uses.contains_key(&own.part))
    {
        // the refused parts keep the file from being written
        return Ok(Standing {
            occurrences: Vec::new(),
            relationships: AssemblyRelationships::default(),
        });
    }
    all_of(rebuilt, uses, shared, (alone, holds, dropped))
}

/// Classify a frame failure before formatting its full context for the report.
fn frame_reason(error: &eyre::Report, fallback: &'static str) -> &'static str {
    if error.downcast_ref::<NoCommonAxis>().is_some() {
        "joint_axis_not_recomputable"
    } else {
        fallback
    }
}

/// Finds the place of an occurrence from the formulas of its part
fn by_itself(
    rebuilt: &Rebuilt,
    row: usize,
    uses: &BTreeMap<usize, Use>,
    shared: &mut Recipe,
    refusals: &mut Refusals,
) -> Result<Alone, Error> {
    let model = rebuilt.model();
    let own = &rebuilt.placed()[row];
    let part = &model.parts()[own.part];
    let mut occurrences = model.occurrences().iter();
    let beyond = occurrences.find(|other| other.name == own.name);
    let beyond = beyond.map_or(Placement::STILL, |other| other.place);
    let core = uses.get(&own.part).and_then(|own| own.core.as_ref());
    let world = match core {
        None => own.place,
        Some(core) => {
            let world = core.placed()[0].place.then(beyond);
            is_same_there(rebuilt, core, (&own.name, world)).map_err(encoding)?;
            world
        }
    };
    let source = core.map_or(part, |core| &core.model().parts()[0]);
    let mut sizes = shared.clone();
    let found = place(model, &mut sizes, source, (&own.name, beyond)).and_then(|found| {
        let off = distance(found.now()?, world);
        ensure!(off <= SPECK, "{} would be {off} mm away", own.name);
        Ok(found)
    });
    Ok(match found {
        Ok(place) => {
            *shared = sizes;
            Alone {
                world,
                place,
                lost: None,
            }
        }
        Err(error) => {
            let because = format!("{error:#}");
            let lost = evidence(
                own.name.as_str(),
                "placement",
                Origin::Authored,
                Outcome::Unsupported,
                frame_reason(&error, "fixed_placement"),
            );
            refusals.add(&part.name, lost.detail(because.clone()));
            Alone {
                world,
                place: Place::Fixed(world),
                lost: Some(because),
            }
        }
    })
}

/// Checks that a part without the motions at its end is at a place what the model has there
fn is_same_there(rebuilt: &Rebuilt, core: &Rebuilt, (name, at): (&Key, Placement)) -> Result<()> {
    let source = rebuilt.solid(name).ok_or_eyre("a part has no body")??;
    let core = core.parts()[0].single_body();
    let core = core.ok_or_eyre("a part has no body")?;
    likeness(&source, &core.solid.moved(at.map())?)
        .map(|_| ())
        .wrap_err_with(|| format!("{name} without its last motions"))
}

/// Reports all mates that no joint keeps, each with the occurrences that lose it
fn dropped(rebuilt: &Rebuilt, holds: &Holds, refusals: &mut Refusals) -> Vec<DroppedMate> {
    let placed = rebuilt.placed();
    let mut all = Vec::new();
    for own in rebuilt.model().mates() {
        let lost = holds
            .all
            .iter()
            .zip(placed)
            .find_map(|(hold, at)| match hold {
                Some(mates::Hold::Lost { mates, because }) if mates.contains(&own.name) => {
                    Some((at, because))
                }
                _ => None,
            });
        let (occurrences, because, reason) = if let Some((at, why)) = lost {
            let reason = frame_reason(why, "mate_not_written");
            (vec![at], format!("{why:#}"), reason)
        } else if let Some((_, ends)) = holds.idle.iter().find(|idle| idle.0 == own.name) {
            let because = "both occurrences stand still in the model".to_owned();
            let ends = ends.map(|end| &placed[end]).to_vec();
            (ends, because, "mate_not_written")
        } else {
            continue;
        };
        let names: Vec<Key> = occurrences.iter().map(|own| own.name.clone()).collect();
        let part = &rebuilt.model().parts()[occurrences[0].part].name;
        let words: Vec<&str> = names.iter().map(Key::as_str).collect();
        let words = words.join(" and ");
        let mate = evidence(
            own.name.as_str(),
            "mate",
            Origin::Authored,
            Outcome::Unsupported,
            reason,
        );
        refusals.add(
            part,
            mate.detail(format!(
                "{words} keeps the place that this mate gives now: {because}"
            )),
        );
        all.push(DroppedMate {
            mate: own.name.clone(),
            occurrences: names,
            because,
        });
    }
    all
}

fn all_of(
    rebuilt: &Rebuilt,
    uses: &BTreeMap<usize, Use>,
    shared: &Recipe,
    (alone, holds, dropped_mates): (Vec<Option<Alone>>, Holds, Vec<DroppedMate>),
) -> Result<Standing, Error> {
    let model = rebuilt.model();
    let is_held = |own: &Key| {
        let mut all = model.occurrences().iter();
        all.any(|other| other.name == *own && other.is_held)
    };
    // without mates nothing tells what stands on the ground but the place itself
    let ground = if model.mates().is_empty() {
        alone.iter().position(|own| {
            own.as_ref()
                .is_some_and(|own| matches!(own.place, Place::Fixed(_)) && is_still(own.world))
        })
    } else {
        None
    };
    let mut occurrences = Vec::with_capacity(alone.len());
    let mut statuses = Vec::with_capacity(alone.len());
    let rows = rebuilt.placed().iter().zip(alone).zip(holds.all);
    for (row, ((own, alone), hold)) in rows.enumerate() {
        let driven = |joint: &Joint<Stated>| driven_formulas(shared, joint);
        let has_partners = hold.is_some();
        let (hold, relationship, world) = match (hold, alone) {
            (Some(mates::Hold::Mated(mated)), _) => {
                let status = OccurrenceRelationship::FunctioningNativeJoint {
                    kind: mated.joint.freedom.kind(),
                    joint_name: mated.mates[0].clone(),
                    mates: mated.mates.clone(),
                    holds_to: rebuilt.placed()[mated.parent].name.clone(),
                    driven_formulas: driven(&mated.joint),
                };
                (Hold::Mated(mated), status, holds.worlds[row])
            }
            (Some(mates::Hold::Lost { mates, because }), _) => {
                let reason = FixedReason::MatesNotWritten {
                    mates,
                    because: format!("{because:#}"),
                };
                let status = OccurrenceRelationship::FixedPlacement { reason };
                (Hold::Grounded, status, own.place)
            }
            (Some(mates::Hold::Still) | None, Some(alone)) => {
                let (hold, status) = match (alone.place, alone.lost) {
                    (Place::Driven(joint), _) => {
                        let driven_formulas = driven(&joint);
                        let status =
                            OccurrenceRelationship::DrivenPlacementJoint { driven_formulas };
                        (Hold::Driven(joint), status)
                    }
                    (Place::Fixed(_), Some(because)) => {
                        let reason = FixedReason::FormulasNotWritten { because };
                        let status = OccurrenceRelationship::FixedPlacement { reason };
                        let hold = if has_partners {
                            Hold::Grounded
                        } else {
                            Hold::Put
                        };
                        (hold, status)
                    }
                    (Place::Fixed(_), None) if has_partners || ground == Some(row) => {
                        (Hold::Grounded, OccurrenceRelationship::GroundedBase)
                    }
                    (Place::Fixed(_), None) => {
                        let reason = FixedReason::Authored;
                        let status = OccurrenceRelationship::FixedPlacement { reason };
                        let hold = if is_held(&own.name) {
                            Hold::Grounded
                        } else {
                            Hold::Put
                        };
                        (hold, status)
                    }
                };
                (hold, status, alone.world)
            }
            (None | Some(mates::Hold::Still), None) => {
                return Err(encoding(eyre!("nothing places {}", own.name)));
            }
        };
        occurrences.push(Occurrence {
            name: own.name.clone(),
            component: uses[&own.part].component,
            record: 0,
            hold,
            world,
        });
        statuses.push(OccurrenceStatus {
            occurrence: own.name.clone(),
            relationship,
        });
    }
    Ok(Standing {
        occurrences,
        relationships: AssemblyRelationships {
            occurrences: statuses,
            dropped_mates,
        },
    })
}

/// Whether a place is that of something which did not move
fn is_still(place: Placement) -> bool {
    distance(place, Placement::STILL) == 0.0
}

/// The sizes of a joint that parameters change, with their equations
fn driven_formulas(shared: &Recipe, joint: &Joint<Stated>) -> Vec<DrivenFormula> {
    let driven = joint.sizes().filter(|(_, own)| !own.formula().is_fixed());
    driven
        .map(|(slot, own)| DrivenFormula {
            size: match slot.role {
                Role::Turn => JointSize::Angle,
                Role::Shift(Along::X) => JointSize::OffsetX,
                Role::Shift(Along::Y) => JointSize::OffsetY,
                Role::Shift(Along::Z) => JointSize::OffsetZ,
            },
            equation: shared.words(own.formula()),
        })
        .collect()
}
