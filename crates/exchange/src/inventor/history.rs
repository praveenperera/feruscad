//! Build the longest verified editable suffix of the selected part
use super::{
    NATIVE_STATUS,
    graph::{
        Body, Feature, FeatureId, Graph, Operation, Reach, Region, Ring, Sketch, SketchId,
        SweptEdge, Travel,
    },
    kernel,
    lower::{Sizes, UnsupportedParameter},
    parameters::{Expression, Operator},
    part,
};
use crate::{ExactBody, Origin, Outcome, Transfer, step::Boundaries};
use eyre::{Result, WrapErr, bail, ensure, eyre};
use feruscad_files::{
    RoundFaces, StepChild, StepGroup, StepPart, StepSchema,
    parametric::{
        self, Depth, EdgeName, FirstWork, HistoryMode, Key, PlannedBody, PlannedFeature,
        PlannedPlane, PlannedSketch, Rebuilt, RebuiltBody, Support, Work,
    },
    write_step,
};
use feruscad_kernel::{FaceName, FacePart, Placement, PlaneName, Solid};
use std::{cell::OnceCell, collections::BTreeMap, sync::Arc};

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
    ///
    /// Face counts cover the final body after tag verification. A fixed face
    /// has no editable maker. Free sketch coordinates retain their solved values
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
        /// Blocking reasons found before export stopped at the first failure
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

// use the existing analytic STEP bridge to recover trims that Solid does not expose
struct Stage {
    source: Arc<Solid>,
    restored: Option<Solid>,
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
        // Adjacent modeling faces can share a spline. The STEP writer unites
        // them, so compare the SAB trims to the recovered boundary topology.
        let restored = if source
            .face_numbers()
            .iter()
            .any(|&id| source.smooth_patch(id).is_some())
        {
            let read = feruscad_files::read_step(step.text().as_bytes(), Default::default())?;
            let mut solids = read.solids()?;
            ensure!(solids.len() == 1, "expected a single spline body");
            crate::brep::check_surfaces(&source, solids.iter())?;
            solids.pop()
        } else {
            None
        };
        Ok(Self {
            source,
            restored,
            boundary: Boundaries::new(step.into_text().into_bytes(), 0),
        })
    }
    fn body(&self) -> Result<&ExactBody> {
        let body = self
            .boundary
            .for_solid(self.restored.as_ref().unwrap_or(&self.source))?;
        super::supported(body)?;
        crate::exact::check_volume(&self.source, &body.solid, 0.05)?;
        Ok(body)
    }
}

fn require_unoffset_xy(plane: &PlannedPlane) -> Result<()> {
    let PlannedPlane::Canonical {
        plane: PlaneName::Xy,
        offset,
    } = plane
    else {
        bail!("only XY datum planes have a supported sketch frame");
    };
    ensure!(offset.is_none(), "offset sketch plane");
    Ok(())
}

fn stock_ceiling(model: &parametric::ParametricModel, part: &PlannedBody) -> Option<f64> {
    let FirstWork::Pad {
        on:
            PlannedPlane::Canonical {
                plane: PlaneName::Xy,
                offset: None,
            },
        height,
        ..
    } = &part.first.work
    else {
        return None;
    };
    model.required_ceiling(height)
}

struct Plan<'a> {
    part: &'a PlannedBody,
    rebuilt: &'a RebuiltBody,
    graph: Graph,
    sizes: Sizes<'a>,
    ceiling: Option<f64>,
    transfers: Vec<Transfer>,
}

#[derive(Debug, thiserror::Error)]
enum PlaneUse {
    #[error(
        "A grounded XY column could fill overlapping cuts after a size edit. The sketch needs a fixed support plane"
    )]
    Sketch,
    #[error(
        "A through cut from XY could remove material above the support face after a pad height edit"
    )]
    Through,
}

#[derive(Debug, thiserror::Error)]
#[error("{usage}")]
struct MovingPlane {
    through: usize,
    usage: PlaneUse,
}

struct Refusal {
    reason: Transfer,
    retry: usize,
}

