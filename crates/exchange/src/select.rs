//! Membership is resolved before a writer can see any geometry

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use feruscad_files::{StepRepair, StepShape};
use feruscad_kernel::{Painted, Placement};
use serde::Serialize;

use crate::mesh::Occurrence;
use crate::report::Chosen;
use crate::{Coverage, Inventory, Item, Model, Refusal, Session};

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
    Drawing(Vec<&'a crate::drawing::SourceLayer>),
}

#[derive(Debug)]
pub(crate) enum Colors {
    Exact,
    Approximated,
    MissingFaces(NonZeroUsize),
}

#[derive(Debug)]
pub(crate) struct Part<'a> {
    pub id: &'a str,
    pub colors: Colors,
    // a single selectable item can contain several independently closed solids
    pub shapes: &'a [Painted],
    pub repair: StepRepair,
    pub places: Vec<Occurrence<&'a str>>,
}

impl<'a> Part<'a> {
    fn step(item: &'a Item, shape: &'a StepShape, places: Vec<Placement>) -> Self {
        Self {
            id: &item.id,
            colors: NonZeroUsize::new(shape.lost_face_colors)
                .map_or(Colors::Exact, Colors::MissingFaces),
            shapes: std::slice::from_ref(&shape.painted),
            repair: shape.repair,
            places: places
                .into_iter()
                .map(|p| Occurrence {
                    name: item.name.as_str(),
                    at: p.map(),
                })
                .collect(),
        }
    }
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
        let mut definitions = 0;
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
            definitions += 1;
            match &self.model {
                Model::Assembly(bodies) => {
                    let body = &bodies[index];
                    let shape = body.shape.as_ref().map_err(|_| Refusal::UnavailableItem {
                        id: item.id.clone(),
                    })?;
                    let places = positions.iter().map(|&i| body.copies[i].place).collect();
                    occurrences += positions.len();
                    parts.push(Part::step(item, shape, places));
                }
                Model::Meshes(meshes) => {
                    let mesh = meshes[index]
                        .as_ref()
                        .ok_or_else(|| Refusal::UnavailableItem {
                            id: item.id.clone(),
                        })?;
                    occurrences += positions.len();
                    parts.push(Part {
                        id: &item.id,
                        colors: if mesh.color_approximated {
                            Colors::Approximated
                        } else {
                            Colors::Exact
                        },
                        shapes: &mesh.solids,
                        repair: StepRepair::None,
                        places: positions
                            .iter()
                            .map(|&i| {
                                let p = &mesh.places[i];
                                Occurrence {
                                    name: p.name.as_str(),
                                    at: p.at,
                                }
                            })
                            .collect(),
                    });
                }
                Model::Drawing(drawing) => layers.push(&drawing[index]),
            }
        }
        if let Some(id) = asked.and_then(|set| set.into_iter().next()) {
            return Err(Refusal::UnavailableItem { id: id.into() });
        }

        if definitions == 0 {
            return Err(Refusal::EmptySelection);
        }
        let geometry = match self.model {
            Model::Assembly(_) | Model::Meshes(_) => Geometry::Assembly(parts),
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
