//! One open file of an experimental format, or a STEP file that becomes one
//!
//! Every output is read back before anyone gets it. The preview shows what came back, and not what
//! went in

use std::collections::BTreeSet;
use std::fmt::Display;

use feruscad_exchange::{
    Counts, Coverage, Limits, Origin, Outcome, Policy, Refusal, Selection,
    Target as StandardTarget, Transfer,
};
use feruscad_files::{
    FileUnit, PartName, RoundFaces, StepChild, StepGroup, StepPart, StepRepair, StepSchema,
    read_glb, read_step, read_stl, write_glb, write_step,
};
use feruscad_kernel::{FileMesh, Painted, Placement, Tolerance};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ADAPTERS, ExperimentalAdapter, ExperimentalFormatMeta};
use crate::Reply;

/// The largest gap between a facet and the true surface on each side, in mm. Two solids of the same
/// surfaces can have other facets
const FACET_GAP: f64 = 0.04;

/// What a job makes, with the options that only this output has
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(tag = "format", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Target {
    /// Exact solids in AP242
    Step,
    /// Parasolid text
    Xt {
        #[serde(default)]
        schema: Schema,
    },
    /// Parasolid neutral binary
    Xb {
        #[serde(default)]
        schema: Schema,
    },
    /// An output that standard files have too
    #[serde(skip)]
    Standard(StandardTarget),
}

/// The published record layouts of Parasolid files
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub(crate) enum Schema {
    /// Names with every character
    #[default]
    #[serde(rename = "13006")]
    V13006,
    /// The older one, with names in ASCII only
    #[serde(rename = "12006")]
    V12006,
}

impl Target {
    /// What a report says about the output
    fn json(self) -> Value {
        match self {
            Self::Step => json!({"format":"step","schema":"ap242","unit":"mm","up":"z"}),
            Self::Xt { schema } => json!({"format":"xt","schema":schema,"unit":"m","up":"z"}),
            Self::Xb { schema } => json!({"format":"xb","schema":schema,"unit":"m","up":"z"}),
            Self::Standard(target) => json!(target),
        }
    }
}

/// One conversion as a page asks for it
pub(crate) struct Order {
    pub selection: Selection,
    pub target: Target,
    pub policy: Policy,
    /// Whether to give out the bytes too
    pub execute: bool,
}

/// A report without an output, in the layout of the standard ones
pub(crate) fn refused(source: Value, order: Option<&Order>, refusal: &Refusal) -> Reply {
    let readback = match refusal {
        Refusal::ReadbackFailed { .. } => "failed",
        _ => "not_run",
    };
    let mut report = json!({
        "schema": "feruscad.exchange", "version": 1, "status": "refused", "artifact": null,
        "transfers": source.get("transfers").cloned().unwrap_or(json!([])),
        "source": source,
        "selection": order.map(|o| &o.selection),
        "target": order.map(|o| o.target.json()),
        "checks": {"output_readback": readback, "design_requirements": "not_run",
            "native_kernel": "not_run"},
    });
    if let (Value::Object(all), Value::Object(reason)) = (&mut report, json!(refusal)) {
        all.extend(reason);
    }
    Reply::data(json!({"report": report, "message": refusal.to_string()}))
}

/// Everything in a file, whatever its format
#[derive(Debug)]
pub(crate) struct Model {
    /// Every body once, also those without a solid
    pub bodies: Vec<Body>,
    /// What the reader changed or left out
    pub transfers: Vec<Transfer>,
}

/// One body with all of its copies
#[derive(Debug)]
pub(crate) struct Body {
    pub name: String,
    /// The solid with its colors, or why there is none
    pub shape: Result<Painted, String>,
    /// The reader had to close gaps between the edges
    pub is_repaired: bool,
    /// Where the copies go. None is a copy without a usable place
    pub places: Vec<Option<Placement>>,
}

/// The ID of a body by its place in the file, the same as in a standard inventory
pub(crate) fn body_id(index: usize) -> String {
    format!("body-{}", index + 1)
}

/// A selected body with the copies that go into the output
#[derive(Debug)]
pub(crate) struct Part<'a> {
    pub id: String,
    pub name: &'a str,
    pub shape: &'a Painted,
    pub places: Vec<Placement>,
}

