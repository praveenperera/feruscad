//! Membership is resolved before a writer can see any geometry

use std::collections::BTreeSet;

use feruscad_files::{StepPart, StepRepair};
use feruscad_kernel::Chain;
use serde::Serialize;

use crate::report::Chosen;
use crate::{Coverage, Inventory, Model, Refusal, Session};

/// Desired scope, with IDs from the inspected inventory
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", content = "ids", rename_all = "snake_case")]
pub enum Selection {
    /// Every definition and occurrence, only when complete
    Whole,
    /// All occurrences of each named definition, or specific occurrences
    Subset(Vec<String>),
}

/// Geometry checked for availability and bound to its source
#[derive(Debug)]
pub struct Selected<'a> {
    pub(crate) source: &'a Inventory,
    pub(crate) chosen: Chosen,
    pub(crate) geometry: Geometry<'a>,
}

#[derive(Debug)]
pub(crate) enum Geometry<'a> {
    Assembly(Vec<Part<'a>>),
    Drawing(Vec<(&'a str, &'a [Chain])>),
}

#[derive(Debug)]
pub(crate) struct Part<'a> {
    pub id: &'a str,
    pub body: StepPart<'a>,
    pub repair: StepRepair,
}

impl Session {
    /// Resolve the scope in source order, refusing any unavailable ID
    pub fn select(&self, request: Selection) -> Result<Selected<'_>, Refusal> {
        let source = self.inspect();
        let mut asked = match &request {
            Selection::Whole => {
                let counts = source.definitions;
                if counts.missing() != 0 || source.occurrences.missing() != 0 {
                    return Err(Refusal::IncompleteAssembly {
                        definitions: Coverage {
                            expected: counts.known + counts.missing(),
                            available: counts.known,
                        },
                        missing_occurrences: source.occurrences.missing(),
                    });
                }
                None
            }
            Selection::Subset(ids) if ids.is_empty() => return Err(Refusal::EmptySelection),
            Selection::Subset(ids) => Some(ids.iter().map(String::as_str).collect::<BTreeSet<_>>()),
        };
        let mut includes = |id: &str| asked.as_mut().is_none_or(|set| set.remove(id));
        let mut excluded = Vec::new();
        let mut occurrences = 0;
        let mut parts = Vec::new();
        let mut layers = Vec::new();
        for (index, item) in source.items.iter().enumerate() {
            let all = includes(&item.id);
            let mut positions = Vec::new();
            for (i, id) in item.occurrences.iter().enumerate() {
                if includes(id) || all {
                    positions.push(i);
                } else {
                    excluded.push(id.clone());
                }
            }
            if !all && positions.is_empty() {
                excluded.push(item.id.clone());
                continue;
            }
            match &self.model {
                Model::Assembly(bodies) => {
                    let body = &bodies[index];
                    let shape = body.shape.as_ref().map_err(|_| Refusal::UnavailableItem {
                        id: item.id.clone(),
                    })?;
                    let places = positions.iter().map(|&i| body.places[i]).collect();
                    occurrences += positions.len();
                    let name = item.name.parse().map_err(|_| Refusal::InvalidInput {
                        message: format!("unsupported part name {}", item.name),
                    })?;
                    parts.push(Part {
                        id: &item.id,
                        body: StepPart {
                            name,
                            shape: &shape.painted,
                            places,
                        },
                        repair: shape.repair,
                    });
                }
                Model::Drawing(chains) => {
                    layers.push((item.name.as_str(), chains[index].as_slice()))
                }
            }
        }
        if let Some(id) = asked.and_then(|set| set.into_iter().next()) {
            return Err(Refusal::UnavailableItem { id: id.into() });
        }
        let definitions = parts.len() + layers.len();
        if definitions == 0 {
            return Err(Refusal::EmptySelection);
        }
        let geometry = match self.model {
            Model::Assembly(_) => Geometry::Assembly(parts),
            Model::Drawing(_) => Geometry::Drawing(layers),
        };
        Ok(Selected {
            source,
            chosen: Chosen {
                request,
                definitions,
                occurrences,
                excluded,
            },
            geometry,
        })
    }
}
