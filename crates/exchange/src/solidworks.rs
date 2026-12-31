//! SOLIDWORKS parts and assemblies with shared placed boundaries and part history export
//!
//! Every output is untested in SOLIDWORKS

mod archive;
mod assembly;
mod author;
mod equation;
mod feature;
mod fit;
mod formula;
mod graph;
mod ir;
mod kernel;
mod lower;
mod mates;
mod property;
pub(super) mod read;
mod sketch;
mod solid;
mod units;
mod verify;

use crate::{Origin, Outcome, Transfer};
use cfb::{CompoundFile, Version};
use eyre::{Result, ensure};
use feruscad_files::{
    parametric::{HistoryMode, Key, ParametricModel, PlannedBody, Rebuilt, Work},
    parasolid::{ParasolidAssembly, ParasolidSchema, intent::Kept, write_parasolid_xb},
};
use feruscad_kernel::{Placement, Solid};
use std::collections::BTreeSet;
use std::io::{Cursor, Write};
use std::path::Path;
use thiserror::Error;
use web_time::{Duration, UNIX_EPOCH};

pub use assembly::{export_solidworks_assembly, read_solidworks_assembly};

/// Refuses names that would need escapes in a path or in XML
fn plain(name: &str) -> Result<()> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ');
    ensure!(
        !name.is_empty() && name.len() < 100 && name.chars().all(plain),
        "a document name is short and has only plain letters, digits, spaces, dashes and underscores"
    );
    Ok(())
}