/// A finished file with what a reader has to find in it
#[derive(Debug)]
pub(crate) struct Encoded {
    pub bytes: Vec<u8>,
    /// Separate bodies, one for all copies
    pub bodies: usize,
    /// Copies of all bodies
    pub occurrences: usize,
    /// What became of each part
    pub transfers: Vec<Transfer>,
}

impl Model {
    /// A STEP file with the same bodies in the same order as in a standard session
    fn of_step(bytes: &[u8]) -> Result<Self, Refusal> {
        let data = bytes.trim_ascii_start();
        let model = read_step(data, Tolerance::STANDARD).map_err(|e| Refusal::InvalidInput {
            message: e.to_string(),
        })?;
        let bodies = model.bodies.into_iter().map(|body| {
            let placed = body.copies.iter().map(|c| Some(c.place));
            let lost = std::iter::repeat_n(None, body.unplaced);
            let is_repaired = matches!(&body.shape, Ok(s) if s.repair != StepRepair::None);
            Body {
                name: body.name,
                places: placed.chain(lost).collect(),
                shape: body.shape.map(|s| s.painted).map_err(|e| e.to_string()),
                is_repaired,
            }
        });
        Ok(Self {
            bodies: bodies.collect(),
            transfers: Vec::new(),
        })
    }

    /// Everything as parts, or the first body or copy that is missing
    fn whole(&self) -> Result<Vec<Part<'_>>, String> {
        let parts = self.bodies.iter().enumerate().map(|(i, body)| {
            let id = body_id(i);
            let shape = body.shape.as_ref().map_err(|e| format!("{id}: {e}"))?;
            let places = body.places.iter().copied().collect::<Option<_>>();
            Ok(Part {
                name: &body.name,
                shape,
                places: places.ok_or_else(|| format!("{id}: a copy has no place"))?,
                id,
            })
        });
        parts.collect()
    }
}

/// What the total of some placed parts has to be in any file of them
struct Totals {
    volume: f64,
    /// How much the volume can differ when only the facets do
    slack: f64,
}

impl Totals {
    fn of(parts: &[Part<'_>]) -> Self {
        let mut all = Self {
            volume: 0.0,
            slack: 1e-6,
        };
        for part in parts {
            let (solid, copies) = (part.shape.solid(), part.places.len() as f64);
            let volume = solid.volume();
            all.volume += copies * volume;
            all.slack += copies * (solid.area() * FACET_GAP + volume.abs() * 1e-9);
        }
        all
    }
}

/// Where the contents of a session come from
enum Contents {
    /// A STEP file that no job has needed yet
    Step(Vec<u8>),
    Read(Model),
}

/// A file with an experimental format as its input or its output
pub(crate) struct ExperimentalSession {
    /// The reader of the file, or none for STEP
    adapter: Option<&'static dyn ExperimentalAdapter>,
    /// Name of the output without its ending
    stem: String,
    contents: Contents,
    inventory: Value,
    limits: Limits,
}

impl ExperimentalSession {
    /// Reads every body of an experimental file
    pub(crate) fn open(
        adapter: &'static dyn ExperimentalAdapter,
        source: &str,
        name: &str,
        bytes: &[u8],
        limits: &Limits,
    ) -> Result<Self, Refusal> {
        if bytes.len() > limits.input_bytes {
            return Err(Refusal::LimitExceeded);
        }
        let model = limits.budget.run(|| adapter.decode(bytes))??;
        let meta = adapter.formats().iter().find(|f| f.source == source);
        let meta = meta.ok_or(Refusal::UnsupportedFormat)?;
        Ok(Self {
            adapter: Some(adapter),
            stem: stem(name),
            inventory: inventory(name, meta, &model),
            contents: Contents::Read(model),
            limits: limits.clone(),
        })
    }

    /// Keeps a STEP file that a standard session has read already
    pub(crate) fn of_step(inventory: Value, bytes: &[u8], limits: &Limits) -> Self {
        Self {
            adapter: None,
            stem: stem(inventory["name"].as_str().unwrap_or_default()),
            contents: Contents::Step(bytes.to_vec()),
            inventory,
            limits: limits.clone(),
        }
    }

    /// The items and what the reader left out
    pub(crate) fn inventory(&self) -> &Value {
        &self.inventory
    }

