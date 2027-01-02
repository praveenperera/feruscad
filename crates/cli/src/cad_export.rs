//! Verified parts, with as much of their construction as each CAD writer can retain

mod assembly;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use feruscad::{Body, Design, Fault, FaultCode, InputValue, Part, Verified, WrittenFcstd};
use feruscad_exchange::{
    Exchange, ExportScope, FusionExportError, Inputs, InventorExportError, Limits, Origin, Outcome,
    ParametricEditability, ParametricExportError, ParametricTarget, Policy, Refusal,
    RelationshipCounts, Selection, Target, Transfer, export_parametric, export_parametric_scope,
    write_fusion_fixed, write_solidworks_fixed,
};
use feruscad_files::parametric::{
    self, Edit, Formula, HistoryMode, IntentKind, ItemId, Key, ModelError, Parameters,
    ParametricModel, Rebuilt,
};
use feruscad_files::{
    FcstdModel, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step,
};
use feruscad_kernel::{Placement, Solid};
use feruscad_lang::parametric::{Capture, Error, lower_at, lower_part_at, part_key};
use feruscad_lang::source::Source;

use crate::args::{CadArgs, CadHistoryMode};
use crate::model::ExportFailure;
use assembly::Assembled;

#[derive(Clone, Copy)]
pub enum CadFormat {
    Ipt,
    Sldprt,
    F3d,
}

#[derive(Clone)]
pub struct CadOutput {
    pub format: CadFormat,
    pub path: PathBuf,
}

impl CadFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Ipt => "ipt",
            Self::Sldprt => "sldprt",
            Self::F3d => "f3d",
        }
    }

    pub fn application(self) -> &'static str {
        match self {
            Self::Ipt => "Inventor",
            Self::Sldprt => "SOLIDWORKS",
            Self::F3d => "Fusion",
        }
    }

    fn target(self) -> ParametricTarget {
        match self {
            Self::Ipt => ParametricTarget::Inventor,
            Self::Sldprt => ParametricTarget::Solidworks,
            Self::F3d => ParametricTarget::Fusion,
        }
    }

    pub fn output(self, text: &str) -> Result<CadOutput, String> {
        let path = PathBuf::from(text);
        let ext = self.extension();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        {
            Ok(CadOutput { format: self, path })
        } else {
            Err(format!("a {} file ends in .{ext}", self.application()))
        }
    }
}

#[derive(Clone, Copy)]
pub struct CadRequest<'a> {
    source: &'a Source,
    part: Option<&'a str>,
    mode: HistoryMode,
}

impl<'a> CadRequest<'a> {
    pub fn of(args: &'a CadArgs, source: &'a Source) -> Self {
        Self {
            source,
            part: args.cad_part.as_deref(),
            mode: match args.cad_history {
                CadHistoryMode::AllowFixed => HistoryMode::AllowFixed,
                CadHistoryMode::Strict => HistoryMode::Strict,
            },
        }
    }

    fn select<'d>(&self, design: &'d Design) -> Result<&'d Part, Fault> {
        let parts = design.parts();
        let selected = match (self.part, parts) {
            (None, [part]) => return Ok(part),
            (None, _) => "select one part with --cad-part".to_owned(),
            (Some(name), _) => {
                if let Some(part) = parts.iter().find(|p| p.name().as_str() == name) {
                    return Ok(part);
                }
                format!("no part named {name:?}")
            }
        };
        let names: Vec<_> = parts.iter().map(|p| p.name().as_str()).collect();
        Err(fault(format!(
            "{selected}. Available parts: {}",
            names.join(", ")
        )))
    }

    pub fn freecad(self, verified: &Verified) -> Result<FreeCadFile, ExportFailure> {
        let design = verified.design();
        let selected = self.part.map(|_| self.select(design)).transpose()?;
        let assembly = verified.fcstd_model(selected.map(Part::name))?;
        let name = self.part.unwrap_or(design.name().as_str());
        match editable_freecad(self.source, design, self.part, &assembly, self.mode) {
            Ok(file) => Ok(file),
            Err(losses) if self.mode == HistoryMode::Strict => {
                let hint = if self.part.is_none() {
                    "Pass --cad-history allow-fixed (the default) to fall back to numeric/fixed geometry, or select one part with --cad-part <name>."
                } else {
                    "Pass --cad-history allow-fixed (the default) to fall back to numeric/fixed geometry."
                };
                Err(ExportFailure::cad_history_refused(
                    refusal(
                        &format!("strict FreeCAD history refused for {name}"),
                        &losses,
                    ),
                    hint,
                ))
            }
            Err(losses) => Ok(FreeCadFile::Numeric {
                document: WrittenFcstd::write(&assembly)?,
                losses,
            }),
        }
    }

    /// Fusion files hold the whole design unless somebody selects a part. The others hold one part
    fn prepare(
        &self,
        verified: &Verified,
        formats: &[CadFormat],
    ) -> Result<CadSubject, ExportFailure> {
        let is_whole = self.part.is_none()
            && verified.design().parts().len() > 1
            && formats.iter().all(|own| matches!(own, CadFormat::F3d));
        if is_whole {
            let assembly = self.prepare_assembly(verified)?;
            return Ok(CadSubject::Assembly(assembly));
        }
        self.prepare_part(verified, formats).map(CadSubject::Part)
    }

    fn prepare_assembly(&self, verified: &Verified) -> Result<CadAssembly, ExportFailure> {
        let design = verified.design();
        let name = design.name().as_str();
        let assembly = verified.fcstd_model(None)?;
        let found = assembly::assemble(self.source, design, &assembly)
            .map_err(|why| fault(format!("design {name}: {why}")))?;
        let refused = [&found.losses[..], &found.lost_sizes].concat();
        if self.mode == HistoryMode::Strict && !refused.is_empty() {
            return Err(ExportFailure::cad_history_refused(
                refusal(&format!("strict CAD history refused for {name}"), &refused),
                ALLOW_FIXED_ASSEMBLY,
            ));
        }
        Ok(CadAssembly {
            name: name.into(),
            found: Box::new(found),
            mode: self.mode,
        })
    }

    fn prepare_part(
        &self,
        verified: &Verified,
        formats: &[CadFormat],
    ) -> Result<CadPart, ExportFailure> {
        let design = verified.design();
        let part = self.select(design)?;
        let name = part.name().as_str();
        // part writers use definition coordinates, before assembly and print placement
        let bodies = part.bodies();
        let solids: Vec<_> = bodies.iter().map(|b| b.solid().kernel()).collect();
        let solid = Solid::join_all(&solids).map_err(|e| fault(e.to_string()))?;
        let pieces_after = solid.bodies().map(|v| v.len()).ok();
        let disconnected = pieces_after.is_some_and(|n| n > 1);
        let any_single_solid_only = formats
            .iter()
            .any(|f| matches!(f, CadFormat::Ipt | CadFormat::Sldprt));
        let bodies_merged = bodies.len() > 1 && pieces_after.is_none_or(|n| n < bodies.len());
        let history = if bodies.len() > 1 {
            Err(vec![multi_body_transfer(name, &bodies, bodies_merged)])
        } else {
            rebuild(self.source, design, name, &solid).and_then(|(model, key, omitted)| {
                Ok(Construction::History {
                    model: Box::new(model),
                    key,
                    mode: self.mode,
                    omitted: omitted.allowed_in(self.mode)?,
                })
            })
        };
        let construction = match history {
            Ok(history) => history,
            Err(losses) if self.mode == HistoryMode::Strict => {
                let hint = if disconnected && any_single_solid_only {
                    "Export --step without --cad-history strict, or use --fcstd or --f3d with --cad-history allow-fixed (Inventor and SOLIDWORKS require one connected solid)."
                } else if bodies.len() > 1 {
                    "Pass --cad-history allow-fixed (the default) to write a checked fixed solid, or export --step without --cad-history strict (or --fcstd with --cad-history allow-fixed) to keep separate bodies and colors."
                } else {
                    "Pass --cad-history allow-fixed (the default) to allow checked intermediate or fixed solids."
                };
                return Err(ExportFailure::cad_history_refused(
                    refusal(
                        &format!("strict CAD history refused for part {name}"),
                        &losses,
                    ),
                    hint,
                ));
            }
            Err(losses) => Construction::Fixed { losses },
        };
        Ok(CadPart {
            name: name.into(),
            solid: Box::new(solid),
            pieces: pieces_after,
            bodies_merged,
            construction,
        })
    }
}