/// Puts streams into a new compound file, with the storages that their paths need
fn compound(streams: &[(impl AsRef<Path>, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut file = CompoundFile::create_with_version(Version::V3, Cursor::new(Vec::new()))?;
    let time = UNIX_EPOCH + Duration::from_secs(author::EPOCH.into());
    let mut storages = BTreeSet::new();
    for (path, _) in streams {
        let parent = path.as_ref().parent();
        storages.extend(parent.filter(|path| !path.as_os_str().is_empty()));
    }
    for storage in &storages {
        file.create_storage(storage)?;
    }
    for (path, _) in streams {
        file.create_stream(path)?;
    }
    let solid = |path: &Path| path.ends_with("Config-0-Partition");
    let (first, rest): (Vec<_>, Vec<_>) =
        streams.iter().partition(|(path, _)| solid(path.as_ref()));
    for (path, bytes) in first.into_iter().chain(rest) {
        file.open_stream(path)?.write_all(bytes)?;
    }
    for storage in storages {
        file.set_created_time(storage, time)?;
        file.set_modified_time(storage, time)?;
    }
    file.set_modified_time("/", time)?;
    file.flush()?;
    Ok(file.into_inner().into_inner())
}

/// Construction available in the file, verified offline only
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolidworksEditability {
    /// The selected part retains its construction steps
    EditableHistory,
    /// The first steps became one stored body with later features on it
    CheckedIntermediateSolid,
    /// Only the final exact body remains
    CheckedFixedSolid,
}

/// A structurally checked SLDPRT and its transfer evidence
#[derive(Debug)]
pub struct SolidworksExport {
    /// Complete compound document
    pub bytes: Vec<u8>,
    /// Extent of retained construction history
    pub editability: SolidworksEditability,
    /// Evidence for this part, including broken dependencies
    pub transfers: Vec<Transfer>,
    /// Scope of the validation
    pub native_validation: &'static str,
}

/// Why no file could be returned
#[derive(Debug, Error)]
pub enum SolidworksExportError {
    /// No such definition in the rebuild
    #[error("no rebuilt part named {0}")]
    UnknownPart(Key),
    /// The user requires every feature to remain editable
    #[error("SOLIDWORKS cannot retain the complete history of {part}")]
    StrictHistoryRefused {
        /// Selected definition
        part: Key,
        /// Items that would lose editability and why
        reasons: Vec<Transfer>,
    },
    /// No exact encoding is available
    #[error("SLDPRT encoding failed: {0}")]
    Encoding(String),
    /// The written document or partition did not match the source
    #[error("SLDPRT readback failed: {0}")]
    Readback(String),
}

use SolidworksEditability::{CheckedFixedSolid, CheckedIntermediateSolid, EditableHistory};
use SolidworksExportError as Error;

fn encoding(error: eyre::Report) -> Error {
    Error::Encoding(format!("{error:#}"))
}

fn evidence(
    item: &str,
    property: &'static str,
    origin: Origin,
    outcome: Outcome,
    reason: &'static str,
) -> Transfer {
    Transfer {
        item: item.into(),
        property,
        origin,
        outcome,
        reason,
        consequence: None,
        remedy: None,
    }
}

fn history_items(part: &PlannedBody, plan: Option<&lower::Plan>, why: &str) -> Vec<Transfer> {
    let owner = |name: &Key| plan.and_then(|p| p.features.get(name)).copied();
    let mut items = Vec::new();
    for member in part.members() {
        let (name, origin, drawn) = (member.name, member.origin, member.sketch.is_some());
        for property in std::iter::once("feature").chain(drawn.then_some("sketch")) {
            items.push(if let Some(feature) = owner(name) {
                let item = evidence(
                    name.as_str(),
                    property,
                    origin.into(),
                    Outcome::Translated,
                    if matches!(feature, graph::Owner::Repeat(_)) {
                        "pattern_instance"
                    } else {
                        "resolved_feature"
                    },
                );
                if property == "feature" {
                    item.detail(feature.name())
                } else {
                    item
                }
            } else {
                evidence(
                    name.as_str(),
                    property,
                    origin.into(),
                    Outcome::Unsupported,
                    "stored_body",
                )
                .detail(why)
            });
        }
    }
    for (index, (step, origin, _)) in part.constraints().enumerate() {
        let (outcome, reason) = match owner(step) {
            None => (Outcome::Invalidated, "fixed_sketch"),
            Some(graph::Owner::Repeat(_)) => (Outcome::Translated, "pattern_spacing_and_seed"),
            Some(_) => (Outcome::Translated, "sketch_relation"),
        };
        items.push(evidence(
            &format!("{step}/{}", index + 1),
            "constraint",
            origin.into(),
            outcome,
            reason,
        ));
    }
    items
}

fn parameter_items(
    model: &ParametricModel,
    part_key: &Key,
    part: &PlannedBody,
    history: Option<(&graph::Solved, usize)>,
) -> Result<Vec<Transfer>, Error> {
    let frozen = history.map_or(part.then.len() + 1, |(_, prefix)| prefix);
    let stored: BTreeSet<_> = part
        .members()
        .into_iter()
        .take_while(|m| m.stage < frozen)
        .map(|m| m.name)
        .collect();
    let mut items = Vec::new();
    for (name, _) in model.parameters().formulas() {
        let translated = history.is_some_and(|(solved, _)| {
            solved
                .value(&formula::Name::Parameter(name.clone()))
                .is_some()
        });
        let mut used = false;
        let mut fixed = false;
        if !translated || !stored.is_empty() {
            let affected = model
                .affected_by(name)
                .map_err(|e| Error::Encoding(e.to_string()))?;
            for (owner, owner_body, step) in affected.features {
                if owner != *part_key || owner_body != part.name {
                    continue;
                }
                used = true;
                if stored.contains(&step) {
                    fixed = true;
                    if history.is_some() {
                        items.push(
                            evidence(
                                name.as_str(),
                                "dependency",
                                Origin::Authored,
                                Outcome::Invalidated,
                                "stored_feature",
                            )
                            .detail(format!("No longer drives {step}")),
                        );
                    }
                }
            }
        }
        let (outcome, reason) = if translated {
            (Outcome::Translated, "global_equation")
        } else if fixed {
            (Outcome::Invalidated, "fixed_dimensions")
        } else if used {
            (Outcome::Invalidated, "untranslated_dependency")
        } else {
            (Outcome::Unsupported, "not_used_by_part")
        };
        items.push(evidence(
            name.as_str(),
            "parameter",
            Origin::Authored,
            outcome,
            reason,
        ));
    }
    Ok(items)
}

/// Write one definition in local coordinates from this rebuild
///
/// Strict mode refuses history loss. AllowFixed first tries to keep later features on
/// a checked intermediate body. A requirement verdict never certifies the output
///
/// Supports a rectangular XY pad at the origin and up to 100 subsequent steps.
/// Circular pockets can start on either cap. Rectangular pockets can start on
/// the top face or on the XY plane along its normal, but not on the bottom face.
/// Rows and grids of holes need positive symbolic spacing. One fillet or chamfer
/// step can finish several upright corners. Separate finish steps require fallback.
/// Replay requires a rectangular block and unique references on the rebuilt part
pub fn write_solidworks(
    rebuilt: &Rebuilt,
    key: &Key,
    mode: HistoryMode,
) -> Result<SolidworksExport, Error> {
    write_part(rebuilt, key, mode).map(|written| written.export)
}

/// A part document with the tree that names its faces, which a fixed body doesn't have
struct WrittenPart {
    export: SolidworksExport,
    solved: Option<graph::Solved>,
}

fn write_part(rebuilt: &Rebuilt, key: &Key, mode: HistoryMode) -> Result<WrittenPart, Error> {
    let model = rebuilt.model();
    let planned = model
        .part(key)
        .ok_or_else(|| Error::UnknownPart(key.clone()))?;
    let mut losses =
        crate::parametric::history_losses(planned, crate::ParametricTarget::Solidworks);
    if planned.is_multi_body() {
        let names: Vec<_> = planned.body_names().map(Key::as_str).collect();
        let detail = format!(
            "part {key} has {} named bodies ({}); SOLIDWORKS export only supports single-body parts and will not merge bodies",
            names.len(),
            names.join(", ")
        );
        if mode == HistoryMode::Strict {
            return Err(Error::StrictHistoryRefused {
                part: key.clone(),
                reasons: losses
                    .into_iter()
                    .chain([evidence(
                        key.as_str(),
                        "bodies",
                        Origin::Authored,
                        Outcome::Unsupported,
                        "multiple_bodies",
                    )
                    .detail(detail)])
                    .collect(),
            });
        }
        return Err(Error::Encoding(detail));
    }
    if planned.wave2e_body().is_some() {
        if mode == HistoryMode::Strict {
            return Err(Error::StrictHistoryRefused {
                part: key.clone(),
                reasons: losses,
            });
        }
        let built = rebuilt
            .part(key)
            .and_then(|p| p.single_body())
            .ok_or_else(|| Error::UnknownPart(key.clone()))?;
        let solid = crate::parametric::wave_boundary(planned, &built.solid, &mut losses);
        let mut out = write_solidworks_fixed(key.as_str(), &solid, Placement::STILL)?;
        out.transfers.extend(losses);
        crate::parametric::fixed_intent(
            model,
            planned,
            crate::ParametricTarget::Solidworks,
            &mut out.transfers,
        );
        return Ok(WrittenPart {
            export: out,
            solved: None,
        });
    }
    let (part, built) = rebuilt
        .extrusions(key)
        .ok_or_else(|| Error::UnknownPart(key.clone()))?;
    let (part, built) = (part.as_ref(), built.as_ref());
    let write = |prefix: usize, why: &str| -> Result<WrittenPart> {
        let plan = lower::lower(model, part, built, prefix)?;
        let mut items = history_items(part, Some(&plan), why);
        // Only a verified repeat can supersede a pattern loss. Keep every
        // operation in a fixed prefix, even if a later pattern is editable.
        for loss in &losses {
            let retained = plan.features.iter().any(|(name, owner)| {
                name.as_str() == loss.item && matches!(owner, graph::Owner::Repeat(_))
            });
            if !retained {
                ensure!(prefix > 0, "untranslated {}", loss.reason);
                items.push(loss.clone());
            }
        }
        for (copy, owner) in &plan.features {
            if !matches!(owner, graph::Owner::Repeat(_)) {
                continue;
            }
            if let Some(step) = part
                .then
                .iter()
                .find(|s| s.name == *copy && matches!(s.work, Work::Pattern(_)))
            {
                items.push(evidence(
                    copy.as_str(),
                    "pattern",
                    feruscad_files::parametric::Origin::from(step.origin).into(),
                    Outcome::Translated,
                    "authored_cut_pattern",
                ));
                continue;
            }
            items.push(evidence(
                copy.as_str(),
                "pattern",
                Origin::Inferred,
                Outcome::Translated,
                "equal_profile_and_symbolic_spacing",
            ));
        }
        if prefix > 0 {
            items.push(evidence(
                key.as_str(),
                "support",
                Origin::Inferred,
                Outcome::Translated,
                "unique_box_faces",
            ));
            items.push(
                evidence(
                    key.as_str(),
                    "dependency",
                    Origin::Authored,
                    Outcome::Invalidated,
                    "fixed_base_dimensions",
                )
                .detail(why),
            );
        }
        items.extend(parameter_items(
            model,
            key,
            part,
            Some((&plan.solved, prefix)),
        )?);
        for (target, _) in plan.solved.equations() {
            if let formula::Name::Size(size) = target
                && !size.owner().is_step()
            {
                items.push(
                    evidence(
                        &size.to_string(),
                        "equation_handle",
                        Origin::Generated,
                        Outcome::Unsupported,
                        "sketch_dimension_handle_unknown",
                    )
                    .detail(
                        "Sketch dimension equation omits an unverified SOLIDWORKS dimension handle",
                    ),
                );
            }
        }
        let export = finish(&built.solid, Construction::History(&plan.solved), items)?;
        Ok(WrittenPart {
            export,
            solved: Some(plan.solved),
        })
    };
    let mut out = match write(0, "") {
        Ok(out) => out,
        Err(problem) => {
            let why = format!("{problem:#}");
            let lost = history_items(part, None, &why);
            if mode == HistoryMode::Strict {
                return Err(Error::StrictHistoryRefused {
                    part: key.clone(),
                    reasons: lost.into_iter().chain(losses).collect(),
                });
            }
            // a later pad must be inside the stored body, and replay needs at least one step after it
            let first = part
                .then
                .iter()
                .rposition(|s| matches!(s.work, Work::Pad { .. }))
                .map_or(1, |index| index + 2);
            let replay = (first..built.stage_count()).find_map(|n| write(n, &why).ok());
            if let Some(out) = replay {
                out
            } else {
                let mut out = write_solidworks_fixed(
                    key.as_str(),
                    &crate::parametric::boundary(part, &built.solid),
                    Placement::STILL,
                )?;
                out.transfers.extend(lost);
                out.transfers.extend(losses);
                out.transfers
                    .extend(parameter_items(model, key, part, None)?);
                WrittenPart {
                    export: out,
                    solved: None,
                }
            }
        }
    };
    crate::parametric::local_intent(
        model,
        planned,
        crate::ParametricTarget::Solidworks,
        &mut out.export.transfers,
    );
    Ok(out)
}

/// Write a single exact body at its world placement, without construction history
///
/// The name must be short ASCII text suitable for a document name. Refuses
/// unsupported boundaries, multiple bodies and incomplete partition readback
pub fn write_solidworks_fixed(
    name: &str,
    solid: &Solid,
    world: Placement,
) -> Result<SolidworksExport, Error> {
    let (placed, xb) = fixed_body(name, solid, world).map_err(encoding)?;
    finish(
        &placed,
        Construction::Fixed { name, xb: &xb },
        vec![
            evidence(
                name,
                "solid",
                Origin::Generated,
                Outcome::Preserved,
                "exact_fixed_body",
            ),
            evidence(
                name,
                "history",
                Origin::Generated,
                Outcome::Unsupported,
                "no_feature_history",
            ),
        ],
    )
}

fn fixed_body(name: &str, solid: &Solid, world: Placement) -> Result<(Solid, Vec<u8>)> {
    plain(name)?;
    let placed = solid.moved(world.map())?;
    ensure!(
        placed
            .topology()?
            .faces()
            .iter()
            .all(|f| f.is_exact() || f.spline().is_some()),
        "no exact surface for a face"
    );
    let painted = placed.painted();
    let model = ParasolidAssembly::part(name, &painted)?;
    let xb = write_parasolid_xb(&model, ParasolidSchema::V13006)?;
    ensure!(
        xb.report.intent.kept(Kept::Bodies) == 1,
        "expected one closed body"
    );
    Ok((placed, xb.data))
}

enum Construction<'a> {
    History(&'a graph::Solved),
    Fixed { name: &'a str, xb: &'a [u8] },
}

fn finish(
    expected: &Solid,
    construction: Construction<'_>,
    mut transfers: Vec<Transfer>,
) -> Result<SolidworksExport, Error> {
    let (streams, editability) = match construction {
        Construction::History(solved) => {
            let state = if solved.part().order.first() == Some(&graph::Owner::Imported) {
                CheckedIntermediateSolid
            } else {
                EditableHistory
            };
            (author::streams(solved).map_err(encoding)?, state)
        }
        Construction::Fixed { name, xb } => (
            author::imported(name, xb).map_err(encoding)?,
            CheckedFixedSolid,
        ),
    };
    let bytes = compound(&streams).map_err(encoding)?;
    verify::document(&bytes, &streams, expected, construction)
        .map_err(|e| Error::Readback(format!("{e:#}")))?;
    transfers.push(evidence(
        "Config-0-Partition",
        "solid",
        Origin::Generated,
        Outcome::Preserved,
        "closed_partition_readback",
    ));
    Ok(SolidworksExport {
        bytes,
        editability,
        transfers,
        native_validation: "0 native SOLIDWORKS runs — unverified in SOLIDWORKS",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use feruscad_files::parametric::{
        CardinalAxis, FirstFeature, FirstWork, Formula, ModelParts, Parameters, ParametricModel,
        PlannedBody, PlannedDirection, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint,
        PlannedRule, PlannedSketch, StepOrigin,
    };
    use feruscad_kernel::{PlaneName, v2};

    fn key(name: &str) -> Key {
        name.parse().unwrap()
    }

    fn rect_sketch() -> PlannedSketch {
        PlannedSketch::new(
            [
                ("a", 0., 0.),
                ("b", 20., 0.),
                ("c", 20., 12.),
                ("d", 0., 12.),
            ]
            .map(|(n, x, y)| PlannedPoint {
                name: key(n),
                near: v2(x, y),
            })
            .to_vec(),
            vec![
                PlannedRule::At {
                    point: key("a"),
                    x: Formula::mm(0.),
                    y: Formula::mm(0.),
                },
                PlannedRule::Horizontal {
                    a: key("a"),
                    b: key("b"),
                },
                PlannedRule::Vertical {
                    a: key("b"),
                    b: key("c"),
                },
                PlannedRule::Horizontal {
                    a: key("d"),
                    b: key("c"),
                },
                PlannedRule::Vertical {
                    a: key("a"),
                    b: key("d"),
                },
                PlannedRule::Distance {
                    a: key("a"),
                    b: key("b"),
                    length: Formula::mm(20.),
                },
                PlannedRule::Distance {
                    a: key("a"),
                    b: key("d"),
                    length: Formula::mm(12.),
                },
            ],
            PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
            vec![],
        )
        .unwrap()
    }

    #[test]
    fn refuses_multi_body_part_without_merging() {
        let pair = PlannedPart::of_bodies(
            key("pair"),
            PlannedBody {
                name: key("left"),
                first: FirstFeature {
                    name: key("stock"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::xy(),
                        sketch: rect_sketch(),
                        height: Formula::mm(6.),
                        origin: StepOrigin::Authored,
                    },
                },
                then: vec![],
            },
            vec![PlannedBody {
                name: key("right"),
                first: FirstFeature {
                    name: key("post"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::xy(),
                        sketch: rect_sketch(),
                        height: Formula::mm(10.),
                        origin: StepOrigin::Authored,
                    },
                },
                then: vec![],
            }],
        )
        .unwrap();
        let rebuilt = ParametricModel::new(
            key("multi"),
            ModelParts {
                parameters: Parameters::default(),
                parts: vec![pair],
                ..Default::default()
            },
        )
        .unwrap()
        .rebuild()
        .unwrap();

        let strict = write_solidworks(&rebuilt, &key("pair"), HistoryMode::Strict);
        assert!(matches!(
            strict,
            Err(Error::StrictHistoryRefused { ref reasons, .. })
                if reasons.iter().any(|t| t.property == "bodies" && t.reason == "multiple_bodies")
        ));
        let fixed = write_solidworks(&rebuilt, &key("pair"), HistoryMode::AllowFixed);
        assert!(matches!(fixed, Err(Error::Encoding(msg)) if msg.contains("left, right")));
    }

    #[test]
    fn strict_mode_refuses_non_xy_datum_planes() {
        for plane in [
            PlannedPlane::canonical(PlaneName::Xz),
            PlannedPlane::canonical(PlaneName::Yz),
            PlannedPlane::facing(
                [Formula::mm(0.), Formula::mm(5.), Formula::mm(0.)],
                PlannedDirection::Cardinal(CardinalAxis::PosY),
            ),
        ] {
            let part = PlannedPart::single(
                key("wall"),
                FirstFeature {
                    name: key("pad"),
                    work: FirstWork::Pad {
                        on: plane.clone(),
                        sketch: rect_sketch(),
                        height: Formula::mm(6.),
                        origin: StepOrigin::Authored,
                    },
                },
                vec![],
            );
            let rebuilt = ParametricModel::new(
                key("planes"),
                ModelParts {
                    parameters: Parameters::default(),
                    parts: vec![part],
                    ..Default::default()
                },
            )
            .unwrap()
            .rebuild()
            .unwrap();
            let strict = write_solidworks(&rebuilt, &key("wall"), HistoryMode::Strict);
            assert!(
                matches!(strict, Err(Error::StrictHistoryRefused { .. })),
                "expected strict refusal for {plane:?}, got {strict:?}"
            );
        }
    }
}
