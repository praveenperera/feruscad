//! Build the longest verified editable suffix of the selected part
use super::{
    NATIVE_STATUS,
    graph::{
        Body, Feature, FeatureId, Graph, Operation, Reach, Region, Ring, Sketch, SketchId,
        SweptEdge, Travel,
    },
    kernel,
    lower::Sizes,
    parameters::{Expression, Operator},
    part,
};
use crate::{ExactBody, Origin, Outcome, Transfer, step::Boundaries};
use eyre::{Result, WrapErr, bail, ensure, eyre};
use feruscad_files::{
    RoundFaces, StepChild, StepGroup, StepPart, StepSchema,
    parametric::{
        self, Depth, EdgeName, FirstWork, HistoryMode, Key, ModelParts, ParametricModel,
        PlannedFeature, PlannedPart, PlannedSketch, Rebuilt, RebuiltPart, Support, Work,
    },
    write_step,
};
use feruscad_kernel::{FacePart, Placement, PlaneName, Solid};
use std::{collections::BTreeMap, sync::Arc};

/// How much construction history the checked part contains
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InventorEditability {
    /// All construction steps have editable equivalents
    EditableHistory,
    /// A fixed prefix followed by one or more editable steps
    CheckedIntermediateSolid,
    /// Only the exact final solid
    CheckedFixedSolid,
}

/// A part read back from the finished compound file
#[derive(Debug)]
pub struct InventorExport {
    /// Complete IPT file
    pub bytes: Vec<u8>,
    /// Extent of editable construction history
    pub editability: InventorEditability,
    /// Parameter, sketch, feature, check and geometry evidence
    pub transfers: Vec<Transfer>,
    /// Status of Autodesk Inventor testing
    pub native_validation: &'static str,
    /// Solid reconstructed from the saved SAB, in part coordinates
    pub solid: Arc<Solid>,
    /// Checked driving lengths from the Inventor parameter table, in millimetres
    pub lengths_mm: BTreeMap<String, f64>,
}

/// Why no IPT was produced
#[derive(Debug, thiserror::Error)]
pub enum InventorExportError {
    /// The selection names no part definition
    #[error("no part named {0}")]
    UnknownPart(Key),
    /// At least one construction step cannot remain editable
    #[error("strict Inventor history refused for {part}")]
    StrictHistoryRefused {
        /// Selected definition
        part: Key,
        /// Affected items and causes
        reasons: Vec<Transfer>,
    },
    /// Exact encoding or verification failed
    #[error("cannot produce a checked Inventor solid: {0}")]
    Solid(String),
}

fn note(
    key: &Key,
    property: &'static str,
    origin: Origin,
    outcome: Outcome,
    reason: &'static str,
) -> Transfer {
    Transfer {
        origin,
        ..Transfer::imported(key.as_str(), property, outcome, reason)
    }
}
fn origin(source: parametric::Origin) -> Origin {
    match source {
        parametric::Origin::Authored => Origin::Authored,
        parametric::Origin::Generated => Origin::Generated,
        parametric::Origin::Inferred => Origin::Inferred,
        parametric::Origin::Imported => Origin::Imported,
    }
}

// use the existing analytic STEP bridge to recover trims that Solid does not expose
struct Stage {
    source: Arc<Solid>,
    boundary: Boundaries,
}
impl Stage {
    fn new(source: Arc<Solid>) -> Result<Self> {
        let shape = source.painted();
        let group = StepGroup {
            name: "part".parse()?,
            children: vec![StepChild::Part(StepPart {
                name: "solid".parse()?,
                shape: &shape,
                places: vec![Placement::STILL],
            })],
        };
        let step = write_step(&group, RoundFaces::Exact, StepSchema::Ap242)?;
        ensure!(step.curved.facets == 0, "STEP required faceted surfaces");
        let stage = Self {
            source,
            boundary: Boundaries::new(step.into_text().into_bytes(), 0),
        };
        let body = stage.body()?;
        super::supported(body)?;
        crate::exact::check_volume(&stage.source, &body.solid, 0.05)?;
        Ok(stage)
    }
    fn body(&self) -> Result<&ExactBody> {
        Ok(self.boundary.for_solid(&self.source)?)
    }
}

