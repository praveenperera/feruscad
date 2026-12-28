//! One verified part, with as much of its construction as each CAD writer can retain

use std::collections::BTreeMap;
use std::path::PathBuf;

use feruscad::{Body, Design, Fault, FaultCode, InputValue, Part, Verified};
use feruscad_exchange::{
    Exchange, FusionEditability, FusionExportError, Inputs, InventorEditability,
    InventorExportError, Limits, Origin, Outcome, Policy, Selection, SolidworksEditability,
    SolidworksExportError, Target, Transfer, export_inventor, write_fusion, write_fusion_fixed,
    write_solidworks, write_solidworks_fixed,
};
use feruscad_files::parametric::{self, Formula, HistoryMode, IntentKind, Key, Rebuilt};
use feruscad_files::{RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step};
use feruscad_kernel::{Placement, ShapeErrorKind, Solid};
use feruscad_lang::parametric::{Capture, Error, lower_part, part_key};
use feruscad_lang::source::Source;

use crate::args::{CadArgs, CadHistoryMode};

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

pub struct CadExportWanted<'a> {
    source: &'a Source,
    part: Option<&'a str>,
    mode: HistoryMode,
    pub first: &'a CadOutput,
    rest: Vec<&'a CadOutput>,
}

impl<'a> CadExportWanted<'a> {
    pub fn of(args: &'a CadArgs, source: &'a Source) -> Option<Self> {
        let mut outputs = [&args.ipt, &args.sldprt, &args.f3d].into_iter().flatten();
        Some(Self {
            first: outputs.next()?,
            rest: outputs.collect(),
            source,
            part: args.cad_part.as_deref(),
            mode: match args.cad_history {
                CadHistoryMode::AllowFixed => HistoryMode::AllowFixed,
                CadHistoryMode::Strict => HistoryMode::Strict,
            },
        })
    }