    /// Plans or converts, always with a full report
    pub(crate) fn run(&mut self, order: &Order) -> Reply {
        let limits = self.limits.clone();
        let done = limits.budget.run(|| self.convert(order));
        match done.unwrap_or_else(|limit| Err(limit.into())) {
            Ok(reply) => reply,
            Err(refusal) => refused(self.inventory.clone(), Some(order), &refusal),
        }
    }

    fn model(&mut self) -> Result<&Model, Refusal> {
        if let Contents::Step(bytes) = &self.contents {
            self.contents = Contents::Read(Model::of_step(bytes)?);
        }
        match &self.contents {
            Contents::Read(model) => Ok(model),
            Contents::Step(_) => Err(Refusal::WrongSession),
        }
    }

    fn convert(&mut self, order: &Order) -> Result<Reply, Refusal> {
        let writer = self.writer(order.target)?;
        let (stem, most) = (self.stem.clone(), self.limits.clone());
        let inventory = self.inventory.clone();
        let model = self.model()?;
        let chosen = select(model, &order.selection)?;
        let repaired = chosen.bodies.iter().any(|&i| model.bodies[i].is_repaired);
        if repaired && order.policy != Policy::AllowRepairs {
            return Err(Refusal::RepairRequired);
        }
        let parts = &chosen.parts;
        let triangles = parts.iter().try_fold(0usize, |sum, p| {
            sum.checked_add(
                p.shape
                    .solid()
                    .triangle_count()
                    .checked_mul(p.places.len())?,
            )
        });
        if triangles.is_none_or(|n| n > most.triangles) {
            return Err(Refusal::LimitExceeded);
        }
        let made = match writer {
            Writer::Step => step(&stem, parts)?,
            Writer::Glb => glb(parts)?,
            Writer::Stl => stl(parts, &most)?,
            Writer::Adapter(adapter) => adapter.encode(order.target, &stem, parts)?,
        };
        if made.bytes.len() > most.output_bytes {
            return Err(Refusal::LimitExceeded);
        }
        let mut transfers = inventory["transfers"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        transfers.extend(made.transfers.iter().map(|t| json!(t)));
        let selection = match &order.selection {
            Selection::Whole => json!({"kind": "whole"}),
            Selection::Subset(ids) => json!({"kind": "subset", "ids": ids}),
        };
        let mut report = json!({
            "schema": "feruscad.exchange", "version": 1, "stability": "experimental",
            "status": "planned", "artifact": null, "source": inventory,
            "selection": selection, "target": order.target.json(), "transfers": transfers,
            "checks": {"output_readback": "not_run", "design_requirements": "not_run",
                "native_kernel": "not_run"},
        });
        report["selection"]["definitions"] = parts.len().into();
        report["selection"]["occurrences"] = chosen.occurrences().into();
        report["selection"]["excluded"] = json!(chosen.excluded);
        if !order.execute {
            return Ok(Reply::data(json!({"report": report})));
        }
        // the two mesh writers check their own output, and need no other form for the preview
        let back = match writer {
            Writer::Glb | Writer::Stl => None,
            Writer::Step => Some(Model::of_step(&made.bytes)),
            Writer::Adapter(adapter) => Some(adapter.decode(&made.bytes)),
        };
        let preview = back.map(|model| preview(&model.map_err(readback)?, &made, parts));
        report["status"] = "written".into();
        report["artifact"] = json!({"bytes": made.bytes.len()});
        report["checks"]["output_readback"] = "passed".into();
        let mut reply = match preview.transpose()? {
            None => Reply::data(json!({"report": report})),
            Some(Ok(bytes)) => Reply {
                preview: bytes,
                ..Reply::data(json!({"report": report, "preview_format": "glb"}))
            },
            Some(Err(error)) => {
                Reply::data(json!({"report": report, "preview_error": error.to_string()}))
            }
        };
        reply.artifact = made.bytes;
        Ok(reply)
    }

    /// Who makes this output from this file
    fn writer(&self, target: Target) -> Result<Writer, Refusal> {
        match (self.adapter, target) {
            (Some(_), Target::Step) => Ok(Writer::Step),
            (Some(_), Target::Standard(StandardTarget::Glb)) => Ok(Writer::Glb),
            (Some(_), Target::Standard(StandardTarget::StlBinary)) => Ok(Writer::Stl),
            (None, Target::Xt { .. } | Target::Xb { .. }) => {
                let format = target.json()["format"].clone();
                let writes = |a: &&&dyn ExperimentalAdapter| {
                    let mut from_step = a.formats().iter().filter(|f| f.source == "step");
                    from_step.any(|f| f.targets.iter().any(|t| format == *t))
                };
                let adapter = ADAPTERS.iter().find(writes);
                adapter
                    .map(|a| Writer::Adapter(*a))
                    .ok_or(Refusal::UnsupportedPair)
            }
            _ => Err(Refusal::UnsupportedPair),
        }
    }
}

#[derive(Clone, Copy)]
enum Writer {
    Step,
    Glb,
    Stl,
    Adapter(&'static dyn ExperimentalAdapter),
}

fn stem(name: &str) -> String {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem).into()
}

/// The transfers of a reader or a writer, with the source as the evidence
pub(crate) fn transfer(
    item: &str,
    property: &'static str,
    outcome: Outcome,
    reason: &'static str,
    detail: Option<String>,
) -> Transfer {
    Transfer {
        item: item.into(),
        property,
        origin: Origin::Imported,
        outcome,
        reason,
        consequence: detail,
        remedy: None,
    }
}

fn inventory(name: &str, meta: &ExperimentalFormatMeta, model: &Model) -> Value {
    let (mut definitions, mut occurrences) = (Counts::default(), Counts::default());
    let mut items = Vec::new();
    for (i, body) in model.bodies.iter().enumerate() {
        let id = body_id(i);
        let placed = body.places.iter().flatten().count();
        occurrences.unknown += body.places.len() - placed;
        if body.shape.is_ok() {
            definitions.known += 1;
            occurrences.known += placed;
        } else {
            definitions.incomplete += 1;
            occurrences.incomplete += placed;
        }
        let ids: Vec<_> = (1..=body.places.len())
            .map(|n| format!("{id}.{n}"))
            .collect();
        items.push(json!({"id": id, "name": body.name, "occurrences": ids,
            "missing": body.shape.as_ref().err()}));
    }
    let targets = if definitions.known > 0 {
        meta.targets
    } else {
        &[]
    };
    json!({
        "name": name, "format": meta.source, "stability": meta.stability,
        "tested_subset": meta.tested_subset, "omissions": meta.omissions,
        "disclaimer": meta.disclaimer, "unverified_kernel": meta.unverified_kernel,
        "unit": "mm", "millimeters_per_unit": 1000.0, "definitions": definitions,
        "occurrences": occurrences, "items": items, "targets": targets,
        "transfers": model.transfers,
    })
}

struct Chosen<'a> {
    bodies: Vec<usize>,
    parts: Vec<Part<'a>>,
    excluded: Vec<String>,
}

impl Chosen<'_> {
    fn occurrences(&self) -> usize {
        self.parts.iter().map(|p| p.places.len()).sum()
    }
}