const ALLOW_FIXED_ASSEMBLY: &str = "Pass --cad-history allow-fixed (the default) to fix only what this format cannot keep, or select one part with --cad-part <name>.";

pub struct CadExportWanted<'a> {
    request: CadRequest<'a>,
    pub first: &'a CadOutput,
    rest: Vec<&'a CadOutput>,
}

impl<'a> CadExportWanted<'a> {
    pub fn of(args: &'a CadArgs, request: CadRequest<'a>) -> Option<Self> {
        let mut outputs = [&args.ipt, &args.sldprt, &args.f3d].into_iter().flatten();
        Some(Self {
            request,
            first: outputs.next()?,
            rest: outputs.collect(),
        })
    }

    pub fn outputs(&self) -> impl Iterator<Item = &'a CadOutput> + '_ {
        std::iter::once(self.first).chain(self.rest.iter().copied())
    }

    pub fn prepare(&self, verified: &Verified) -> Result<CadSubject, ExportFailure> {
        let formats: Vec<_> = self.outputs().map(|output| output.format).collect();
        self.request.prepare(verified, &formats)
    }
}

pub enum FreeCadFile {
    Authored {
        document: WrittenFcstd,
        editability: Editability,
        transfers: Vec<Transfer>,
    },
    Numeric {
        document: WrittenFcstd,
        losses: Vec<Transfer>,
    },
}

impl FreeCadFile {
    pub fn document(&self) -> &WrittenFcstd {
        match self {
            Self::Authored { document, .. } | Self::Numeric { document, .. } => document,
        }
    }

    pub fn editability(&self) -> &'static str {
        match self {
            Self::Authored { editability, .. } => editability.as_str(),
            Self::Numeric { document, .. } if document.feature_count() == 0 => "fixed_solid",
            Self::Numeric { document, .. } if document.surface_count() > 0 => "numeric_and_fixed",
            Self::Numeric { .. } => "numeric_features",
        }
    }

    pub fn transfers(&self) -> &[Transfer] {
        match self {
            Self::Authored { transfers, .. } => transfers,
            Self::Numeric { losses, .. } => losses,
        }
    }
}

fn multi_body_transfer(name: &str, bodies: &[Body], merged: bool) -> Transfer {
    let names: Vec<_> = bodies.iter().map(|b| b.name().as_str()).collect();
    let mut filaments = Vec::new();
    for body in bodies {
        for filament in body.filaments() {
            let label = filament.name();
            if !filaments.contains(&label) {
                filaments.push(label);
            }
        }
    }
    let (reason, detail) = if merged {
        let detail = if filaments.is_empty() {
            format!(
                "{} bodies ({}) were merged into one solid; separate body boundaries and names were not kept",
                bodies.len(),
                names.join(", "),
            )
        } else {
            format!(
                "{} bodies ({}) were merged into one solid; separate body boundaries, names and filament colors ({}) were not kept",
                bodies.len(),
                names.join(", "),
                filaments.join(", "),
            )
        };
        ("bodies_merged", detail)
    } else {
        let detail = if filaments.is_empty() {
            format!(
                "{} bodies ({}) kept separate geometry, but body names were not kept",
                bodies.len(),
                names.join(", "),
            )
        } else {
            format!(
                "{} bodies ({}) kept separate geometry, but body names and filament colors ({}) were not kept",
                bodies.len(),
                names.join(", "),
                filaments.join(", "),
            )
        };
        ("body_metadata_omitted", detail)
    };
    Transfer {
        item: name.into(),
        property: "bodies",
        origin: Origin::Authored,
        outcome: Outcome::Unsupported,
        reason,
        consequence: Some(detail),
        remedy: Some("use --step or --fcstd to keep separate bodies and colors"),
    }
}

