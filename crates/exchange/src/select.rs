//! Membership is resolved before a writer can see any geometry

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use feruscad_files::{MOST_TRIANGLES, MeshAxes};
use feruscad_kernel::{Painted, Placement};
use serde::Serialize;

use crate::mesh::Occurrence;
use crate::report::Chosen;
use crate::{Coverage, Inventory, Item, Model, Outcome, Policy, Refusal, Session, Transfer};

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
    Solids(Vec<SolidPart<'a>>),
    Meshes(Vec<Part<'a>>),
    Drawing(Vec<&'a crate::drawing::SourceLayer>),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Colors {
    Exact,
    Approximated,
    /// Lost colors are already in the inventory
    Incomplete,
    MissingFaces(NonZeroUsize),
}

impl Colors {
    /// The loss that a plan has to add to those of the inventory
    pub fn loss(&self, id: &str) -> Option<Transfer> {
        let Self::MissingFaces(count) = self else {
            return None;
        };
        let faces = if count.get() == 1 { "face" } else { "faces" };
        Some(
            Transfer::imported(id, "color", Outcome::Missing, "step_face_color_lost").detail(
                format!("Could not apply the assigned color to {count} STEP {faces}"),
            ),
        )
    }
}

#[derive(Debug)]
pub(crate) struct Part<'a> {
    pub id: &'a str,
    pub colors: Colors,
    // a single selectable item can contain several independently closed solids
    pub shapes: &'a [Painted],
    pub places: Vec<Occurrence<&'a str>>,
}

#[cfg(feature = "inventor")]
#[derive(Debug)]
pub(super) enum Boundary<'a> {
    Step(&'a crate::step::Boundaries),
    /// The IPT writer has no original trims for these sources
    Unavailable,
    Exact(&'a crate::ExactBody),
    #[cfg(feature = "solidworks")]
    Solidworks(&'a crate::solidworks::read::Body),
}

#[derive(Debug)]
pub(super) struct SolidPart<'a> {
    pub item: &'a Item,
    pub shape: &'a Painted,
    pub colors: Colors,
    pub repaired: bool,
    pub places: Vec<(&'a str, Placement)>,
    #[cfg(feature = "inventor")]
    pub boundary: Boundary<'a>,
}

impl<'a> SolidPart<'a> {
    pub fn mesh(self) -> Part<'a> {
        Part {
            id: &self.item.id,
            colors: self.colors,
            shapes: std::slice::from_ref(self.shape),
            places: self
                .places
                .into_iter()
                .map(|(_, p)| Occurrence {
                    name: self.item.name.as_str(),
                    at: p.map(),
                    axes: MeshAxes::Rigid,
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
        let mut solids = Vec::new();
        let mut layers = Vec::new();
        // a repair belongs to the definition, including when only one copy is selected
        let repaired_items: BTreeSet<_> = source
            .transfers
            .iter()
            .filter(|t| t.outcome == Outcome::Fixed)
            .map(|t| t.item.as_str())
            .collect();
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
            let repaired = repaired_items.contains(item.id.as_str());
            match &self.model {
                Model::Step {
                    bodies,
                    #[cfg(feature = "inventor")]
                    boundaries,
                } => {
                    let body = &bodies[index];
                    let shape = body.shape.as_ref().map_err(|_| Refusal::UnavailableItem {
                        id: item.id.clone(),
                    })?;
                    occurrences += positions.len();
                    let places = positions
                        .into_iter()
                        .map(|i| (item.occurrences[i].as_str(), body.copies[i].place))
                        .collect();
                    solids.push(SolidPart {
                        item,
                        shape: &shape.painted,
                        colors: NonZeroUsize::new(shape.lost_face_colors)
                            .map_or(Colors::Exact, Colors::MissingFaces),
                        repaired,
                        places,
                        #[cfg(feature = "inventor")]
                        boundary: Boundary::Step(boundaries),
                    });
                }
                #[cfg(feature = "fusion")]
                Model::Fusion(model) => {
                    occurrences += positions.len();
                    solids.push(model.selected(item, positions, repaired)?);
                }
                #[cfg(feature = "inventor")]
                Model::Inventor(model) => {
                    occurrences += positions.len();
                    solids.push(model.selected(item, positions, repaired)?);
                }
                #[cfg(feature = "solidworks")]
                Model::Solidworks(model) => {
                    occurrences += positions.len();
                    solids.push(model.selected(item, positions, repaired)?);
                }
                Model::Neutral(definitions) => {
                    let own =
                        definitions[index]
                            .as_ref()
                            .ok_or_else(|| Refusal::UnavailableItem {
                                id: item.id.clone(),
                            })?;
                    occurrences += positions.len();
                    let places = positions
                        .into_iter()
                        .map(|i| (item.occurrences[i].as_str(), own.places[i]))
                        .collect();
                    solids.push(SolidPart {
                        item,
                        shape: &own.shape,
                        repaired,
                        colors: if own.lost_colors {
                            Colors::Incomplete
                        } else {
                            Colors::Exact
                        },
                        places,
                        #[cfg(feature = "inventor")]
                        boundary: Boundary::Unavailable,
                    });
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
                        places: positions
                            .iter()
                            .map(|&i| {
                                let p = &mesh.places[i];
                                Occurrence {
                                    name: p.name.as_str(),
                                    at: p.at,
                                    axes: p.axes,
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
            Model::Step { .. } | Model::Neutral(_) => Geometry::Solids(solids),
            #[cfg(feature = "fusion")]
            Model::Fusion(_) => Geometry::Solids(solids),
            #[cfg(feature = "inventor")]
            Model::Inventor(_) => Geometry::Solids(solids),
            #[cfg(feature = "solidworks")]
            Model::Solidworks(_) => Geometry::Solids(solids),
            Model::Meshes(_) => Geometry::Meshes(parts),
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

impl Geometry<'_> {
    pub fn check(&self, policy: Policy, triangles: usize) -> Result<(), Refusal> {
        let mut remaining = triangles.min(MOST_TRIANGLES);
        let mut count = |shape: &Painted, copies| {
            let n = shape.solid().triangle_count().saturating_mul(copies);
            remaining = remaining.checked_sub(n).ok_or(Refusal::LimitExceeded)?;
            Ok::<_, Refusal>(())
        };
        match self {
            Self::Solids(parts) => {
                for part in parts {
                    if part.repaired && policy != Policy::AllowRepairs {
                        return Err(Refusal::RepairRequired);
                    }
                    count(part.shape, part.places.len())?;
                }
            }
            Self::Meshes(parts) => {
                for part in parts {
                    for shape in part.shapes {
                        count(shape, part.places.len())?;
                    }
                }
            }
            Self::Drawing(_) => {}
        }
        Ok(())
    }
}

#[cfg(any(feature = "fusion", feature = "inventor", feature = "solidworks"))]
impl<B: crate::placed::BoundarySource> crate::placed::ExactAssembly<B> {
    fn selected<'a>(
        &'a self,
        item: &'a Item,
        positions: Vec<usize>,
        repaired: bool,
    ) -> Result<SolidPart<'a>, Refusal> {
        let (body, shape, nodes) =
            self.definition(&item.id)
                .ok_or_else(|| Refusal::UnavailableItem {
                    id: item.id.clone(),
                })?;
        let places = positions
            .into_iter()
            .map(|i| (item.occurrences[i].as_str(), nodes[i].placement()))
            .collect();
        Ok(SolidPart {
            item,
            shape,
            repaired,
            colors: body.colors(),
            places,
            #[cfg(feature = "inventor")]
            boundary: body.boundary_source(),
        })
    }
}