impl Plan<'_> {
    fn lower(
        &mut self,
        steps: &[(&Key, parametric::Origin)],
        fixed: usize,
    ) -> Result<(), Box<Refusal>> {
        for (index, &(name, source)) in steps.iter().enumerate().skip(fixed) {
            let result = if index == 0 {
                self.first()
            } else {
                self.step(index, &self.part.then[index - 1])
            };
            let why = result.map_err(|error| {
                let (reason, retry) = if let Some(plane) = error.downcast_ref::<MovingPlane>() {
                    // retain this feature once its support belongs to the fixed prefix
                    (
                        note(
                            name,
                            "support",
                            Origin::Inferred,
                            Outcome::Approximated,
                            "moving_plane_required",
                        ),
                        plane.through,
                    )
                } else if let Some(UnsupportedParameter(parameter)) = error.downcast_ref() {
                    (
                        note(
                            parameter,
                            "parameter",
                            Origin::Authored,
                            Outcome::Unsupported,
                            "unsupported_equation",
                        ),
                        index + 1,
                    )
                } else {
                    (
                        note(
                            name,
                            "feature",
                            source.into(),
                            Outcome::Unsupported,
                            "history_unavailable",
                        ),
                        index + 1,
                    )
                };
                Box::new(Refusal {
                    reason: reason.detail(format!("{error:#}")),
                    retry,
                })
            })?;
            if let Some(state) = self.rebuilt.sketches.iter().find(|s| s.feature == *name) {
                let sketch = if state.freedom == 0 {
                    note(
                        name,
                        "sketch",
                        source.into(),
                        Outcome::Translated,
                        "solved_constraints",
                    )
                } else {
                    note(
                        name,
                        "sketch",
                        source.into(),
                        Outcome::Translated,
                        "under_constrained",
                    )
                    .detail(format!("Free degrees of freedom: {}", state.freedom))
                };
                self.transfers.push(sketch);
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
                source.into(),
                Outcome::Translated,
                why,
            ));
        }
        self.graph.sizes = std::mem::take(&mut self.sizes.own);
        self.graph.reserved = self
            .sizes
            .source
            .formulas()
            .iter()
            .map(|(name, _)| name.as_str().to_owned())
            .collect();
        Ok(())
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
            FacePart::Side { n, of } if of == lines.len() => lines
                .iter()
                .find(|side| side.index == n)
                .map(|side| side.line)
                .ok_or_else(|| eyre!("missing extrusion side")),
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
            bail!(match first.work {
                FirstWork::Mechanical(_) => "mechanical primitive requires a fixed base",
                FirstWork::Shape(_) => "authored shape requires a fixed base",
                _ => "imported body has no construction steps",
            })
        };
        if self.sizes.source.value_of(height)?.value < 0. {
            bail!("negative pad height is unsupported");
        }
        require_unoffset_xy(on)?;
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
    fn require_fixed(&self, face: &FaceName, usage: PlaneUse) -> Result<()> {
        let features = &self.graph.features;
        let maker = features.iter().position(|f| f.name == face.feature_name());
        let last = match usage {
            PlaneUse::Sketch => maker,
            PlaneUse::Through => {
                // a cut from XY follows a single pad's top, but another pad
                // or a taller fixed base can stand above it after a height edit
                let other = features.iter().rposition(|f| {
                    f.name != face.feature_name()
                        && matches!(
                            f.operation,
                            Operation::Extrude {
                                body: Body::New(_) | Body::Join(_),
                                ..
                            }
                        )
                });
                let base_rises_above = maker.is_some_and(|index| {
                    if !self.graph.has_base() {
                        return false;
                    }
                    let Some(base) = self.rebuilt.stage_solid(self.graph.fixed_steps - 1) else {
                        return true;
                    };
                    match &features[index].operation {
                        Operation::Extrude {
                            sketch,
                            travel: Travel::Up,
                            body: Body::New(_) | Body::Join(_),
                            ..
                        } => base.bounds().high.z > self.graph.level(*sketch) + 1e-6,
                        _ => true,
                    }
                });
                if other.is_none() && !base_rises_above {
                    return Ok(());
                }
                maker.max(other)
            }
        };
        if let Some(index) = last {
            bail!(MovingPlane {
                through: self.graph.fixed_steps + index + 1,
                usage,
            });
        }
        ensure!(self.graph.has_base(), "missing support for {face}");
        Ok(())
    }
    // a fixed plane at the highest permitted stock level gives a downward
    // extrusion an editable floor without filling material from earlier cuts
    fn top_cut(
        &mut self,
        name: &Key,
        face: &FaceName,
        depth: &parametric::Formula,
        mut drawing: Sketch,
        region: Region,
    ) -> Result<()> {
        let Some(Feature {
            operation:
                Operation::Extrude {
                    body: Body::New(stock),
                    ..
                },
            ..
        }) = self.graph.features.first()
        else {
            bail!("no stock extrusion")
        };
        let Some(ceiling) = self.ceiling.filter(|_| {
            *face == FaceName::feature(self.part.first.name.as_str()).end()
                && !self.graph.features.iter().any(|f| {
                    matches!(
                        f.operation,
                        Operation::Extrude {
                            body: Body::Join(_),
                            ..
                        }
                    )
                })
        }) else {
            self.require_fixed(face, PlaneUse::Sketch)?;
            bail!("no upper bound for moving stock")
        };
        drawing.z = ceiling;
        let depth = self.sizes.size(&format!("{name}_depth"), depth, |v| v)?;
        let travel = self.sizes.add(
            &format!("{name}_travel"),
            Expression::pair(
                Operator::Plus,
                Expression::pair(
                    Operator::Minus,
                    Expression::Length(ceiling),
                    Expression::Parameter(*stock),
                ),
                Expression::Parameter(depth),
            ),
        )?;
        self.extrude(
            name.as_str(),
            drawing,
            region,
            Travel::Down,
            Body::Cut(Reach::Length(travel)),
        );
        self.transfers.push(note(name, "support", Origin::Generated, Outcome::Translated, "bounded_top_cut")
            .detail(format!("Cut from Z = {ceiling} mm to stock height minus depth. Keep stock height within its declared bound")));
        Ok(())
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
    fn step(&mut self, index: usize, step: &PlannedFeature) -> Result<&'static str> {
        let name = &step.name;
        let before = self
            .rebuilt
            .stage_solid(index - 1)
            .ok_or_else(|| eyre!("missing preceding stage"))?;
        let topology = before.topology()?;
        for face in step.faces() {
            topology.named_face(face)?;
        }
        match &step.work {
            Work::Move(feruscad_files::parametric::PlannedTransform::ShapeOp(_)) => {
                bail!("shape operations are unsupported")
            }
            Work::Move(_) => bail!("rigid motion is unsupported"),
            Work::Pattern(_) => bail!("pattern history is unsupported"),
            Work::Boolean { op, .. } => bail!("{}", op.extrusion_limit()),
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
                if self.sizes.source.value_of(height)?.value < 0. {
                    bail!("negative pad height is unsupported");
                }
                match on {
                    Support::Plane(plane) => require_unoffset_xy(plane)?,
                    Support::FaceOffset { .. } => bail!("offset sketch plane"),
                    Support::Face(_) => {}
                }
                let (mut drawing, region) = self.draw(name, sketch)?;
                if let Support::Face(face) = on {
                    self.require_fixed(face, PlaneUse::Sketch)?;
                    drawing.z = self.fixed_level(name)?;
                }
                let h = self.sizes.size(&format!("{name}_height"), height, |v| v)?;
                self.extrude(name.as_str(), drawing, region, Travel::Up, Body::Join(h));
                Ok("joined_extrusion")
            }
            Work::Pocket { on, sketch, depth } => {
                match on {
                    Support::Plane(plane) => require_unoffset_xy(plane)?,
                    Support::FaceOffset { .. } => bail!("offset sketch plane"),
                    Support::Face(_) => {}
                }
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
                        if let Support::Face(face) = on {
                            self.require_fixed(face, PlaneUse::Through)?;
                        }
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
                if let (Support::Face(face), Depth::Blind(depth)) = (on, depth)
                    && up
                    && !self.graph.has_base()
                {
                    self.top_cut(name, face, depth, drawing, region)?;
                    return Ok("blind_cut");
                }
                let (Depth::Blind(depth) | Depth::AlongNormal(depth)) = depth else {
                    bail!("drill requires a matching pocket")
                };
                let length = self.sizes.size(&format!("{name}_depth"), depth, |v| v)?;
                if let Support::Face(face) = on
                    && !(z == 0.
                        && face == &FaceName::feature(self.part.first.name.as_str()).start())
                {
                    self.require_fixed(face, PlaneUse::Sketch)?;
                }
                drawing.z = z;
                self.extrude(
                    name.as_str(),
                    drawing,
                    region,
                    travel,
                    Body::Cut(Reach::Length(length)),
                );
                Ok("blind_cut")
            }
        }
    }
}