fn fault(reason: String) -> Fault {
    Fault::new(FaultCode::File, "CAD export", reason)
}

fn refusal(message: &str, reasons: &[Transfer]) -> String {
    let mut text = message.to_owned();
    for reason in reasons {
        text.push_str(&format!(
            "\n  {} {}: {}",
            reason.item, reason.property, reason.reason
        ));
        if let Some(detail) = &reason.consequence {
            text.push_str(&format!(" ({detail})"));
        }
        if let Some(remedy) = reason.remedy {
            text.push_str(&format!(" [{remedy}]"));
        }
    }
    text
}

fn omission(t: &parametric::Transfer) -> Transfer {
    transfer(t, "capture_omission")
}

fn transfer(t: &parametric::Transfer, reason: &'static str) -> Transfer {
    Transfer {
        item: t.of.to_string(),
        property: t.what.as_str(),
        origin: t.origin.into(),
        outcome: match t.outcome {
            parametric::Outcome::Unsupported => Outcome::Unsupported,
            parametric::Outcome::Missing => Outcome::Missing,
            parametric::Outcome::Fixed => Outcome::Fixed,
            parametric::Outcome::Approximated => Outcome::Approximated,
            parametric::Outcome::Invalidated => Outcome::Invalidated,
            parametric::Outcome::Translated => Outcome::Translated,
            parametric::Outcome::Preserved => Outcome::Preserved,
        },
        reason,
        consequence: Some(t.why.clone()),
        remedy: None,
    }
}

/// Adds the sizes that a model lost. They take the place of what a writer told of them, as the one for
/// Fusion finds them in the model as well
fn tell_lost_sizes(transfers: &mut Vec<Transfer>, sizes: &[Transfer]) {
    let is_told = |own: &Transfer| sizes.iter().any(|size| size.consequence == own.consequence);
    transfers.retain(|own| !is_told(own));
    transfers.extend_from_slice(sizes);
}

fn history_loss(name: &str, reason: &'static str, detail: String) -> Vec<Transfer> {
    vec![Transfer {
        item: name.into(),
        property: "history",
        origin: Origin::Generated,
        outcome: Outcome::Unsupported,
        reason,
        consequence: Some(detail),
        remedy: None,
    }]
}

fn edit_of(parameters: &Parameters, name: &str, value: &InputValue) -> Result<Edit, String> {
    let key = name.parse::<Key>().map_err(|e| e.to_string())?;
    // value() also recognizes choices, which are absent from formulas().
    if parameters.value(&key).is_err() {
        return Err(format!("no CAD parameter for {key} in the captured scope"));
    }
    let choose = |label: &str| {
        let mut choices = parameters.choices();
        let (_, labels, _) = choices
            .find(|(name, _, _)| **name == key)
            .ok_or_else(|| format!("{key} is not a choice in the captured scope"))?;
        if !labels.iter().any(|own| own == label) {
            return Err(format!("only {key} = {} is captured", labels.join(", ")));
        }
        Ok(Edit::Choice(key.clone(), label.into()))
    };
    let edit = |formula| Ok(Edit::Parameter(key.clone(), formula));
    match value {
        InputValue::Quantity(q) => edit(Formula::value(*q)),
        InputValue::Count(n) => {
            // Shared IR stores bounded integers as dimensionless formulas with i32 bounds.
            let count = i32::try_from(*n)
                .map_err(|_| format!("{key}={n} exceeds the CAD integer range"))?;
            edit(Formula::number(f64::from(count)))
        }
        InputValue::Choice(label) => choose(label),
        InputValue::Switch(on) if parameters.selected(&key).is_some() => choose(&on.to_string()),
        InputValue::Switch(on) => edit(Formula::number(f64::from(*on))),
        _ => Err(format!("unsupported CAD input type for {key}")),
    }
}

/// A design or a part of it as the source describes it, with the sizes of the verified one
struct Captured {
    model: ParametricModel,
    omitted: Omitted,
}

/// What a model leaves out
#[derive(Clone, Debug, Default)]
struct Omitted {
    /// What changes a shape, or a place unless only a part is wanted
    losses: Vec<Transfer>,
    /// The named sizes that the steps only have as numbers
    sizes: Vec<Transfer>,
    /// What changes none of these
    notes: Vec<Transfer>,
}

impl Omitted {
    fn of(model: &ParametricModel, all: &[parametric::Transfer], is_part: bool) -> Self {
        let mut own = Self::default();
        for t in all {
            let list = match t.what {
                _ if t.is_lost_size() => &mut own.sizes,
                IntentKind::Requirements => &mut own.notes,
                // only a selected definition is independent of its assembly relationships
                IntentKind::Places | IntentKind::Mates if is_part => &mut own.notes,
                _ if t.is_fixed_choice() => &mut own.notes,
                _ => &mut own.losses,
            };
            let mut told = omission(t);
            if let (ItemId::Part(_), Some(name)) = (t.of, model.name_of(t.of)) {
                told.item = name;
            }
            list.push(told);
        }
        own
    }

    fn all(&self) -> Vec<Transfer> {
        [&self.losses[..], &self.sizes, &self.notes].concat()
    }

    fn allowed_in(self, mode: HistoryMode) -> Result<Self, Vec<Transfer>> {
        match mode {
            HistoryMode::Strict if !self.sizes.is_empty() => Err(self.sizes),
            HistoryMode::Strict | HistoryMode::AllowFixed => Ok(self),
        }
    }
}