/// Resolves IDs in the order of the file. Only an explicit subset can leave something out
fn select<'a>(model: &'a Model, selection: &Selection) -> Result<Chosen<'a>, Refusal> {
    let mut asked: Option<BTreeSet<&str>> = match selection {
        Selection::Whole => {
            let is_missing = |b: &&Body| b.shape.is_err();
            let missing = model.bodies.iter().filter(is_missing).count();
            let lost = model.bodies.iter().map(|b| match b.shape {
                Ok(_) => b.places.iter().filter(|p| p.is_none()).count(),
                Err(_) => b.places.len(),
            });
            let missing_occurrences: usize = lost.sum();
            if missing + missing_occurrences > 0 {
                return Err(Refusal::IncompleteAssembly {
                    definitions: Coverage {
                        expected: model.bodies.len(),
                        available: model.bodies.len() - missing,
                    },
                    missing_occurrences,
                });
            }
            None
        }
        Selection::Subset(ids) if ids.is_empty() => return Err(Refusal::EmptySelection),
        Selection::Subset(ids) => Some(ids.iter().map(String::as_str).collect()),
    };
    let mut takes = |id: &str| asked.as_mut().is_none_or(|ids| ids.remove(id));
    let mut chosen = Chosen {
        bodies: Vec::new(),
        parts: Vec::new(),
        excluded: Vec::new(),
    };
    for (i, body) in model.bodies.iter().enumerate() {
        let id = body_id(i);
        let all = takes(&id);
        let mut places = Vec::new();
        for (n, place) in body.places.iter().enumerate() {
            let own = format!("{id}.{}", n + 1);
            if !takes(&own) && !all {
                chosen.excluded.push(own);
                continue;
            }
            places.push(place.ok_or(Refusal::UnavailableItem { id: own })?);
        }
        if places.is_empty() {
            chosen.excluded.push(id);
            continue;
        }
        let Ok(shape) = &body.shape else {
            return Err(Refusal::UnavailableItem { id });
        };
        chosen.bodies.push(i);
        chosen.parts.push(Part {
            id,
            name: &body.name,
            shape,
            places,
        });
    }
    if let Some(id) = asked.and_then(|ids| ids.into_iter().next()) {
        return Err(Refusal::UnavailableItem { id: id.into() });
    }
    if chosen.parts.is_empty() {
        return Err(Refusal::EmptySelection);
    }
    Ok(chosen)
}