struct Plan<'a> {
    part: &'a PlannedPart,
    rebuilt: &'a RebuiltPart,
    graph: Graph,
    sizes: Sizes<'a>,
    prior: Vec<Stage>,
    transfers: Vec<Transfer>,
}

impl Plan<'_> {
    fn lower(
        &mut self,
        model: &ParametricModel,
        steps: &[(&Key, parametric::Origin)],
        fixed: usize,
    ) -> Result<(), Box<Transfer>> {
        for (name, _) in model.parameters().formulas() {
            let id = match self.sizes.take(name) {
                Ok(id) => id,
                Err(error) => {
                    let reason = note(
                        name,
                        "parameter",
                        Origin::Authored,
                        Outcome::Unsupported,
                        "unsupported_equation",
                    )
                    .detail(format!("{error:#}"));
                    if fixed == 0 {
                        return Err(Box::new(reason));
                    }
                    // a later feature that needs this equation must resolve it again
                    self.transfers.push(reason);
                    continue;
                }
            };
            self.transfers.push(
                note(
                    name,
                    "parameter",
                    Origin::Authored,
                    Outcome::Translated,
                    "equation",
                )
                .detail(&self.sizes.own.list()[id.0].name),
            );
        }
        for (index, &(name, source)) in steps.iter().enumerate().skip(fixed) {
            let why = self.append(index).map_err(|error| {
                Box::new(
                    note(
                        name,
                        "feature",
                        origin(source),
                        Outcome::Unsupported,
                        "history_unavailable",
                    )
                    .detail(format!("{error:#}")),
                )
            })?;
            if model.sketch_id(&self.part.name, name).is_some() {
                self.transfers.push(note(
                    name,
                    "sketch",
                    origin(source),
                    Outcome::Translated,
                    "solved_constraints",
                ));
            }
            if fixed > 0 {
                self.transfers.push(
                    note(
                        name,
                        "support",
                        Origin::Inferred,
                        Outcome::Translated,
                        "unique_replay",
                    )
                    .detail("Replayed after checking the preceding solid and each required face"),
                );
            }
            self.transfers.push(note(
                name,
                "feature",
                origin(source),
                Outcome::Translated,
                why,
            ));
        }
        self.graph.sizes = std::mem::take(&mut self.sizes.own);
        Ok(())
    }

    fn append(&mut self, index: usize) -> Result<&'static str> {
        if index == 0 {
            return self.first();
        }
        let before = self.prefix(index, &[])?;
        self.prior
            .push(Stage::new(before).wrap_err("cannot encode preceding state")?);
        self.step(index, &self.part.then[index - 1])
    }

    // intermediate stages are private to the files crate. Rebuild just the selected prefix
    fn prefix(&self, count: usize, extra: &[PlannedFeature]) -> Result<Arc<Solid>> {
        let mut part = self.part.clone();
        part.then.truncate(count - 1);
        part.then.extend_from_slice(extra);
        let model = ParametricModel::new(
            part.name.clone(),
            ModelParts {
                parts: vec![part],
                parameters: self.sizes.source.clone(),
                ..Default::default()
            },
        )?;
        Ok(model.rebuild()?.parts()[0].solid.clone())
    }

    fn edge(&self, EdgeName([a, b]): &EdgeName) -> Result<SweptEdge> {
        ensure!(
            a.feature_name() == b.feature_name(),
            "different edge makers"
        );
        let maker = self
            .graph
            .features
            .iter()
            .position(|f| f.name == a.feature_name())
            .ok_or_else(|| eyre!("edge maker is fixed"))?;
        let Operation::Extrude { sketch, region, .. } = &self.graph.features[maker].operation
        else {
            bail!("edge maker is not an extrusion")
        };
        let Ring::Lines(lines) = &region.outer else {
            bail!("no upright sides")
        };
        ensure!(region.inner.is_empty(), "ambiguous side numbering");
        let side = |face: FacePart| match face {
            FacePart::Side { n, of } if of == lines.len() && n < of => Ok(lines[n]),
            _ => bail!("only upright extrusion edges have stable selectors"),
        };
        let (a, b) = (side(a.selection())?, side(b.selection())?);
        let drawing = &self.graph.sketches[sketch.0];
        let ((a0, a1), (b0, b1)) = (drawing.lines[a.0], drawing.lines[b.0]);
        let (corner, lines) = if a1 == b0 {
            (a1, [b, a])
        } else if b1 == a0 {
            (b1, [a, b])
        } else {
            bail!("no unique common corner")
        };
        Ok(SweptEdge {
            feature: FeatureId(maker),
            corner,
            lines,
        })
    }

    fn draw(&mut self, name: &Key, plan: &PlannedSketch) -> Result<(Sketch, Region)> {
        let state = self
            .rebuilt
            .sketches
            .iter()
            .find(|s| s.feature == *name)
            .ok_or_else(|| eyre!("missing solved sketch"))?;
        self.sizes.draw(name, plan, state)
    }
    fn extrude(&mut self, name: &str, sketch: Sketch, region: Region, travel: Travel, body: Body) {
        let id = SketchId(self.graph.sketches.len());
        self.graph.sketches.push(sketch);
        self.graph.features.push(Feature {
            name: name.into(),
            operation: Operation::Extrude {
                sketch: id,
                region,
                travel,
                body,
            },
        });
    }
    fn first(&mut self) -> Result<&'static str> {
        let first = &self.part.first;
        let FirstWork::Pad {
            on, sketch, height, ..
        } = &first.work
        else {
            bail!("imported body has no construction steps")
        };
        ensure!(
            *on == PlaneName::Xy,
            "only XY pads have a supported sketch frame"
        );
        let (drawing, region) = self.draw(&first.name, sketch)?;
        let h = self
            .sizes
            .size(&format!("{}_height", first.name), height, |v| v)?;
        self.extrude(
            first.name.as_str(),
            drawing,
            region,
            Travel::Up,
            Body::New(h),
        );
        Ok("new_extrusion")
    }
    fn fixed_support(&self, face: &feruscad_kernel::FaceName) -> bool {
        self.graph.fixed_base
            && !self
                .graph
                .features
                .iter()
                .any(|f| f.name == face.feature_name())
    }
    fn fixed_level(&self, name: &Key) -> Result<f64> {
        let plane = self
            .rebuilt
            .sketches
            .iter()
            .find(|s| s.feature == *name)
            .ok_or_else(|| eyre!("missing sketch"))?
            .plane;
        ensure!(plane.normal().vector().z > 0., "unsupported boss direction");
        Ok(plane.origin().z)
    }
    fn equivalent(&self, index: usize, steps: &[PlannedFeature]) -> Result<()> {
        let replay = self.prefix(index, steps)?;
        let target = self.prefix(index + 1, &[])?;
        ensure!(
            crate::exact::matches(&target.topology()?, &replay.topology()?)?,
            "grounded extrusion would change the boundary"
        );
        crate::exact::check_volume(&target, &replay, 1e-6)?;
        // two sweeps can place the seam of a complete circle at different
        // angles. Compare analytic extrema in addition to the incident surfaces
        // and the vertices of each open edge
        let bounds = |s| -> Result<_> {
            let stage = Stage::new(s)?;
            Ok(kernel::encode(stage.body()?, Placement::STILL)?.edges)
        };
        let mut remaining = bounds(replay)?;
        for edge in bounds(target)? {
            let same = remaining.iter().position(|other| {
                edge.iter()
                    .flatten()
                    .zip(other.iter().flatten())
                    .all(|(a, b)| (a - b).abs() < 1e-6)
            });
            remaining
                .swap_remove(same.ok_or_else(|| eyre!("grounded extrusion would change trims"))?);
        }
        ensure!(remaining.is_empty(), "grounded extrusion has extra trims");
        Ok(())
    }
    fn step(&mut self, index: usize, step: &PlannedFeature) -> Result<&'static str> {
        let name = &step.name;
        let before = self
            .prior
            .last()
            .expect("step has a preceding state")
            .source
            .clone();
        let topology = before.topology()?;
        for face in step.faces() {
            topology.named_face(face)?;
        }
        match &step.work {
            Work::Round {
                edges,
                radius: size,
            }
            | Work::Chamfer { edges, size } => {
                let edges = edges
                    .iter()
                    .map(|edge| {
                        let [a, b] = &edge.0;
                        let found = topology
                            .edges_between(topology.named_face(a)?, topology.named_face(b)?)?
                            .one()?;
                        let selected = self.edge(edge)?;
                        let sketch = self.graph.features[selected.feature.0]
                            .operation
                            .sketch()
                            .ok_or_else(|| eyre!("no edge sketch"))?;
                        let [x, y] = self.graph.sketches[sketch.0].points[selected.corner.0];
                        ensure!(
                            [found.start(), found.end()]
                                .iter()
                                .all(|p| (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6),
                            "edge does not match its sketch corner"
                        );
                        Ok(selected)
                    })
                    .collect::<Result<Vec<_>>>()?;
                let radius = self.sizes.size(&format!("{name}_size"), size, |v| v)?;
                let (operation, why) = if matches!(&step.work, Work::Round { .. }) {
                    (Operation::Fillet { edges, radius }, "named_fillet")
                } else {
                    (
                        Operation::Chamfer {
                            edges,
                            size: radius,
                        },
                        "named_chamfer",
                    )
                };
                self.graph.features.push(Feature {
                    name: name.to_string(),
                    operation,
                });
                Ok(why)
            }
            Work::Pad { on, sketch, height } => {
                let (mut drawing, region) = self.draw(name, sketch)?;
                let mut total = height.clone();
                if let Support::Face(face) = on {
                    if self.fixed_support(face) {
                        drawing.z = self.fixed_level(name)?;
                    } else {
                        let FirstWork::Pad { height: base, .. } = &self.part.first.work else {
                            bail!("unbound boss support")
                        };
                        ensure!(
                            *face
                                == feruscad_kernel::FaceName::feature(
                                    self.part.first.name.as_str()
                                )
                                .end(),
                            "unbound boss support"
                        );
                        total = base.clone() + total;
                        let grounded = PlannedFeature {
                            name: name.clone(),
                            origin: step.origin,
                            work: Work::Pad {
                                on: Support::Plane(PlaneName::Xy),
                                sketch: sketch.clone(),
                                height: total.clone(),
                            },
                        };
                        self.equivalent(index, &[grounded])?;
                    }
                }
                let h = self.sizes.size(&format!("{name}_height"), &total, |v| v)?;
                self.extrude(name.as_str(), drawing, region, Travel::Up, Body::Join(h));
                Ok("joined_extrusion")
            }
            Work::Pocket { on, sketch, depth } => {
                let state = self
                    .rebuilt
                    .sketches
                    .iter()
                    .find(|s| s.feature == *name)
                    .ok_or_else(|| eyre!("missing pocket sketch"))?;
                let z = state.plane.origin().z;
                let up = state.plane.normal().vector().z > 0.;
                let travel = if up == matches!(depth, Depth::AlongNormal(_)) {
                    Travel::Up
                } else {
                    Travel::Down
                };
                let bounds = before.bounds();
                let (mut drawing, region) = self.draw(name, sketch)?;
                if *depth == Depth::Through {
                    let travel = if up && (bounds.high.z - z).abs() < 1e-6 && bounds.low.z >= -1e-6
                    {
                        Travel::Up
                    } else if z == 0. {
                        travel
                    } else {
                        bail!("through cut does not start at the outer face")
                    };
                    if travel == Travel::Up
                        && region.inner.is_empty()
                        && matches!(region.outer, Ring::Circle(_))
                    {
                        let circle = drawing.circles.remove(0);
                        let diameter = self.sizes.add(
                            &format!("{name}_diameter"),
                            Expression::pair(
                                Operator::Times,
                                Expression::Number(2.),
                                Expression::Parameter(circle.radius),
                            ),
                        )?;
                        let sketch = SketchId(self.graph.sketches.len());
                        self.graph.sketches.push(drawing);
                        self.graph.features.push(Feature {
                            name: name.to_string(),
                            operation: Operation::Hole {
                                sketch,
                                center: circle.center,
                                diameter,
                            },
                        });
                    } else {
                        self.extrude(
                            name.as_str(),
                            drawing,
                            region,
                            travel,
                            Body::Cut(Reach::Through),
                        );
                    }
                    return Ok("through_all");
                }
                let (Depth::Blind(depth) | Depth::AlongNormal(depth)) = depth else {
                    unreachable!()
                };
                let length = self.sizes.size(&format!("{name}_depth"), depth, |v| v)?;
                if z == 0. || matches!(on,Support::Face(face) if self.fixed_support(face)) {
                    drawing.z = z;
                    self.extrude(
                        name.as_str(),
                        drawing,
                        region,
                        travel,
                        Body::Cut(Reach::Length(length)),
                    );
                    return Ok("blind_cut");
                }
                let FirstWork::Pad { height, .. } = &self.part.first.work else {
                    bail!("no editable top support")
                };
                let top = feruscad_kernel::FaceName::feature(self.part.first.name.as_str()).end();
                ensure!(
                    !self.graph.fixed_base
                        && on == &Support::Face(top)
                        && travel == Travel::Down
                        && bounds.low.z >= -1e-6
                        && (bounds.high.z - z).abs() < 1e-6,
                    "unbound pocket support"
                );
                // a numeric transform on the upper face would go stale. Cut the column
                // and join its floor from XY, only if that exactly reproduces this stage
                let floor = height.clone() - depth.clone();
                ensure!(
                    self.sizes.source.value_of(&floor)?.value > 0.,
                    "blind depth exceeds stock"
                );
                let through = PlannedFeature {
                    name: name.clone(),
                    origin: step.origin,
                    work: Work::Pocket {
                        on: on.clone(),
                        sketch: sketch.clone(),
                        depth: Depth::Through,
                    },
                };
                let fill = PlannedFeature {
                    name: format!("{name}_floor").parse()?,
                    origin: step.origin,
                    work: Work::Pad {
                        on: Support::Plane(PlaneName::Xy),
                        sketch: sketch.clone(),
                        height: floor,
                    },
                };
                ensure!(
                    self.part.first.name != fill.name
                        && self.part.then.iter().all(|step| step.name != fill.name),
                    "generated floor name already in use"
                );
                let cut = self.prefix(index, std::slice::from_ref(&through))?;
                self.equivalent(index, &[through, fill.clone()])?;
                let h = self
                    .sizes
                    .size(&format!("{name}_floor_height"), height, |v| {
                        Expression::pair(Operator::Minus, v, Expression::Parameter(length))
                    })?;
                self.extrude(
                    name.as_str(),
                    drawing.clone(),
                    region.clone(),
                    Travel::Up,
                    Body::Cut(Reach::Through),
                );
                self.prior.push(Stage::new(cut)?);
                drawing.name = format!("{}_sketch", fill.name);
                self.extrude(
                    fill.name.as_str(),
                    drawing,
                    region,
                    Travel::Up,
                    Body::Join(h),
                );
                Ok("blind_depth_by_linked_floor")
            }
        }
    }
}