fn capture(
    source: &Source,
    design: &Design,
    selected: Option<&str>,
) -> Result<(Rebuilt, Omitted), Vec<Transfer>> {
    let Captured { model, omitted } = capture_model(source, design, selected)?;
    if !omitted.losses.is_empty() {
        return Err(omitted.all());
    }
    let name = selected.unwrap_or(design.name().as_str());
    let rebuilt = model.rebuild();
    let rebuilt = rebuilt.map_err(|e| history_loss(name, "rebuild_failed", e.to_string()))?;
    Ok((rebuilt, omitted))
}

fn capture_model(
    source: &Source,
    design: &Design,
    selected: Option<&str>,
) -> Result<Captured, Vec<Transfer>> {
    let name = selected.unwrap_or(design.name().as_str());
    let loss = |reason, detail| history_loss(name, reason, detail);
    let failed = |detail| loss("rebuild_failed", detail);
    let mut keys = BTreeMap::new();
    for part in design.parts() {
        let raw = part.name().as_str();
        let key = part_key(raw).map_err(|e| failed(e.to_string()))?;
        if let Some(prev) = keys.insert(key.clone(), raw) {
            return Err(failed(format!(
                "part name {raw:?} collides with {prev:?} as key {key}"
            )));
        }
    }
    let model_key = part_key(design.name().as_str()).map_err(|e| failed(e.to_string()))?;
    // a selection can decide which parts there are, and may only work with the sizes set with it, so
    // the capture starts from all of them
    let sizes: Vec<_> = design
        .inputs()
        .iter()
        .filter(|input| !input.is_default())
        .filter_map(|input| {
            let value = match input.value() {
                InputValue::Quantity(size) => size.to_string(),
                InputValue::Count(count) => count.to_string(),
                InputValue::Choice(label) => label.clone(),
                InputValue::Switch(is_on) => is_on.to_string(),
                _ => return None,
            };
            Some((input.name().to_string(), value))
        })
        .collect();
    let no_assets: feruscad_lang::ReadFile<'_> = &|_| Err(std::io::ErrorKind::NotFound.into());
    let captured = match selected {
        Some(name) => lower_part_at(
            source,
            model_key,
            part_key(name).map_err(|e| failed(e.to_string()))?,
            &sizes,
            design.printer(),
            no_assets,
        ),
        None => lower_at(source, model_key, &sizes, design.printer(), no_assets),
    };
    let (mut model, omitted) = match captured {
        Ok(Capture::Complete(model)) => (model, Omitted::default()),
        Ok(Capture::Partial(partial)) => {
            let all = partial.omissions().to_vec();
            let model = partial.into_partial_model();
            let omitted = Omitted::of(&model, &all, selected.is_some());
            (model, omitted)
        }
        Err(Error::Model(error, notes)) => {
            let summary = if matches!(error, ModelError::Empty) && !notes.is_empty() {
                "no part could be captured for editable history".into()
            } else {
                error.to_string()
            };
            let mut losses = loss("capture_failed", summary);
            losses.extend(notes.iter().map(omission));
            return Err(losses);
        }
        Err(Error::Language(errors)) => {
            let why = errors
                .iter()
                .map(|d| d.render(source))
                .collect::<Vec<_>>()
                .join("\n");
            return Err(loss("capture_failed", why));
        }
        Err(Error::Formula(error)) => return Err(loss("capture_failed", error.to_string())),
    };
    // the verified build has already resolved precedence and converted units
    let refused = |names: &str, why: String| {
        let mut all = omitted.all();
        all.extend(failed(format!("cannot apply --set {names}: {why}")));
        all
    };
    let mut edits = Vec::new();
    for input in design.inputs().iter().filter(|input| !input.is_default()) {
        if selected.is_some()
            && omitted.losses.is_empty()
            && input
                .name()
                .parse::<Key>()
                .ok()
                .is_none_or(|key| model.parameters().value(&key).is_err())
        {
            continue;
        }
        match edit_of(model.parameters(), input.name(), input.value()) {
            Ok(edit) => edits.push(edit),
            Err(why) => return Err(refused(input.name(), why)),
        }
    }
    match model.with_edits(&edits) {
        Ok(edited) => model = edited,
        Err(why) => {
            let names: Vec<_> = edits.iter().map(|edit| edit.name().as_str()).collect();
            return Err(refused(&names.join(", "), why.to_string()));
        }
    }
    Ok(Captured { model, omitted })
}

fn rebuild(
    source: &Source,
    design: &Design,
    name: &str,
    verified: &Solid,
) -> Result<(Rebuilt, Key, Omitted), Vec<Transfer>> {
    let (rebuilt, omitted) = capture(source, design, Some(name))?;
    let failed = |detail| history_loss(name, "rebuild_failed", detail);
    let key = part_key(name).map_err(|e| failed(e.to_string()))?;
    let part = rebuilt
        .part(&key)
        .ok_or_else(|| failed(format!("no rebuilt part named {name}")))?;
    let Some(body) = part.single_body() else {
        let names: Vec<_> = part.body_names().map(Key::as_str).collect();
        return Err(history_loss(
            name,
            "multiple_bodies",
            format!(
                "editable history needs one body, found {} ({})",
                names.len(),
                names.join(", ")
            ),
        ));
    };
    let actual = &body.solid;
    if !body.matches_solid(verified) {
        let (a, b) = (actual.bounds(), verified.bounds());
        let (v, expected) = (actual.volume(), verified.volume());
        return Err(history_loss(
            name,
            "geometry_mismatch",
            format!(
                "rebuilt geometry (bounds {a:?}, volume {v} mm³) differs from verified geometry (bounds {b:?}, volume {expected} mm³)"
            ),
        ));
    }
    Ok((rebuilt, key, omitted))
}

