//! Check the operations and edge selections returned by the independent decoder

pub(super) mod bindings;

use super::{
    build::{Corner, Reach},
    recipe::{BodyId, PointId, Recipe, Step},
};
use cadmpeg_ir::CadIr;
use eyre::{Result, ensure};
use feruscad_kernel::{V3, v3};

use cadmpeg_ir::design::container::{Container, OrderedKind};
use cadmpeg_ir::design::feature::FeatureOperation;
use cadmpeg_ir::design::ops::dressup::FilletSet;
use cadmpeg_ir::design::ops::shared::Limit;
use cadmpeg_ir::design::ops::swept::ExtrudeOrigin;
use cadmpeg_ir::design::options::{Boolean, BooleanOp};
use cadmpeg_ir::design::refs::{EntityRef, Member};
use cadmpeg_ir::design::selection::{MemberOrder, Picked, Picks};
use cadmpeg_ir::units::UnitVector3;

/// A step of a timeline with its inputs, as the format library reads it
#[derive(Clone, Debug, PartialEq)]
enum ReadStep {
    /// A sketch
    Sketch,
    /// An extrusion
    Extrude {
        /// Whether it takes material away
        is_cut: bool,
        /// Whether it starts away from its sketch
        is_offset: bool,
    },
    /// A hole
    Hole {
        /// Whether it goes through everything
        is_through: bool,
        /// Whether it goes up from its sketch
        is_upward: bool,
    },
    /// A fillet with the ends in mm of each edge that the library traced through the solids of all
    /// steps. An edge that it could not trace is nothing
    Fillet(Vec<Option<[[f64; 3]; 2]>>),
    /// A chamfer with its edges like those of a fillet
    Chamfer(Vec<Option<[[f64; 3]; 2]>>),
    /// Any other step, by its kind
    Other,
}

impl ReadStep {
    fn of(operation: &FeatureOperation) -> Self {
        match operation {
            FeatureOperation::Sketch(_) => Self::Sketch,
            FeatureOperation::Extrude(extrude) => Self::Extrude {
                is_cut: matches!(
                    extrude.output.boolean,
                    Some(Boolean::Apply {
                        op: BooleanOp::Cut,
                        ..
                    })
                ),
                is_offset: matches!(extrude.origin, Some(ExtrudeOrigin::Offset(_))),
            },
            FeatureOperation::Hole(hole) => {
                let way = hole.direction.as_ref().and_then(|d| d.resolved.as_ref());
                Self::Hole {
                    is_through: matches!(hole.extent, Some(Limit::ThroughAll)),
                    is_upward: way == Some(&UnitVector3::Z_AXIS),
                }
            }
            FeatureOperation::Fillet(fillet) => {
                let edges = fillet.sets.iter().flat_map(|set| match set {
                    FilletSet::Edges { edges, .. } => picks(&edges.picks),
                    _ => Vec::new(),
                });
                Self::Fillet(edges.map(traced).collect())
            }
            FeatureOperation::Chamfer(chamfer) => {
                let edges = chamfer.sets.iter().flat_map(|set| picks(&set.edges.picks));
                Self::Chamfer(edges.map(traced).collect())
            }
            _ => Self::Other,
        }
    }
}

fn picks<O: MemberOrder>(picks: &Picks<O>) -> Vec<&Picked> {
    match picks {
        Picks::Unread => Vec::new(),
        Picks::Named(members) => members.as_slice().iter().collect(),
        Picks::Rule { terms, .. } => {
            let seeds = terms.iter().flat_map(|term| term.seeds.as_slice());
            seeds.collect()
        }
    }
}

fn traced(edge: &Picked) -> Option<[[f64; 3]; 2]> {
    let is_one = |found: &&Vec<EntityRef>| matches!(found[..], [EntityRef::Edge(_)]);
    edge.resolved.as_ref().filter(is_one)?;
    let ends = edge.witness.as_ref()?.endpoints.as_ref()?;
    let mut ends = ends.each_ref().map(|end| {
        let at = end.get();
        [at.x, at.y, at.z]
    });
    ends.sort_by(|a, b| a[2].total_cmp(&b[2]));
    Some(ends)
}

/// The library lists features in an order of its own, and the timeline names them in theirs
fn decoded_steps(ir: &CadIr) -> Vec<ReadStep> {
    let members = ir.design.containers.iter().filter_map(|c| match c {
        Container::Ordered {
            kind: OrderedKind::Timeline,
            members,
            ..
        } => Some(members),
        _ => None,
    });
    let features = members.flatten().filter_map(|member| {
        let Member::Feature(id) = member else {
            return None;
        };
        ir.design.features.iter().find(|f| f.id == *id)
    });
    features
        .map(|f| ReadStep::of(&f.definition.operation))
        .collect()
}

const SPECK: f64 = 1e-6;

pub(super) fn features(recipe: &Recipe, ir: &CadIr) -> Result<()> {
    let steps = decoded_steps(ir);
    ensure!(
        steps.len() == recipe.steps().len(),
        "incomplete decoded timeline"
    );
    for (step, found) in recipe.steps().zip(steps) {
        ensure!(
            is_as_stated(recipe, step, &found)?,
            "decoded operation changed: {found:?}"
        );
    }
    let rules: usize = recipe
        .steps()
        .map(|step| match step {
            Step::Sketch(id) => recipe.sketch_of(*id).all_rules().len(),
            _ => 0,
        })
        .sum();
    ensure!(
        ir.design.sketch_constraints.len() == rules,
        "sketch constraint count changed"
    );
    Ok(())
}

fn is_as_stated(recipe: &Recipe, step: &Step, found: &ReadStep) -> Result<bool> {
    Ok(match (step, found) {
        (Step::Sketch(_), ReadStep::Sketch) => true,
        (Step::Extrude { .. }, ReadStep::Extrude { is_cut, is_offset }) => !is_cut && !is_offset,
        (Step::Pocket { .. }, ReadStep::Extrude { is_cut, is_offset }) => {
            let is_down = matches!(Reach::of(recipe, step)?, Reach::Down { .. });
            *is_cut && *is_offset == is_down
        }
        (
            Step::Hole { .. },
            ReadStep::Hole {
                is_through,
                is_upward,
            },
        ) => *is_through && *is_upward,
        (Step::Fillet { body, corners, .. }, ReadStep::Fillet(edges))
        | (Step::Chamfer { body, corners, .. }, ReadStep::Chamfer(edges)) => {
            are_edges(recipe, *body, corners, edges)?
        }
        _ => false,
    })
}

/// Whether a reader found the edges over some corners, in their order
fn are_edges(
    recipe: &Recipe,
    body: BodyId,
    corners: &[PointId],
    edges: &[Option<[[f64; 3]; 2]>],
) -> Result<bool> {
    let is_near = |a: [f64; 3], b: V3| (v3(a[0], a[1], a[2]) - b).len() < SPECK;
    let mut are_there = edges.len() == corners.len();
    for (&corner, edge) in corners.iter().zip(edges) {
        let [low, high] = Corner::of(recipe, body, corner)?.edge();
        are_there &= edge.is_some_and(|[a, b]| is_near(a, low) && is_near(b, high));
    }
    Ok(are_there)
}