    pub fn outputs(&self) -> impl Iterator<Item = &'a CadOutput> + '_ {
        std::iter::once(self.first).chain(self.rest.iter().copied())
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

    pub fn prepare(&self, verified: &Verified) -> Result<CadPart, Fault> {
        let design = verified.design();
        let part = self.select(design)?;
        let name = part.name().as_str();
        // part writers use definition coordinates, before assembly and print placement
        let bodies = part.bodies();
        let solids: Vec<_> = bodies.iter().map(|b| b.solid().kernel()).collect();
        let solid = Solid::join_all(&solids).map_err(|e| fault(e.to_string()))?;
        let pieces_after = solid.bodies().map(|v| v.len()).ok();
        let bodies_merged = bodies.len() > 1 && pieces_after.is_none_or(|n| n < bodies.len());
        let construction = if bodies.len() > 1 {
            let loss = multi_body_transfer(name, &bodies, bodies_merged);
            if self.mode == HistoryMode::Strict {
                return Err(fault(refusal("strict CAD history refused", &[loss])));
            }
            Construction::Fixed { losses: vec![loss] }
        } else {
            match rebuild(self.source, design, name, &solid) {
                Ok((model, key, notes)) => Construction::History {
                    model: Box::new(model),
                    key,
                    mode: self.mode,
                    notes,
                },
                Err(losses) if self.mode == HistoryMode::Strict => {
                    return Err(fault(refusal(
                        &format!("strict CAD history refused for part {name}"),
                        &losses,
                    )));
                }
                Err(losses) => Construction::Fixed { losses },
            }
        };
        Ok(CadPart {
            name: name.into(),
            solid: Box::new(solid),
            bodies_merged,
            construction,
        })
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
    Transfer {
        item: t.of.to_string(),
        property: t.what.as_str(),
        origin: match t.origin {
            parametric::Origin::Authored => Origin::Authored,
            parametric::Origin::Generated => Origin::Generated,
            parametric::Origin::Imported => Origin::Imported,
            parametric::Origin::Inferred => Origin::Inferred,
        },
        outcome: match t.outcome {
            parametric::Outcome::Unsupported => Outcome::Unsupported,
            parametric::Outcome::Missing => Outcome::Missing,
            parametric::Outcome::Fixed => Outcome::Fixed,
            parametric::Outcome::Approximated => Outcome::Approximated,
            parametric::Outcome::Invalidated => Outcome::Invalidated,
            parametric::Outcome::Translated => Outcome::Translated,
            parametric::Outcome::Preserved => Outcome::Preserved,
        },
        reason: "capture_omission",
        consequence: Some(t.why.clone()),
        remedy: None,
    }
}

fn rebuild(
    source: &Source,
    design: &Design,
    name: &str,
    verified: &Solid,
) -> Result<(Rebuilt, Key, Vec<Transfer>), Vec<Transfer>> {
    let loss = |reason, detail| {
        vec![Transfer {
            item: name.into(),
            property: "history",
            origin: Origin::Generated,
            outcome: Outcome::Unsupported,
            reason,
            consequence: Some(detail),
            remedy: None,
        }]
    };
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
    let key = part_key(name).map_err(|e| failed(e.to_string()))?;
    let (mut model, notes) = match lower_part(source, model_key, key.clone()) {
        Ok(Capture::Complete(model)) => (model, Vec::new()),
        Ok(Capture::Partial(partial)) => {
            // part files export one solid in local coordinates, so omitted
            // placement, filament, mate and requirement notes do not affect it
            let only_non_shape = partial.omissions().iter().all(|t| {
                matches!(
                    t.what,
                    IntentKind::Places | IntentKind::Requirements | IntentKind::Mates
                )
            });
            let notes: Vec<_> = partial.omissions().iter().map(omission).collect();
            if !only_non_shape {
                return Err(notes);
            }
            (partial.into_partial_model(), notes)
        }
        Err(Error::Model(error, notes)) => {
            let mut losses = loss("capture_failed", error.to_string());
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
    for input in design.inputs().iter().filter(|input| !input.is_default()) {
        let Some((key, _)) = model
            .parameters()
            .formulas()
            .iter()
            .find(|(key, _)| key.as_str() == input.name())
        else {
            continue;
        };
        let InputValue::Quantity(value) = input.value() else {
            return Err(failed(format!("no numeric CAD parameter for {key}")));
        };
        model = model
            .with_parameter(key, Formula::value(*value))
            .map_err(|e| failed(e.to_string()))?;
    }
    let rebuilt = model.rebuild().map_err(|e| failed(e.to_string()))?;
    let part = rebuilt
        .part(&key)
        .ok_or_else(|| failed(format!("no rebuilt part named {name}")))?;
    let actual = &part.solid;
    if !solid_matches(actual, verified) {
        let (a, b) = (actual.bounds(), verified.bounds());
        let (v, expected) = (actual.volume(), verified.volume());
        return Err(loss(
            "geometry_mismatch",
            format!(
                "rebuilt geometry (bounds {a:?}, volume {v} mm³) differs from verified geometry (bounds {b:?}, volume {expected} mm³)"
            ),
        ));
    }
    Ok((rebuilt, key, notes))
}

fn solid_matches(actual: &Solid, verified: &Solid) -> bool {
    if actual.is_same_as(verified) {
        return true;
    }
    let (a, b) = (actual.bounds(), verified.bounds());
    let (ap, bp) = (actual.volume_props(), verified.volume_props());
    let tol = 1e-6 * bp.volume.abs().max(1.0);
    if a.low.distance_to(b.low) > 1e-6
        || a.high.distance_to(b.high) > 1e-6
        || (ap.volume - bp.volume).abs() > tol
        || ap.center.distance_to(bp.center) > 1e-5
    {
        return false;
    }
    // symmetric difference catches equal-volume, equal-center rearrangements
    let excess = |left: &Solid, right: &Solid| match left.cut(right) {
        Ok(diff) => diff.volume() <= tol,
        Err(err) if err.kind == ShapeErrorKind::Nothing => true,
        Err(_) => false,
    };
    excess(actual, verified) && excess(verified, actual)
}

pub struct CadPart {
    name: String,
    solid: Box<Solid>,
    bodies_merged: bool,
    construction: Construction,
}

enum Construction {
    History {
        model: Box<Rebuilt>,
        key: Key,
        mode: HistoryMode,
        notes: Vec<Transfer>,
    },
    Fixed {
        losses: Vec<Transfer>,
    },
}

pub struct CadFile {
    pub format: CadFormat,
    pub part: String,
    pub bytes: Vec<u8>,
    pub editability: Editability,
    pub transfers: Vec<Transfer>,
}

pub enum Editability {
    EditableHistory,
    CheckedIntermediateSolid,
    FixedSolid,
}

impl Editability {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::EditableHistory => "editable_history",
            Self::CheckedIntermediateSolid => "checked_intermediate_solid",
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
        if let Ok(pieces) = self.solid.bodies()
            && pieces.len() != 1
        {
            return Err(fault(format!(
                "{} part {}: needs one connected solid, found {}; omit {flag} for this part",
                format.application(),
                self.name,
                pieces.len(),
            )));
        }
        Ok(())
    }

    fn write_fixed(&self, format: CadFormat, losses: &[Transfer]) -> Result<CadFile, Fault> {
        self.require_connected_solid(format)?;
        let part = &self.name;
        let error = |why: String| fault(format!("{} part {part}: {why}", format.application()));
        let (bytes, mut transfers) = match format {
            CadFormat::Ipt => {
                fixed_inventor(part, &self.solid).map_err(|e| error(e.to_string()))?
            }
            CadFormat::Sldprt => {
                let out = write_solidworks_fixed(part, &self.solid, Placement::STILL)
                    .map_err(|e| error(e.to_string()))?;
                (out.bytes, out.transfers)
            }
            CadFormat::F3d => {
                let out = write_fusion_fixed(part, &self.solid, Placement::STILL)
                    .map_err(|e| error(e.to_string()))?;
                (out.bytes, out.transfers)
            }
        };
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
            part: part.clone(),
            bytes,
            editability: Editability::FixedSolid,
            transfers,
        })
    }

    pub fn write(&self, format: CadFormat) -> Result<CadFile, Fault> {
        self.require_connected_solid(format)?;
        let part = &self.name;
        let error = |why: String| fault(format!("{} part {part}: {why}", format.application()));
        let fallback = |why: String, notes: &[Transfer]| {
            let mut losses = notes.to_vec();
            losses.push(Transfer {
                item: part.clone(),
                property: "history",
                origin: Origin::Generated,
                outcome: Outcome::Unsupported,
                reason: "history_writer_failed",
                consequence: Some(why),
                remedy: None,
            });
            self.write_fixed(format, &losses)
        };
        let (bytes, editability, transfers) = match &self.construction {
            Construction::History {
                model,
                key,
                mode,
                notes,
            } => {
                let mut extra = notes.clone();
                if key.as_str() != part.as_str() {
                    extra.push(Transfer {
                        item: part.clone(),
                        property: "name",
                        origin: Origin::Authored,
                        outcome: Outcome::Translated,
                        reason: "part_name_translated",
                        consequence: Some(format!("written as {key} inside the CAD file")),
                        remedy: None,
                    });
                }
                let result = match format {
                    CadFormat::Ipt => match export_inventor(model, key, *mode) {
                        Ok(out) => {
                            let editability = match out.editability {
                                InventorEditability::EditableHistory => {
                                    Editability::EditableHistory
                                }
                                InventorEditability::CheckedIntermediateSolid => {
                                    Editability::CheckedIntermediateSolid
                                }
                                InventorEditability::CheckedFixedSolid => Editability::FixedSolid,
                            };
                            Ok((out.bytes, editability, out.transfers))
                        }
                        Err(e) if *mode == HistoryMode::AllowFixed => {
                            return fallback(e.to_string(), notes);
                        }
                        Err(e) => Err(match &e {
                            InventorExportError::StrictHistoryRefused { reasons, .. } => {
                                error(refusal(&e.to_string(), reasons))
                            }
                            _ => error(e.to_string()),
                        }),
                    },
                    CadFormat::Sldprt => match write_solidworks(model, key, *mode) {
                        Ok(out) => {
                            let editability = match out.editability {
                                SolidworksEditability::EditableHistory => {
                                    Editability::EditableHistory
                                }
                                SolidworksEditability::CheckedIntermediateSolid => {
                                    Editability::CheckedIntermediateSolid
                                }
                                SolidworksEditability::CheckedFixedSolid => Editability::FixedSolid,
                            };
                            Ok((out.bytes, editability, out.transfers))
                        }
                        Err(e) if *mode == HistoryMode::AllowFixed => {
                            return fallback(e.to_string(), notes);
                        }
                        Err(e) => Err(match &e {
                            SolidworksExportError::StrictHistoryRefused { reasons, .. } => {
                                error(refusal(&e.to_string(), reasons))
                            }
                            _ => error(e.to_string()),
                        }),
                    },
                    CadFormat::F3d => match write_fusion(model, key, *mode) {
                        Ok(out) => {
                            let editability = match out.editability {
                                FusionEditability::EditableHistory => Editability::EditableHistory,
                                FusionEditability::CheckedIntermediateSolid => {
                                    Editability::CheckedIntermediateSolid
                                }
                                FusionEditability::CheckedFixedSolid => Editability::FixedSolid,
                            };
                            Ok((out.bytes, editability, out.transfers))
                        }
                        Err(e) if *mode == HistoryMode::AllowFixed => {
                            return fallback(e.to_string(), notes);
                        }
                        Err(e) => Err(match &e {
                            FusionExportError::StrictHistoryRefused { reasons, .. } => {
                                error(refusal(&e.to_string(), reasons))
                            }
                            _ => error(e.to_string()),
                        }),
                    },
                };
                let (bytes, editability, mut transfers) = result?;
                transfers.extend(extra);
                (bytes, editability, transfers)
            }
            Construction::Fixed { losses } => return self.write_fixed(format, losses),
        };
        Ok(CadFile {
            format,
            part: part.clone(),
            bytes,
            editability,
            transfers,
        })
    }
}

fn fixed_inventor(
    name: &str,
    solid: &Solid,
) -> Result<(Vec<u8>, Vec<Transfer>), Box<dyn std::error::Error>> {
    // the exchange plan checks the finished IPT against the exact STEP body
    let shape = solid.painted();
    let group = StepGroup {
        name: "assembly".parse()?,
        children: vec![StepChild::Part(StepPart {
            name: name.parse()?,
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
    let session = Exchange::open(
        Inputs::new("part.step", step.text().as_bytes()),
        Limits::default(),
    )?;
    let selected = session.select(Selection::Whole)?;
    let plan = session.plan(selected, Target::Ipt, Policy::Standard)?;
    let mut bytes = Vec::new();
    let artifact = plan.execute(&mut bytes, |_| {})?;
    Ok((bytes, artifact.report().transfers().to_vec()))
}

#[cfg(test)]
mod tests {
    use feruscad::{Design, Part, Printer, Solid, mm};
    use feruscad_lang::source::Source;

    use super::rebuild;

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