fn editable_freecad(
    source: &Source,
    design: &Design,
    selected: Option<&str>,
    assembly: &FcstdModel,
    mode: HistoryMode,
) -> Result<FreeCadFile, Vec<Transfer>> {
    let name = selected.unwrap_or(design.name().as_str());
    for part in &assembly.parts {
        if part.bodies.len() != 1 {
            let bodies: Vec<_> = part.bodies.iter().map(|b| b.name.to_string()).collect();
            return Err(history_loss(
                &part.name.to_string(),
                "multiple_bodies",
                format!(
                    "editable history needs one body, found {} ({})",
                    bodies.len(),
                    bodies.join(", ")
                ),
            ));
        }
    }
    let (rebuilt, omitted) = capture(source, design, selected)?;
    let omitted = omitted.allowed_in(mode)?;
    let key = |label: &str| {
        part_key(label).map_err(|e| history_loss(label, "rebuild_failed", e.to_string()))
    };
    // request complete history even for allow-fixed. The SDK handles any fallback
    // in the same scope, retaining the original bodies, paint and numeric features
    let (file, report) = match selected {
        Some(label) => rebuilt.write_editable_freecad_part(assembly, key(label)?, mode),
        None => {
            let mut keys = HashMap::with_capacity(assembly.parts.len());
            for part in &assembly.parts {
                keys.insert(part.name.clone(), key(&part.name.to_string())?);
            }
            rebuilt.write_editable_freecad(assembly, &keys, mode)
        }
    }
    .map_err(|e| history_loss(name, "history_writer_failed", e.to_string()))?;
    let transfers = report
        .iter()
        .map(|t| {
            let mut entry = transfer(t, "freecad_history");
            if let Some(label) = rebuilt.model().name_of(t.of) {
                entry.item = label;
            }
            entry
        })
        .collect();
    Ok(FreeCadFile::Authored {
        document: file.into(),
        editability: Editability::of(ParametricEditability::EditableHistory, &omitted.sizes),
        transfers,
    })
}

/// What the CAD files of one export hold
pub enum CadSubject {
    Part(CadPart),
    Assembly(CadAssembly),
}

impl CadSubject {
    pub fn write(&self, format: CadFormat) -> Result<CadFile, ExportFailure> {
        match self {
            Self::Part(part) => part.write(format),
            Self::Assembly(assembly) => assembly.write(format),
        }
    }
}

/// All parts of a design at their places
pub struct CadAssembly {
    name: String,
    found: Box<Assembled>,
    mode: HistoryMode,
}

impl CadAssembly {
    fn write(&self, format: CadFormat) -> Result<CadFile, ExportFailure> {
        let whole = ExportScope::WholeModel;
        let file = export_parametric_scope(&self.found.model, &whole, format.target(), self.mode);
        let file = file.map_err(|error| {
            let subject = format!("{} design {}", format.application(), self.name);
            match &error {
                ParametricExportError::StrictHistoryRefused { reasons, .. } => {
                    ExportFailure::cad_history_refused(
                        refusal(&format!("{subject}: cannot keep everything"), reasons),
                        ALLOW_FIXED_ASSEMBLY,
                    )
                }
                _ => fault(format!("{subject}: {error}")).into(),
            }
        })?;
        let Some(mut relationships) = file.relationships else {
            let why = format!(
                "{} design {}: no relationships",
                format.application(),
                self.name
            );
            return Err(fault(why).into());
        };
        for own in &self.found.dropped {
            relationships.lose(own.clone());
        }
        for own in &self.found.unknown {
            relationships.not_captured(own);
        }
        let mut transfers = relationships.transfers();
        transfers.extend(file.transfers);
        transfers.extend_from_slice(&self.found.losses);
        tell_lost_sizes(&mut transfers, &self.found.lost_sizes);
        transfers.extend_from_slice(&self.found.notes);
        Ok(CadFile {
            format,
            holds: CadHolds::Design {
                name: self.name.clone(),
                counts: relationships.counts(),
            },
            bytes: file.bytes,
            editability: Editability::of(file.editability, &self.found.lost_sizes),
            transfers,
        })
    }
}

pub struct CadPart {
    name: String,
    solid: Box<Solid>,
    pieces: Option<usize>,
    bodies_merged: bool,
    construction: Construction,
}

enum Construction {
    History {
        model: Box<Rebuilt>,
        key: Key,
        mode: HistoryMode,
        omitted: Omitted,
    },
    Fixed {
        losses: Vec<Transfer>,
    },
}

/// What a CAD file holds
pub enum CadHolds {
    Part(String),
    Design {
        name: String,
        counts: RelationshipCounts,
    },
}

pub struct CadFile {
    pub format: CadFormat,
    pub holds: CadHolds,
    pub bytes: Vec<u8>,
    pub editability: Editability,
    pub transfers: Vec<Transfer>,
}

pub enum Editability {
    Parametric(ParametricEditability),
    /// All steps are editable, and some named sizes are only numbers in them
    SomeSizesLost,
    // Legacy label for direct solid exports and disconnected geometry.
    FixedSolid,
}

impl Editability {
    fn of(steps: ParametricEditability, lost_sizes: &[Transfer]) -> Self {
        match steps {
            ParametricEditability::EditableHistory if !lost_sizes.is_empty() => Self::SomeSizesLost,
            steps => Self::Parametric(steps),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Parametric(ParametricEditability::EditableHistory) => "editable_history",
            Self::Parametric(ParametricEditability::CheckedIntermediateSolid) => {
                "checked_intermediate_solid"
            }
            Self::Parametric(ParametricEditability::CheckedFixedSolid) => "checked_fixed_solid",
            Self::SomeSizesLost => "editable_history_with_lost_sizes",
            Self::FixedSolid => "fixed_solid",
        }
    }
}

impl CadPart {
    fn require_connected_solid(&self, format: CadFormat) -> Result<(), Fault> {
        let flag = match format {
            CadFormat::Ipt => "--ipt",
            CadFormat::Sldprt => "--sldprt",
            CadFormat::F3d => return Ok(()),
        };
        if let Some(pieces) = self.pieces
            && pieces != 1
        {
            return Err(fault(format!(
                "{} part {}: needs one connected solid, found {}; omit {flag} for this part",
                format.application(),
                self.name,
                pieces,
            )));
        }
        Ok(())
    }