fn encoding(e: impl Display) -> Refusal {
    Refusal::EncodingFailed {
        message: e.to_string(),
    }
}

fn readback(e: impl Display) -> Refusal {
    Refusal::ReadbackFailed {
        message: e.to_string(),
    }
}

/// Compares what came back with what went in, and draws it. A preview that fails refuses nothing
fn preview(
    back: &Model,
    made: &Encoded,
    parts: &[Part<'_>],
) -> Result<Result<Vec<u8>, Refusal>, Refusal> {
    let found = back.whole().map_err(readback)?;
    let occurrences: usize = found.iter().map(|p| p.places.len()).sum();
    if (found.len(), occurrences) != (made.bodies, made.occurrences) {
        return Err(readback(format!(
            "{} bodies in {occurrences} places instead of {} in {}",
            found.len(),
            made.bodies,
            made.occurrences
        )));
    }
    let (wanted, own) = (Totals::of(parts), Totals::of(&found));
    if (wanted.volume - own.volume).abs() > wanted.slack.max(own.slack) {
        return Err(readback(format!(
            "a volume of {} mm³ instead of {} mm³",
            own.volume, wanted.volume
        )));
    }
    Ok(glb(&found).map(|made| made.bytes))
}

/// The name that a file can have, with an account of a change
fn part_name(part: &Part<'_>, transfers: &mut Vec<Transfer>) -> PartName {
    let name = PartName::from_label(part.name)
        .or_else(|_| part.id.parse())
        .unwrap_or_default();
    let emitted = name.to_string();
    transfers.push(if emitted == part.name {
        transfer(&part.id, "name", Outcome::Preserved, "named_part", None)
    } else {
        let detail = Some(format!("The name in the file is {emitted}"));
        transfer(
            &part.id,
            "name",
            Outcome::Translated,
            "part_name_sanitized",
            detail,
        )
    });
    name
}

fn has_colors(shape: &Painted) -> bool {
    shape.triangle_colors().iter().any(Option::is_some)
}

fn group<'a>(name: &str, parts: &[Part<'a>], names: Vec<PartName>) -> StepGroup<'a> {
    let children = parts.iter().zip(names).map(|(part, name)| {
        StepChild::Part(StepPart {
            name,
            shape: part.shape,
            places: part.places.clone(),
        })
    });
    StepGroup {
        name: PartName::from_label(name).unwrap_or_default(),
        children: children.collect(),
    }
}