/// Export one rebuilt definition in part coordinates, without assembly placements
///
/// Strict mode requires editable construction. AllowFixed tries progressively
/// shorter histories and reports each lost dependency. A blind cut from the
/// stock top uses a through cut and a floor driven by stock height minus depth.
/// Requirements remain FerusCAD checks and cannot certify an Inventor rebuild
pub fn export_inventor(
    rebuilt: &Rebuilt,
    key: &Key,
    mode: HistoryMode,
) -> Result<InventorExport, InventorExportError> {
    let part = rebuilt
        .model()
        .parts()
        .iter()
        .find(|p| p.name == *key)
        .ok_or_else(|| InventorExportError::UnknownPart(key.clone()))?;
    let built = rebuilt.part(key).expect("rebuilt definition");
    let failure = |err: eyre::Report| InventorExportError::Solid(format!("{err:#}"));
    let stage = Stage::new(built.solid.clone()).map_err(|err| match mode {
        HistoryMode::Strict => InventorExportError::StrictHistoryRefused {
            part: key.clone(),
            reasons: vec![
                note(
                    key,
                    "geometry",
                    Origin::Generated,
                    Outcome::Unsupported,
                    "unsupported_exact_solid",
                )
                .detail(format!("{err:#}")),
            ],
        },
        HistoryMode::AllowFixed => failure(err),
    })?;
    let last = stage.body().map_err(failure)?;
    let steps: Vec<_> = std::iter::once((&part.first.name, part.first.origin()))
        .chain(part.then.iter().map(|s| (&s.name, s.origin.into())))
        .collect();
    let mut reasons = vec![];
    for fixed in 0..=steps.len() {
        feruscad_kernel::check_budget().map_err(|e| failure(e.into()))?;
        let mut plan = Plan {
            part,
            rebuilt: built,
            graph: Graph {
                fixed_base: fixed > 0,
                ..Default::default()
            },
            sizes: Sizes::new(rebuilt.model().parameters()),
            prior: vec![],
            transfers: vec![],
        };
        if fixed < steps.len()
            && let Err(reason) = plan.lower(rebuilt.model(), &steps, fixed)
        {
            if !reasons
                .iter()
                .any(|r: &Transfer| r.item == reason.item && r.property == reason.property)
            {
                reasons.push(*reason);
            }
            if mode == HistoryMode::Strict {
                return Err(InventorExportError::StrictHistoryRefused {
                    part: key.clone(),
                    reasons,
                });
            }
            continue;
        }
        let prior = plan
            .prior
            .iter()
            .map(Stage::body)
            .collect::<Result<Vec<_>>>()
            .map_err(failure)?;
        let editability = if fixed == steps.len() {
            InventorEditability::CheckedFixedSolid
        } else if fixed == 0 {
            InventorEditability::EditableHistory
        } else {
            InventorEditability::CheckedIntermediateSolid
        };
        let bytes = match editability {
            InventorEditability::CheckedFixedSolid => {
                super::write_body(last, Placement::STILL, key.as_str()).map_err(failure)?
            }
            InventorEditability::EditableHistory
            | InventorEditability::CheckedIntermediateSolid => {
                let encoded = part::assemble(
                    &plan.graph,
                    key.as_str(),
                    "FerusCAD feature history",
                    |sources| kernel::timeline(&plan.graph, sources, &prior, last),
                );
                match encoded {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        reasons.push(
                            note(
                                key,
                                "history",
                                Origin::Generated,
                                Outcome::Unsupported,
                                "history_encoding",
                            )
                            .detail(format!("{error:#}")),
                        );
                        if mode == HistoryMode::Strict {
                            return Err(InventorExportError::StrictHistoryRefused {
                                part: key.clone(),
                                reasons,
                            });
                        }
                        continue;
                    }
                }
            }
        };
        let (saved, lengths_mm) =
            super::readback::checked(&bytes, &plan.graph, &prior).map_err(failure)?;
        super::verify_body(last, &saved, Placement::STILL).map_err(failure)?;
        let mut transfers = plan.transfers;
        for reason in reasons {
            if !transfers.iter().any(|t| {
                t.item == reason.item
                    && t.property == reason.property
                    && t.outcome == reason.outcome
            }) {
                transfers.push(reason);
            }
        }
        for &(name, source) in &steps[..fixed] {
            for property in ["feature", "sketch"] {
                if property == "sketch" && rebuilt.model().sketch_id(key, name).is_none() {
                    continue;
                }
                transfers.push(
                    note(
                        name,
                        property,
                        origin(source),
                        Outcome::Invalidated,
                        "fixed_construction",
                    )
                    .detail("The checked solid replaces this step and its driving dependencies"),
                );
            }
        }
        if fixed > 0 {
            for (name, _) in rebuilt.model().parameters().formulas() {
                let affected = rebuilt
                    .model()
                    .affected_by(name)
                    .map_err(|e| failure(e.into()))?;
                for (owner, feature) in affected.features {
                    if owner == *key && steps[..fixed].iter().any(|(step, _)| **step == feature) {
                        transfers.push(
                            note(
                                &feature,
                                "dependency",
                                Origin::Authored,
                                Outcome::Invalidated,
                                "fixed_driver",
                            )
                            .detail(name.as_str()),
                        );
                    }
                }
                if fixed != steps.len() {
                    continue;
                }
                transfers.push(note(
                    name,
                    "parameter",
                    Origin::Authored,
                    Outcome::Invalidated,
                    "fixed_solid",
                ));
            }
        }
        for (requirement, status) in rebuilt.model().requirements() {
            transfers.push(
                note(
                    &requirement.name,
                    "requirement",
                    Origin::Authored,
                    Outcome::Unsupported,
                    "feruscad_check_only",
                )
                .detail(status.as_str()),
            );
        }
        transfers.push(note(
            key,
            "geometry",
            Origin::Generated,
            Outcome::Translated,
            "verified_exact_sab",
        ));
        let [_, validation] = super::notices(Outcome::Translated);
        transfers.push(validation);
        return Ok(InventorExport {
            bytes,
            editability,
            transfers,
            native_validation: NATIVE_STATUS,
            solid: saved.solid,
            lengths_mm,
        });
    }
    unreachable!("the last attempt returns a fixed solid or an error")
}