    fn write_fixed(&self, format: CadFormat, losses: &[Transfer]) -> Result<CadFile, Fault> {
        let part = &self.name;
        let made = match format {
            CadFormat::Ipt => fixed_inventor(self),
            CadFormat::Sldprt => fixed_solidworks(self),
            CadFormat::F3d => fixed_fusion(self),
        };
        let (bytes, mut transfers) =
            made.map_err(|why| fault(format!("{} part {part}: {why}", format.application())))?;
        if self.bodies_merged {
            for transfer in &mut transfers {
                if transfer.property == "solid"
                    && matches!(transfer.outcome, Outcome::Preserved | Outcome::Translated)
                {
                    transfer.outcome = Outcome::Approximated;
                    transfer.reason = "bodies_merged";
                    transfer.consequence =
                        Some("outer solid is the union of the merged bodies".into());
                }
            }
        }
        transfers.extend_from_slice(losses);
        Ok(CadFile {
            format,
            holds: CadHolds::Part(part.clone()),
            bytes,
            editability: Editability::FixedSolid,
            transfers,
        })
    }

    pub fn write(&self, format: CadFormat) -> Result<CadFile, ExportFailure> {
        self.require_connected_solid(format)?;
        let part = &self.name;
        let (model, key, mode, omitted) = match &self.construction {
            Construction::Fixed { losses } => return Ok(self.write_fixed(format, losses)?),
            Construction::History {
                model,
                key,
                mode,
                omitted,
            } => (model, key, *mode, omitted),
        };
        let mut file = match export_parametric(model, key, format.target(), mode) {
            Ok(file) => file,
            Err(error) => {
                let Some(reasons) = unsupported(&error, model, key, format.target()) else {
                    let why = format!("{} part {part}: {error}", format.application());
                    return Err(fault(why).into());
                };
                if mode == HistoryMode::AllowFixed {
                    let mut losses = omitted.all();
                    let why = error.to_string();
                    losses.extend(history_loss(part, "history_writer_failed", why));
                    losses.extend(reasons);
                    return Ok(self.write_fixed(format, &losses)?);
                }
                let message = match format {
                    CadFormat::Ipt => format!("strict Inventor history refused for {key}"),
                    CadFormat::Sldprt | CadFormat::F3d => format!(
                        "{} cannot retain the complete history of {key}",
                        format.application()
                    ),
                };
                let why = refusal(&message, &reasons);
                return Err(ExportFailure::cad_history_refused(
                    format!("{} part {part}: {why}", format.application()),
                    "Pass --cad-history allow-fixed (the default) to allow checked intermediate or fixed solids.",
                ));
            }
        };
        file.transfers.extend_from_slice(&omitted.notes);
        tell_lost_sizes(&mut file.transfers, &omitted.sizes);
        if key.as_str() != part {
            file.transfers.push(Transfer {
                item: part.clone(),
                property: "name",
                origin: Origin::Authored,
                outcome: Outcome::Translated,
                reason: "part_name_translated",
                consequence: Some(format!("written as {key} inside the CAD file")),
                remedy: None,
            });
        }
        Ok(CadFile {
            format,
            holds: CadHolds::Part(part.clone()),
            bytes: file.bytes,
            editability: match file.editability {
                ParametricEditability::CheckedFixedSolid if self.pieces.is_some_and(|n| n > 1) => {
                    Editability::FixedSolid
                }
                state => Editability::of(state, &omitted.sizes),
            },
            transfers: file.transfers,
        })
    }
}