fn step(stem: &str, parts: &[Part<'_>]) -> Result<Encoded, Refusal> {
    let mut transfers = Vec::new();
    let mut names = Vec::new();
    let (mut bodies, mut occurrences) = (0, 0);
    for part in parts {
        // a file of its own counts the faces of this part alone
        let own = Part {
            id: part.id.clone(),
            name: part.name,
            shape: part.shape,
            places: vec![Placement::STILL],
        };
        let own = group(stem, &[own], vec![PartName::default()]);
        let file = write_step(&own, RoundFaces::Exact, StepSchema::Ap242)
            .map_err(|e| encoding(format!("{}: {e}", part.id)))?;
        bodies += file.bodies;
        occurrences += file.bodies * part.places.len();
        let (exact, facets) = (file.curved.exact, file.curved.facets);
        // thousands of flat faces are no exact solid, and a mesh says so in its name
        if facets > 0 {
            return Err(encoding(format!(
                "{}: {facets} of {} curved surfaces have no exact borders. GLB and STL can still show them",
                part.id,
                exact + facets
            )));
        }
        let detail = Some(format!("{} faces, {exact} of them curved", file.faces));
        transfers.push(transfer(
            &part.id,
            "solid",
            Outcome::Preserved,
            "exact_closed_solid",
            detail,
        ));
        if has_colors(part.shape) {
            let kept = transfer(&part.id, "color", Outcome::Preserved, "face_styles", None);
            transfers.push(kept);
        }
        names.push(part_name(part, &mut transfers));
    }
    let group = group(stem, parts, names);
    let file = write_step(&group, RoundFaces::Exact, StepSchema::Ap242).map_err(encoding)?;
    Ok(Encoded {
        bodies,
        occurrences,
        bytes: file.into_text().into_bytes(),
        transfers,
    })
}

fn glb(parts: &[Part<'_>]) -> Result<Encoded, Refusal> {
    let mut transfers = Vec::new();
    for (property, reason, detail) in [
        ("units", "mm_to_m", None),
        ("axes", "z_up_to_y_up", None),
        (
            "assembly",
            "shared_meshes_and_placements",
            Some("Nested groups are flattened to placed parts".into()),
        ),
    ] {
        let outcome = Outcome::Translated;
        transfers.push(transfer("document", property, outcome, reason, detail));
    }
    let mut names = Vec::new();
    for part in parts {
        transfers.push(faceted(part));
        if has_colors(part.shape) {
            let kept = transfer(&part.id, "color", Outcome::Preserved, "named_mesh", None);
            transfers.push(kept);
        }
        names.push(part_name(part, &mut transfers));
    }
    let file = write_glb(&group("", parts, names)).map_err(encoding)?;
    let back = read_glb(file.bytes(), FileUnit::Meter).map_err(readback)?;
    let occurrences = parts.iter().map(|p| p.places.len()).sum();
    let triangles: usize = back
        .parts
        .iter()
        .map(|p| p.mesh.mesh().triangles().len())
        .sum();
    if back.parts.len() != occurrences || back.skipped != 0 || triangles != file.triangles {
        return Err(readback("missing GLB occurrences or triangles"));
    }
    Ok(Encoded {
        bytes: file.into_bytes(),
        bodies: parts.len(),
        occurrences,
        transfers,
    })
}

fn stl(parts: &[Part<'_>], limits: &Limits) -> Result<Encoded, Refusal> {
    let baked = "Placement is baked into triangles without a Boolean union";
    let unitless = "Interpret STL coordinates as millimeters";
    let mut transfers = vec![
        transfer(
            "document",
            "assembly",
            Outcome::Translated,
            "merged_placed_geometry",
            Some(baked.into()),
        ),
        transfer(
            "document",
            "units",
            Outcome::Unsupported,
            "unitless_mm",
            Some(unitless.into()),
        ),
    ];
    let mut meshes = Vec::new();
    let mut count = 0;
    for part in parts {
        transfers.push(faceted(part));
        let lost = Outcome::Unsupported;
        transfers.push(transfer(
            &part.id,
            "name",
            lost,
            "stl_has_no_metadata",
            None,
        ));
        if has_colors(part.shape) {
            transfers.push(transfer(
                &part.id,
                "color",
                lost,
                "stl_has_no_metadata",
                None,
            ));
        }
        for place in &part.places {
            let moved = part.shape.solid().moved(place.map()).map_err(encoding)?;
            let mesh = FileMesh::new([&moved]).map_err(encoding)?;
            count += mesh.triangles().len();
            if 84 + 50 * count > limits.output_bytes {
                return Err(Refusal::LimitExceeded);
            }
            meshes.push(mesh);
        }
    }
    let bytes = FileMesh::to_stl_many(&meshes).map_err(encoding)?;
    let back = read_stl(&bytes, FileUnit::Millimeter).map_err(readback)?;
    if back.triangles().len() != count {
        return Err(readback("STL triangle count changed"));
    }
    Ok(Encoded {
        bytes,
        bodies: parts.len(),
        occurrences: meshes.len(),
        transfers,
    })
}

fn faceted(part: &Part<'_>) -> Transfer {
    let outcome = Outcome::Approximated;
    let reason = "target_requires_triangles";
    transfer(&part.id, "surface_geometry", outcome, reason, None)
}