/// Export one rebuilt definition in part coordinates, without assembly placements
///
/// Strict mode requires editable construction. AllowFixed fixes the shortest
/// verified prefix and reports lost dependencies. A top-face boss or unbounded blind cut
/// fixes the support's maker. A through cut from that face also fixes any
/// other pad that could rise above it, or the support pad itself when a fixed
/// base rises above its sketch plane. Later independent steps can stay editable.
/// Requirements remain FerusCAD checks and cannot certify an Inventor rebuild
pub fn export_inventor(
    rebuilt: &Rebuilt,
    key: &Key,
    mode: HistoryMode,
) -> Result<InventorExport, InventorExportError> {
    let planned = rebuilt
        .model()
        .part(key)
        .ok_or_else(|| InventorExportError::UnknownPart(key.clone()))?;
    let mut losses = crate::parametric::history_losses(planned, crate::ParametricTarget::Inventor);
    // A stored prefix cannot give a cap edge an upright extrusion
    // selector. Find the last such finish before solving earlier sketches.
    let mut fixed = 0;
    for body in planned.bodies() {
        for (i, step) in body.then.iter().enumerate() {
            let (edges, kind) = match &step.work {
                Work::Round { edges, .. } => (edges, "fillet"),
                Work::Chamfer { edges, .. } => (edges, "chamfer"),
                _ => continue,
            };
            if edges.iter().any(|EdgeName(pair)| {
                pair.iter()
                    .any(|f| !matches!(f.selection(), FacePart::Side { .. }))
            }) {
                fixed = i + 2;
                losses.push(
                    note(
                        &step.name,
                        "history",
                        parametric::Origin::from(step.origin).into(),
                        Outcome::Unsupported,
                        kind,
                    )
                    .detail(format!(
                        "The {kind} needs two upright extrusion sides per edge"
                    )),
                );
            }
        }
    }
    if planned.is_multi_body() {
        let names: Vec<_> = planned.body_names().map(Key::as_str).collect();
        let detail = format!(
            "part {key} has {} named bodies ({}); Inventor export only supports single-body parts and will not merge bodies",
            names.len(),
            names.join(", ")
        );
        if mode == HistoryMode::Strict {
            return Err(InventorExportError::StrictHistoryRefused {
                part: key.clone(),
                reasons: losses
                    .into_iter()
                    .chain([note(
                        key,
                        "bodies",
                        Origin::Authored,
                        Outcome::Unsupported,
                        "multiple_bodies",
                    )
                    .detail(detail)])
                    .collect(),
            });
        }
        return Err(InventorExportError::Solid(detail));
    }
    if mode == HistoryMode::Strict && !losses.is_empty() {
        return Err(InventorExportError::StrictHistoryRefused {
            part: key.clone(),
            reasons: losses,
        });
    }
    let failure = |err: eyre::Report| InventorExportError::Solid(format!("{err:#}"));
    if planned.first_recipe().is_some() {
        let built = rebuilt
            .part(key)
            .and_then(|p| p.single_body())
            .ok_or_else(|| InventorExportError::UnknownPart(key.clone()))?;
        let solid = crate::parametric::recipe_boundary(planned, &built.solid, &mut losses);
        let stage = Stage::new(solid).map_err(failure)?;
        let body = stage.body().map_err(failure)?;
        let bytes = super::write_model_body(
            body,
            Placement::STILL,
            rebuilt.model().name().as_str(),
            key.as_str(),
        )
        .map_err(failure)?;
        let (saved, lengths_mm) =
            super::readback::checked(&bytes, &Graph::default(), &[]).map_err(failure)?;
        super::verify_body(body, &saved, Placement::STILL).map_err(failure)?;
        losses.extend(super::notices(Outcome::Translated));
        crate::parametric::fixed_intent(
            rebuilt.model(),
            planned,
            crate::ParametricTarget::Inventor,
            &mut losses,
        );
        return Ok(InventorExport {
            bytes,
            editability: InventorEditability::CheckedFixedSolid,
            transfers: losses,
            native_validation: NATIVE_STATUS,
            solid: saved.solid,
            lengths_mm,
        });
    }
    let (part, built) = rebuilt
        .extrusions(key)
        .ok_or_else(|| InventorExportError::UnknownPart(key.clone()))?;
    let (part, built) = (part.as_ref(), built.as_ref());
    let ceiling = stock_ceiling(rebuilt.model(), part);
    let steps: Vec<_> = std::iter::once((&part.first.name, part.first.origin()))
        .chain(part.then.iter().map(|s| (&s.name, s.origin.into())))
        .collect();
    let mut reasons = vec![];
    // delay STEP and SAB encoding until the whole suffix has lowered
    // the stage number is stable even as the editable feature numbers change
    let stages: Vec<OnceCell<Result<Stage, String>>> =
        (0..built.stage_count()).map(|_| OnceCell::new()).collect();
    let body = |i: usize| -> Result<&ExactBody> {
        stages[i]
            .get_or_init(|| {
                let source = built.stage_solid(i).expect("rebuilt stage");
                Stage::new(if i + 1 == built.stage_count() {
                    crate::parametric::boundary(part, source)
                } else {
                    source.clone()
                })
                .map_err(|err| format!("{err:#}"))
            })
            .as_ref()
            .map_err(|err| eyre!("{err}"))?
            .body()
    };
    let states: Vec<OnceCell<Result<kernel::State<'_>, String>>> =
        (0..built.stage_count()).map(|_| OnceCell::new()).collect();
    let state = |i: usize| -> Result<&kernel::State<'_>> {
        states[i]
            .get_or_init(|| {
                body(i)
                    .and_then(|saved| {
                        kernel::State::new(
                            built.stage_solid(i).expect("rebuilt stage"),
                            saved,
                            part,
                        )
                    })
                    .map_err(|err| format!("{err:#}"))
            })
            .as_ref()
            .map_err(|err| eyre!("{err}"))
    };
    let final_body = std::cell::LazyCell::new(|| body(built.stage_count() - 1));
    let mut freeze_causes: Vec<Option<String>> = vec![None; steps.len()];
    if fixed > 0 {
        freeze_causes[..fixed].fill(Some(format!(
            "{} (unsupported edge selector)",
            steps[fixed - 1].0
        )));
    }
    loop {
        feruscad_kernel::check_budget().map_err(|e| failure(e.into()))?;
        let mut plan = Plan {
            part,
            rebuilt: built,
            graph: Graph {
                fixed_steps: fixed,
                ..Default::default()
            },
            sizes: Sizes::new(rebuilt.model().parameters()),
            ceiling,
            transfers: vec![],
        };
        if let Err(refused) = plan.lower(&steps, fixed) {
            let Refusal { reason, retry } = *refused;
            let cause = match reason.consequence.as_deref() {
                Some(detail) => format!("{} ({}): {detail}", reason.item, reason.reason),
                None => format!("{} ({})", reason.item, reason.reason),
            };
            for slot in &mut freeze_causes[fixed..retry.min(steps.len())] {
                if slot.is_none() {
                    *slot = Some(cause.clone());
                }
            }
            fixed = retry;
            if !reasons
                .iter()
                .any(|r: &Transfer| r.item == reason.item && r.property == reason.property)
            {
                reasons.push(reason);
            }
            if mode == HistoryMode::Strict {
                return Err(InventorExportError::StrictHistoryRefused {
                    part: key.clone(),
                    reasons,
                });
            }
            continue;
        }
        let last = *final_body.as_ref().map_err(|err| match mode {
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
            HistoryMode::AllowFixed => InventorExportError::Solid(format!("{err:#}")),
        })?;

        let mut timeline = Vec::new();
        let editability = if fixed == steps.len() {
            InventorEditability::CheckedFixedSolid
        } else if fixed == 0 {
            InventorEditability::EditableHistory
        } else {
            InventorEditability::CheckedIntermediateSolid
        };
        let bytes = match editability {
            InventorEditability::CheckedFixedSolid => super::write_model_body(
                last,
                Placement::STILL,
                rebuilt.model().name().as_str(),
                key.as_str(),
            )
            .map_err(failure)?,
            InventorEditability::EditableHistory
            | InventorEditability::CheckedIntermediateSolid => {
                let encoded = part::editable(
                    &plan.graph,
                    rebuilt.model().name().as_str(),
                    key.as_str(),
                    |sources| {
                        timeline = (fixed.saturating_sub(1)..built.stage_count())
                            .map(state)
                            .collect::<Result<_>>()
                            .wrap_err("cannot encode history state")?;
                        kernel::timeline(&plan.graph, sources, &timeline)
                    },
                );
                match encoded {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        if let Some(slot) = freeze_causes.get_mut(fixed)
                            && slot.is_none()
                        {
                            *slot = Some(format!("{} (history_encoding): {error:#}", key.as_str()));
                        }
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
                        fixed += 1;
                        continue;
                    }
                }
            }
        };
        let (saved, lengths_mm) =
            super::readback::checked(&bytes, &plan.graph, &timeline).map_err(failure)?;
        super::verify_body(last, &saved, Placement::STILL).map_err(failure)?;
        let mut transfers = plan.transfers;
        if let Some(active) = timeline.last() {
            for (index, &(name, source)) in steps.iter().enumerate() {
                let count = active.makers.iter().filter(|f| f.step == index).count();
                if count > 0 {
                    let reason = if index < fixed {
                        "fixed_base_faces"
                    } else {
                        "verified_face_tags"
                    };
                    transfers.push(
                        note(name, "faces", source.into(), Outcome::Preserved, reason)
                            .detail(count.to_string()),
                    );
                }
            }
        }
        for reason in reasons {
            // a successful replay supersedes the abandoned plan's refusal
            if !transfers
                .iter()
                .any(|t| t.item == reason.item && t.property == reason.property)
            {
                transfers.push(reason);
            }
        }
        let members = part.members();
        let frozen = || members.iter().take_while(|m| m.stage < fixed);
        for member in frozen() {
            let (index, name, source) = (member.stage, member.name, member.origin);
            let detail = match &freeze_causes[index] {
                Some(cause) => format!(
                    "The checked solid replaces this step and its driving dependencies (frozen for {cause})"
                ),
                None => {
                    "The checked solid replaces this step and its driving dependencies".to_owned()
                }
            };
            for property in ["feature", "sketch"] {
                if property == "sketch"
                    && rebuilt.model().sketch_id(key, &part.name, name).is_none()
                {
                    continue;
                }
                transfers.push(
                    note(
                        name,
                        property,
                        source.into(),
                        Outcome::Invalidated,
                        "fixed_construction",
                    )
                    .detail(detail.clone()),
                );
            }
        }
        for (name, _) in rebuilt.model().parameters().formulas() {
            let mut used = false;
            if fixed > 0 {
                let affected = rebuilt
                    .model()
                    .affected_by(name)
                    .map_err(|e| failure(e.into()))?;
                for (owner, owner_body, feature) in affected.features {
                    if owner == *key
                        && owner_body == part.name
                        && frozen().any(|m| *m.name == feature)
                    {
                        used = true;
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
            }
            transfers.push(if let Some(id) = plan.sizes.translated(name) {
                note(
                    name,
                    "parameter",
                    Origin::Authored,
                    Outcome::Translated,
                    "equation",
                )
                .detail(&plan.graph.sizes.list()[id.0].name)
            } else if used {
                note(
                    name,
                    "parameter",
                    Origin::Authored,
                    Outcome::Invalidated,
                    "fixed_driver",
                )
            } else {
                note(
                    name,
                    "parameter",
                    Origin::Authored,
                    Outcome::Unsupported,
                    "unused_parameter",
                )
                .detail("Not used by this part")
            });
        }
        transfers.extend(losses);
        crate::parametric::local_intent(
            rebuilt.model(),
            planned,
            crate::ParametricTarget::Inventor,
            &mut transfers,
        );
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use feruscad_files::parametric::{
        CardinalAxis, FirstFeature, Formula, ModelParts, Parameters, ParametricModel, PlannedBody,
        PlannedDirection, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint, PlannedRule,
        PlannedSketch, StepOrigin,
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
            [
                ("a", 0., 0.),
                ("b", 20., 0.),
                ("c", 20., 12.),
                ("d", 0., 12.),
            ]
            .map(|(n, x, y)| PlannedRule::Coordinates {
                point: key(n),
                x: Formula::mm(x),
                y: Formula::mm(y),
            })
            .to_vec(),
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

        let strict = export_inventor(&rebuilt, &key("pair"), HistoryMode::Strict);
        assert!(matches!(
            strict,
            Err(InventorExportError::StrictHistoryRefused { ref reasons, .. })
                if reasons.iter().any(|t| t.property == "bodies" && t.reason == "multiple_bodies")
        ));
        let fixed = export_inventor(&rebuilt, &key("pair"), HistoryMode::AllowFixed);
        assert!(
            matches!(fixed, Err(InventorExportError::Solid(msg)) if msg.contains("left, right"))
        );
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
            let strict = export_inventor(&rebuilt, &key("wall"), HistoryMode::Strict);
            assert!(
                matches!(
                    strict,
                    Err(InventorExportError::StrictHistoryRefused { .. })
                ),
                "expected strict refusal for {plane:?}, got {strict:?}"
            );
        }
    }
}