/// What a writer refuses to keep, or nothing for an error of the writer itself, which no fixed solid
/// may hide
fn unsupported(
    error: &ParametricExportError,
    model: &Rebuilt,
    key: &Key,
    target: ParametricTarget,
) -> Option<Vec<Transfer>> {
    match error {
        ParametricExportError::StrictHistoryRefused { reasons, .. } => Some(reasons.clone()),
        ParametricExportError::Fusion(FusionExportError::Unsupported(why)) => Some(history_loss(
            key.as_str(),
            "unsupported_by_fusion",
            why.clone(),
        )),
        // this writer has one error for a solid that it cannot hold and for its own faults. Only
        // strict mode names what it refuses
        ParametricExportError::Inventor(InventorExportError::Solid(_)) => {
            match export_parametric(model, key, target, HistoryMode::Strict) {
                Err(ParametricExportError::StrictHistoryRefused { reasons, .. }) => Some(reasons),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The bytes of a file and what became of the solid in it
type Fixed = Result<(Vec<u8>, Vec<Transfer>), Box<dyn std::error::Error>>;

fn fixed_solidworks(part: &CadPart) -> Fixed {
    let out = write_solidworks_fixed(&part.name, &part.solid, Placement::STILL)?;
    Ok((out.bytes, out.transfers))
}

fn fixed_fusion(part: &CadPart) -> Fixed {
    let out = write_fusion_fixed(&part.name, &part.solid, Placement::STILL)?;
    Ok((out.bytes, out.transfers))
}

/// Inventor reads its solid from a local AP242 definition
fn fixed_inventor(part: &CadPart) -> Fixed {
    let step = match &part.construction {
        Construction::History { model, key, .. } => {
            let step = ParametricTarget::Step;
            match export_parametric(model, key, step, HistoryMode::AllowFixed) {
                Ok(file) => file.bytes,
                Err(ParametricExportError::Step(Refusal::EncodingFailed { .. })) => {
                    plain_step(part)?
                }
                Err(error) => return Err(error.into()),
            }
        }
        Construction::Fixed { .. } => plain_step(part)?,
    };
    let session = Exchange::open(Inputs::new("part.step", &step), Limits::default())?;
    let selected = session.select(Selection::Whole)?;
    let plan = session.plan(selected, Target::Ipt, Policy::Standard)?;
    let mut bytes = Vec::new();
    let artifact = plan.execute(&mut bytes, |_| {})?;
    Ok((bytes, artifact.report().transfers().to_vec()))
}

fn plain_step(part: &CadPart) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let shape = part.solid.painted();
    let group = StepGroup {
        name: "assembly".parse()?,
        children: vec![StepChild::Part(StepPart {
            name: part.name.parse()?,
            shape: &shape,
            places: vec![Placement::STILL],
        })],
    };
    let step = write_step(&group, RoundFaces::Exact, StepSchema::Ap242)?;
    if step.curved.facets > 0 {
        let word = if step.curved.facets == 1 {
            "surface"
        } else {
            "surfaces"
        };
        return Err(format!(
            "part has {} curved {word} that IPT cannot hold without facets; omit --ipt for this part",
            step.curved.facets,
        )
        .into());
    }
    Ok(step.into_text().into_bytes())
}

#[cfg(test)]
mod tests {
    use feruscad::{Design, Exceptions, Part, Printer, Solid, mm};
    use feruscad_files::parametric::HistoryMode;
    use feruscad_lang::source::Source;

    use super::{CadRequest, FreeCadFile, rebuild};

    #[test]
    fn faults_of_a_writer_are_not_taken_for_refusals() {
        use feruscad_exchange::{
            FusionExportError, FusionFault, ParametricExportError, ParametricTarget,
        };

        let source = Source::new(
            "block.fcad",
            r#"//! Block
fn build() -> Result<Design> {
    design(parts: [part("piece", rectangle(width: 20mm, height: 10mm)?.extrude(5mm)?)?])
}"#,
        );
        let block = Solid::block(mm(20.), mm(10.), mm(5.), (mm(0.), mm(0.), mm(2.5))).unwrap();
        let part = Part::new("piece", &block).unwrap();
        let design = Design::new(&Printer::unmeasured(), vec![part], vec![], vec![]).unwrap();
        let (model, _) = super::capture(&source, &design, None).unwrap();
        let key = super::part_key("piece").unwrap();
        let target = ParametricTarget::Fusion;
        let refused = |error| {
            let reasons = super::unsupported(&error, &model, &key, target)?;
            Some(reasons.iter().map(|own| own.reason).collect::<Vec<_>>())
        };
        for fault in [
            FusionFault::Encoding("a record".into()).into(),
            FusionFault::Readback("a face".into()).into(),
            FusionExportError::InvalidInput("a name".into()),
        ] {
            assert_eq!(refused(ParametricExportError::Fusion(fault)), None);
        }
        let absent = FusionExportError::Unsupported("a surface".into());
        assert_eq!(
            refused(ParametricExportError::Fusion(absent)),
            Some(vec!["unsupported_by_fusion"])
        );
        let refusal = ParametricExportError::StrictHistoryRefused {
            target,
            part: key.clone(),
            reasons: super::history_loss("piece", "no_feature", "why".into()),
        };
        assert_eq!(refused(refusal), Some(vec!["no_feature"]));
    }

    #[test]
    fn represented_choices_and_switches_use_their_parameter_types() {
        use feruscad::InputValue;
        use feruscad_files::parametric::{Formula, Key, ModelParts, Parameters, ParametricModel};

        let key = |name: &str| name.parse::<Key>().unwrap();
        let source = Source::new(
            "block.fcad",
            r#"//! Block
fn build() -> Result<Design> {
    design(parts: [part("piece", rectangle(width: 20mm, height: 10mm)?.extrude(5mm)?)?])
}"#,
        );
        let block = feruscad_lang::parametric::lower(&source, key("block"))
            .unwrap()
            .into_complete()
            .unwrap();
        let parameters = Parameters::new(vec![(key("enabled"), Formula::number(0.))])
            .unwrap()
            .with_choice(key("fit"), vec!["Loose".into(), "Snug".into()], "Loose")
            .unwrap()
            .with_choice(key("lid"), vec!["true".into(), "false".into()], "true")
            .unwrap();
        let model = ParametricModel::new(
            key("block"),
            ModelParts {
                parameters,
                parts: block.parts().to_vec(),
                ..Default::default()
            },
        )
        .unwrap();
        let edit = |name, value| super::edit_of(model.parameters(), name, &value);
        let edits = [
            edit("fit", InputValue::Choice("Snug".into())).unwrap(),
            edit("lid", InputValue::Switch(false)).unwrap(),
            edit("enabled", InputValue::Switch(true)).unwrap(),
        ];
        let edited = model.with_edits(&edits).unwrap();
        let parameters = edited.parameters();
        assert_eq!(parameters.selected(&key("fit")), Some("Snug"));
        assert_eq!(parameters.selected(&key("lid")), Some("false"));
        assert_eq!(parameters.value(&key("enabled")).unwrap().value, 1.);
        assert!(edit("enabled", InputValue::Count(i64::MAX)).is_err());
        assert!(edit("fit", InputValue::Choice("Loud".into())).is_err());
    }

    #[test]
    fn whole_and_selected_capture_use_the_design_printer() {
        let source = Source::new(
            "pin.fcad",
            r#"//! Calibrated pin
fn build() -> Result<Design> {
    let pin = circle(radius: printer.hole(8mm) / 2)?.extrude(5mm)?
    design(parts: [part("pin", pin)?])
}"#,
        );
        let printer = Printer::unmeasured().with_hole_allowance(mm(0.4)).unwrap();
        let pin = Solid::cylinder(mm(4.2), mm(5.), (mm(0.), mm(0.), mm(0.))).unwrap();
        let part = Part::new("pin", &pin).unwrap();
        let design = Design::new(&printer, vec![part], vec![], vec![]).unwrap();
        for selected in [None, Some("pin")] {
            let (rebuilt, _) = super::capture(&source, &design, selected).unwrap();
            assert_eq!(rebuilt.model().printer().unwrap().hole_compensation, 0.4);
        }
    }

    #[test]
    fn freecad_checks_even_the_last_body_before_exporting_an_assembly() {
        let source = Source::new(
            "pair.fcad",
            r#"//! Two blocks
fn build() -> Result<Design> {
    let a = rectangle(width: 20mm, height: 10mm)?.extrude(5mm)?
    let b = rectangle(width: 20mm, height: 10mm, at: (40mm, 0mm))?.extrude(5mm)?
    design(parts: [part("first", a)?, part("second", b)?])
}"#,
        );
        let block = |x| Solid::block(mm(20.), mm(10.), mm(5.), (mm(x), mm(0.), mm(2.5))).unwrap();
        let parts = vec![
            Part::new("first", &block(0.)).unwrap(),
            Part::new("second", &block(41.)).unwrap(),
        ];
        let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap();
        let verified = design
            .clone()
            .verify(&Exceptions::none())
            .unwrap_or_else(|refused| {
                let open = refused
                    .report
                    .open()
                    .map(|answer| answer.id())
                    .collect::<Vec<_>>();
                design.verify(&Exceptions::named(open)).unwrap()
            });
        let request = CadRequest {
            source: &source,
            part: None,
            mode: HistoryMode::Strict,
        };
        let Err(error) = request.freecad(&verified) else {
            panic!("strict history accepted a different second body");
        };
        assert!(error.is_refusal());
        assert!(
            error
                .reason()
                .contains("second: rebuilt placement or geometry differs"),
            "{}",
            error.reason()
        );
        let fallback = CadRequest {
            mode: HistoryMode::AllowFixed,
            ..request
        };
        let FreeCadFile::Numeric { document, losses } = fallback.freecad(&verified).unwrap() else {
            panic!("a shifted body cannot use the captured history");
        };
        assert_eq!(document.bodies().len(), 2);
        assert_eq!(losses[0].reason, "history_writer_failed");
        let saved = feruscad_files::read_fcstd(document.bytes()).unwrap();
        let second = saved
            .objects
            .iter()
            .find(|o| o.kind == "Part::Box" && o.label == "second")
            .unwrap();
        assert_eq!(second.place.map().origin.x, 31.);
    }

    #[test]
    fn a_shift_or_a_missing_hole_invalidates_the_capture() {
        let source = Source::new(
            "test.fcad",
            r#"//! Block
fn build() -> Result<Design> {
    design(parts: [part("piece", rectangle(width: 20mm, height: 10mm)?.extrude(5mm)?)?])
}"#,
        );
        let block = |x| Solid::block(mm(20.), mm(10.), mm(5.), (mm(x), mm(0.), mm(2.5))).unwrap();
        let drill = Solid::cylinder(mm(1.), mm(7.), (mm(0.), mm(0.), mm(-1.))).unwrap();
        for shape in [block(1.), block(0.).cut(&drill).unwrap()] {
            let part = Part::new("piece", &shape).unwrap();
            let design = Design::new(&Printer::unmeasured(), vec![part], vec![], vec![]).unwrap();
            let losses = rebuild(&source, &design, "piece", shape.kernel()).unwrap_err();
            assert_eq!(losses[0].reason, "geometry_mismatch", "{losses:?}");
        }
    }

    #[test]
    fn an_equal_volume_moved_or_rotated_hole_invalidates_the_capture() {
        let moved_source = Source::new(
            "moved.fcad",
            r#"//! Plate with one hole
fn build() -> Result<Design> {
    let s = rectangle(width: 60mm, height: 40mm)?.extrude(5mm)?
    let s = s.drill(at: (-15mm, 0mm, 5mm), way: -Z, radius: 3mm)?
    design(parts: [part("piece", s)?])
}"#,
        );
        let plate = Solid::block(mm(60.), mm(40.), mm(5.), (mm(0.), mm(0.), mm(2.5))).unwrap();
        let right_hole = Solid::cylinder(mm(3.), mm(7.), (mm(15.), mm(0.), mm(-1.))).unwrap();
        let moved = plate.cut(&right_hole).unwrap();
        let part = Part::new("piece", &moved).unwrap();
        let design = Design::new(&Printer::unmeasured(), vec![part], vec![], vec![]).unwrap();
        let losses = rebuild(&moved_source, &design, "piece", moved.kernel()).unwrap_err();
        assert_eq!(losses[0].reason, "geometry_mismatch", "{losses:?}");

        // same bounds, volume and center of mass; only symmetric difference distinguishes them
        let pair_source = Source::new(
            "pair.fcad",
            r#"//! Plate with symmetric holes on X
fn build() -> Result<Design> {
    let s = rectangle(width: 60mm, height: 60mm)?.extrude(5mm)?
    let s = s.drill(at: (-15mm, 0mm, 5mm), way: -Z, radius: 3mm)?
    let s = s.drill(at: (15mm, 0mm, 5mm), way: -Z, radius: 3mm)?
    design(parts: [part("piece", s)?])
}"#,
        );
        let square = Solid::block(mm(60.), mm(60.), mm(5.), (mm(0.), mm(0.), mm(2.5))).unwrap();
        let hole_a = Solid::cylinder(mm(3.), mm(7.), (mm(0.), mm(-15.), mm(-1.))).unwrap();
        let hole_b = Solid::cylinder(mm(3.), mm(7.), (mm(0.), mm(15.), mm(-1.))).unwrap();
        let rotated = square.cut(&hole_a).unwrap().cut(&hole_b).unwrap();
        let part = Part::new("piece", &rotated).unwrap();
        let design = Design::new(&Printer::unmeasured(), vec![part], vec![], vec![]).unwrap();
        let losses = rebuild(&pair_source, &design, "piece", rotated.kernel()).unwrap_err();
        assert_eq!(losses[0].reason, "geometry_mismatch", "{losses:?}");
    }
}
