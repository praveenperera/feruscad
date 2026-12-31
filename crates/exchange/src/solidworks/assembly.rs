// SPDX-License-Identifier: Apache-2.0
// Adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c (Apache-2.0)
// Modified for FerusCAD: writes the component tree that `cadmpeg-codec-sldprt` reads in
// `assembly/listed.rs`, for separate part files made from a `ParametricModel`

//! A SOLIDWORKS assembly with its parts, whose mates come from the parametric model
//!
//! Every output is untested in SOLIDWORKS

use super::author::{self, EPOCH, Tree};
use super::feature::{Stamp, VERSION};
use super::formula::Name;
use super::graph::{Relations, Solved};
use super::mates::{Assembly, Copy, Form, Mate, Rule, Side};
use super::property::{Format, Section, Value, stream};
use super::solid::{self, Surface};
use super::{
    SolidworksExport, SolidworksExportError, WrittenPart, compound, evidence, lower, plain,
};
use crate::relationships::{
    Anchor, AssemblyExport, AssemblyExportError, AssemblyPart, Candidate, Pair, ReadAssembly,
    RelationshipAccount, RelationshipError, UnsupportedReason, UnsupportedRelationship, candidates,
    without_assembly_refusals,
};
use crate::{Origin, Outcome};
use eyre::{OptionExt, Result, ensure, eyre};
use feruscad_files::parametric::{HistoryMode, OccurrenceFace, Rebuilt};
use feruscad_kernel::{Axis, Placement, Plane, Surface as Shape, V3, v3};
use std::collections::BTreeMap;
use std::fmt::Write as _;

type Error = AssemblyExportError<SolidworksExportError>;

/// What no offline check can show
const NATIVE_CHECKS: &[&str] = &[
    "SOLIDWORKS opens the assembly, finds every component file and shows no repair or rebuild error",
    "the component record around its place and configuration (moReference_c, moExtFeature_c) is complete",
    "each mate resolves its two face names (SurfIdRep) to the faces of the parts and isn't dangling",
    "each mate moves its component after a drag, and alignment and dimension side match the saved place",
    "an angle mate keeps its side after a rebuild, since its record names no rotation axis",
    "an edit of an assembly equation changes D1 of its mate, whose equation has no dimension handle",
    "a component without a mate can be dragged, because no record that fixes a component is known",
];

fn encoding(error: eyre::Report) -> Error {
    Error::Encoding(format!("{error:#}"))
}

/// Write every placed part and one assembly document with native components, mates and equations
///
/// A component transform is numeric. A placement formula is a reported loss in AllowFixed
/// and is refused in Strict mode.
/// Every solvable mated assembly has a stationary part. The writer has no grounded-component
/// record, so strict `--sldasm` refuses mated assemblies. It accepts mate-free designs with
/// editable parts, no explicit holds and no driven placements. AllowFixed reports lost holds
/// and unsupported mates and keeps the saved component positions.
///
/// Coincident and distance mates need flat faces, a concentric mate needs round ones, and a distance
/// can't be negative. The parts and the assembly have separate copies of the shared parameters.
/// 0 native SOLIDWORKS runs
pub fn export_solidworks_assembly(
    rebuilt: &Rebuilt,
    mode: HistoryMode,
) -> Result<AssemblyExport<SolidworksExport>, Error> {
    let model = rebuilt.model();
    let name = model.name().as_str();
    plain(name).map_err(encoding)?;

    let mut written: BTreeMap<usize, WrittenPart> = BTreeMap::new();
    for placed in rebuilt.placed() {
        if written.contains_key(&placed.part) {
            continue;
        }
        let part = &rebuilt.parts()[placed.part].name;
        crate::relationships::check_part_name(part).map_err(encoding)?;
        let made = super::write_part(rebuilt, part, mode).map_err(|source| Error::Part {
            part: part.clone(),
            source,
        })?;
        written.insert(placed.part, made);
    }
    let copies = copies(rebuilt).map_err(encoding)?;

    let mut mates = Vec::new();
    let mut refused = crate::relationships::placement_losses(rebuilt);
    for candidate in candidates(rebuilt) {
        match candidate.and_then(|own| {
            let mate = native_mate(rebuilt, &written, &own)?;
            Ok((own, mate))
        }) {
            Ok(mate) => mates.push(mate),
            Err(why) => refused.push(why),
        }
    }
    crate::relationships::retain_anchored(rebuilt, &mut mates, |m| m.0.planned, &mut refused);
    refused.extend(
        model
            .stationary()
            .into_iter()
            .map(|name| UnsupportedRelationship {
                source: crate::RelationshipSource::Held(name.clone()),
                reason: UnsupportedReason::Held,
                detail: "SOLIDWORKS stores only the transform without a component fix flag".into(),
            }),
    );
    if mode == HistoryMode::Strict && !refused.is_empty() {
        return Err(Error::StrictRelationshipsRefused(refused));
    }
    mates.sort_by_key(|(_, mate)| mate.rule.kind());
    let relations = relations(rebuilt, mates.iter().map(|(own, _)| own)).map_err(encoding)?;

    let (kept, mates): (Vec<_>, Vec<_>) = mates.into_iter().unzip();
    let functioning = kept.iter().map(|own| {
        let native = own.planned.name.to_string();
        let equation = value_name(own).and_then(|name| {
            let mut equations = relations.equations().iter();
            equations.find(|(own, _)| *own == name)
        });
        Ok(own.functioning(native, equation.map(|(_, formula)| formula.text()), true))
    });
    let names: Vec<_> = copies.iter().map(|copy| copy.name.clone()).collect();
    let account = RelationshipAccount::new(
        rebuilt,
        &names,
        functioning.chain(refused.into_iter().map(Err)),
        Anchor::TransformOnly,
    );

    let assembly = Assembly {
        name,
        copies: &copies,
        mates: &mates,
        relations: &relations,
    };
    let bytes = document(rebuilt, &assembly).map_err(encoding)?;

    let parts: Vec<_> = written
        .into_iter()
        .map(|(at, WrittenPart { mut export, .. })| {
            let part = rebuilt.parts()[at].name.clone();
            without_assembly_refusals(&mut export.transfers);
            AssemblyPart {
                file_name: format!("{part}.SLDPRT"),
                part,
                export,
            }
        })
        .collect();
    let files: Vec<_> = parts
        .iter()
        .map(|own| (own.file_name.as_str(), own.export.bytes.as_slice()))
        .collect();
    account.check(&read_solidworks_assembly(&bytes, &files)?)?;

    let used = relations
        .equations()
        .iter()
        .filter_map(|(name, _)| match name {
            Name::Parameter(key) => Some(key.clone()),
            _ => None,
        });
    let mut transfers = AssemblyExport::<SolidworksExport>::evidence(rebuilt, &account, used);
    let names = relations.equations().iter().map(|(name, _)| name);
    let handles = names.filter(|name| matches!(name, Name::Gap(_) | Name::Turn(_)));
    transfers.extend(handles.map(|name| {
        evidence(
            &name.to_string(),
            "equation_handle",
            Origin::Generated,
            Outcome::Unsupported,
            "mate_dimension_handle_unknown",
        )
        .detail("The equation omits an unverified SOLIDWORKS dimension handle")
    }));
    transfers.push(evidence(
        "Config-0",
        "component",
        Origin::Generated,
        Outcome::Unsupported,
        "component_record_unverified",
    ));
    Ok(AssemblyExport {
        file_name: format!("{name}.SLDASM"),
        bytes,
        parts,
        relationships: account,
        transfers,
        native_validation: "0 native SOLIDWORKS runs — unverified in SOLIDWORKS",
        native_checks: NATIVE_CHECKS,
    })
}

/// Read the components, mates and equations of an assembly from [`export_solidworks_assembly`]
///
/// `parts` has each referenced file by its name. Fails for a record that is cut, changed or missing,
/// for a face that its part doesn't have, and for faces that don't satisfy their mate
pub fn read_solidworks_assembly(
    bytes: &[u8],
    parts: &[(&str, &[u8])],
) -> Result<ReadAssembly, RelationshipError> {
    super::read::relationships::read(bytes, parts)
}

/// Names each occurrence the way SOLIDWORKS does, by its document and a number
fn copies(rebuilt: &Rebuilt) -> Result<Vec<Copy>> {
    let mut counts = BTreeMap::new();
    let mut titles = BTreeMap::new();
    let mut copies = Vec::with_capacity(rebuilt.placed().len());
    for placed in rebuilt.placed() {
        let document = rebuilt.parts()[placed.part].name.to_string();
        let other = titles.insert(document.to_ascii_lowercase(), placed.part);
        ensure!(
            other.is_none_or(|other| other == placed.part),
            "two part files differ only in the case of {document}"
        );
        let number = counts.entry(placed.part).or_insert(0);
        *number += 1;
        copies.push(Copy {
            name: format!("{document}-{number}"),
            document,
            place: placed.place,
        });
    }
    ensure!(!copies.is_empty(), "the assembly has no part");
    let mut names: Vec<_> = rebuilt.model().mates().iter().collect();
    names.sort_by_key(|mate| mate.name.as_str().to_ascii_lowercase());
    ensure!(
        names.windows(2).all(|pair| !pair[0]
            .name
            .as_str()
            .eq_ignore_ascii_case(pair[1].name.as_str())),
        "two mates differ only in the case of their names"
    );
    Ok(copies)
}

fn value_name(mate: &Candidate<'_>) -> Option<Name> {
    let name = mate.planned.name.to_string();
    match mate.pair {
        Pair::Distance(..) => Some(Name::Gap(name)),
        Pair::Angle(..) => Some(Name::Turn(name)),
        Pair::Coincident(_) | Pair::Concentric(_) => None,
    }
}

fn relations<'a>(
    rebuilt: &Rebuilt,
    mates: impl Iterator<Item = &'a Candidate<'a>>,
) -> Result<Relations> {
    let values: Vec<_> = mates
        .filter_map(|own| Some((value_name(own)?, own.formula()?)))
        .collect();
    lower::mate_relations(rebuilt.model().parameters(), &values)
}

fn native_mate(
    rebuilt: &Rebuilt,
    written: &BTreeMap<usize, WrittenPart>,
    mate: &Candidate<'_>,
) -> Result<Mate, UnsupportedRelationship> {
    use UnsupportedReason::{Face, Formula, Value};
    relations(rebuilt, std::iter::once(mate))
        .map_err(|why| mate.unsupported(Formula, format!("{why:#}")))?;
    let side = |at: usize, form: Wanted| {
        let copy = mate.components[at];
        let of = [&mate.planned.stays, &mate.planned.moves][at];
        let part = rebuilt.placed()[copy].part;
        let face = native_face(rebuilt, part, written[&part].solved.as_ref(), of, form);
        let (face, form) =
            face.map_err(|why| mate.unsupported(Face, format!("{}: {why:#}", of.of)))?;
        Ok::<_, UnsupportedRelationship>(Side { copy, face, form })
    };
    let flat = |[stays, moves]: [Plane; 2]| {
        Ok([side(1, Wanted::Flat(moves))?, side(0, Wanted::Flat(stays))?])
    };
    let (rule, sides) = match mate.pair {
        Pair::Coincident(planes) => (Rule::Coincident, flat(planes)?),
        Pair::Concentric([stays, moves]) => (
            Rule::Concentric,
            [
                side(1, Wanted::Round(moves))?,
                side(0, Wanted::Round(stays))?,
            ],
        ),
        Pair::Distance(planes, gap) => {
            if gap < 0. {
                return Err(mate.unsupported(
                    Value,
                    format!("a gap of {gap} mm needs the unverified flip flag of the dimension"),
                ));
            }
            (Rule::Distance(gap), flat(planes)?)
        }
        Pair::Angle(planes, turn) => (Rule::Angle(turn), flat(planes)?),
    };
    Ok(Mate {
        name: mate.planned.name.to_string(),
        rule,
        sense: mate.sense,
        sides,
    })
}

/// The geometry that a mate asks a part for
#[derive(Clone, Copy)]
enum Wanted {
    Flat(Plane),
    Round(Axis),
}

/// Finds the only face of the native tree with this geometry
fn native_face(
    rebuilt: &Rebuilt,
    part: usize,
    solved: Option<&Solved>,
    side: &OccurrenceFace,
    form: Wanted,
) -> Result<(super::feature::Face, Form)> {
    const EPS: f64 = 1e-6;
    let solved = solved.ok_or_eyre("a fixed body has no persistent face names")?;
    let native = solid::after(solved, solved.part().steps().len()).ok_or_eyre("missing body")?;
    let body = rebuilt.parts()[part]
        .single_body()
        .ok_or_eyre("missing body")?;
    let size = match body.solid.topology()?.named_face(&side.face) {
        Ok(face) => match face.surface() {
            Shape::Cylinder { radius, .. } => Some(radius),
            _ => None,
        },
        Err(_) => None,
    };
    let point = |[x, y, z]: solid::Vector| v3(x, y, z) * 1000.;
    let unit = |[x, y, z]: solid::Vector| v3(x, y, z);
    let on_line = |axis: Axis, through: V3, along: V3| {
        let direction = axis.direction.vector();
        along.cross(direction).len() < EPS && (through - axis.through).cross(direction).len() < EPS
    };
    let found: Vec<_> = native
        .faces
        .iter()
        .filter_map(|face| {
            let form = match (form, face.surface) {
                (
                    Wanted::Flat(plane),
                    Surface::Plane {
                        through, normal, ..
                    },
                ) => {
                    let wanted = plane.normal().vector();
                    let same = (unit(normal) - wanted).len() < EPS
                        && (point(through) - plane.origin()).dot(wanted).abs() < EPS;
                    same.then_some(Form::Flat(plane))
                }
                (
                    Wanted::Round(axis),
                    Surface::Cylinder {
                        through,
                        axis: along,
                        radius,
                        ..
                    },
                ) => {
                    let radius = radius * 1000.;
                    let same = on_line(axis, point(through), unit(along))
                        && size.is_none_or(|size| (size - radius).abs() < EPS);
                    same.then_some(Form::Round(axis, radius))
                }
                _ => None,
            };
            Some((face.id, form?))
        })
        .collect();
    let [(id, form)] = found.as_slice() else {
        return Err(eyre!(
            "{} matches {} faces of the native part and needs one",
            side.face,
            found.len()
        ));
    };
    Ok((Tree { solved }.surface(*id), *form))
}

fn document(rebuilt: &Rebuilt, assembly: &Assembly<'_>) -> Result<Vec<u8>> {
    let mut streams = vec![
        (
            "swXmlContents/COMPINSTANCETREE",
            component_tree(assembly)?.into_bytes(),
        ),
        (
            "swXmlContents/KeyWords",
            author::keyword_index(assembly.name, ""),
        ),
    ];
    streams.extend(assembly.streams()?);
    streams.extend(properties(rebuilt, assembly)?);
    compound(&streams)
}

/// Four rows for row vectors, with the origin in metres in the last one
fn matrix(place: Placement) -> String {
    let map = place.map();
    let row = |v: V3| format!("{} {} {}", v.x + 0.0, v.y + 0.0, v.z + 0.0);
    let [x, y, z] = [map.x, map.y, map.z].map(row);
    let origin = map.origin;
    let origin = v3(origin.x / 1000., origin.y / 1000., origin.z / 1000.);
    format!("{x} 0 {y} 0 {z} 0 {} 1", row(origin))
}

/// The document list, the models and the copies with their places
fn component_tree(assembly: &Assembly<'_>) -> Result<String> {
    const ROOT: usize = 2;
    const FILE: usize = 3;
    let mut documents: Vec<&str> = Vec::new();
    for copy in assembly.copies {
        if !documents.contains(&copy.document.as_str()) {
            documents.push(&copy.document);
        }
    }
    // every element has its own number: two for each part, and then one for each copy
    let part_file = |at: usize| 4 + 2 * at;
    let part_model = |at: usize| 5 + 2 * at;
    let first_copy = 4 + 2 * documents.len();
    let (name, version) = (assembly.name, VERSION.number);
    let mut files = String::new();
    let mut models = String::new();
    let mut copies = String::new();
    for (at, title) in documents.iter().enumerate() {
        let (file, model) = (part_file(at), part_model(at));
        write!(
            files,
            r#"<swFile id="{file}" swDocType="PART" swCreationTime="{EPOCH}" swPath="{title}.SLDPRT"/>"#
        )?;
        write!(
            models,
            r#"<swModel id="{model}" swName="{title}" swConfigurationName="Default" swConfigurationId="0" swFileRef="{file}"/>"#
        )?;
    }
    for (at, copy) in assembly.copies.iter().enumerate() {
        let title = copy.document.as_str();
        let document = documents.iter().position(|own| *own == title);
        let model = part_model(document.ok_or_eyre("missing document")?);
        let (_, number) = copy.name.rsplit_once('-').ok_or_eyre("missing number")?;
        write!(
            copies,
            r#"<swReference id="{}" swName="{title}" swReferenceNumber="{number}" swModelRef="{model}" swSuppressed="NO" swHidden="NO" swFlexible="NO" swExcludeFromBOM="NO" swIsVirtualComponent="NO" swTransform="{}"/>"#,
            first_copy + at,
            matrix(copy.place)
        )?;
    }
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<swSolidWorks xmlns="http://www.solidworks.com/sw2003/schema" swVersion="{version}">
<swHeader><swFile id="{FILE}" swDocType="ASSEMBLY" swCreationTime="{EPOCH}" swPath="{name}.SLDASM"/>{files}</swHeader>
<swModelList>{models}<swModel id="{ROOT}" swName="{name}" swConfigurationName="Default" swConfigurationId="0" swFileRef="{FILE}">{copies}</swModel></swModelList>
<swConfigurationList><swConfiguration id="1" swName="Default" swID="0" swMostRecentConfiguration="YES" swModelRef="{ROOT}"/></swConfigurationList>
</swSolidWorks>"#
    ))
}

/// The summary, with the occurrence behind each component name
fn properties(rebuilt: &Rebuilt, assembly: &Assembly<'_>) -> Result<Vec<author::Stream>> {
    let text = |value: &str| Value::Text(value.to_owned());
    let time = Value::Time(Stamp::new(EPOCH).ticks());
    let summary = Section::Standard(
        Format::Summary,
        vec![
            (2, text(assembly.name)),
            (6, text("unverified in native SOLIDWORKS")),
            (12, time.clone()),
            (13, time),
            (18, text("FerusCAD")),
        ],
    );
    let occurrences = assembly.copies.iter().zip(rebuilt.placed());
    let mut named: Vec<_> = occurrences
        .map(|(copy, placed)| {
            (
                format!("Component {}", copy.name),
                text(placed.name.as_str()),
            )
        })
        .collect();
    named.push(("Native check".into(), text("Not done")));
    let document = Section::Standard(Format::Document, Vec::new());
    Ok(vec![
        ("\u{5}SummaryInformation", stream(&[summary])?),
        (
            "\u{5}DocumentSummaryInformation",
            stream(&[document.clone(), Section::Named(named)])?,
        ),
        (
            "ISolidWorksInformation",
            stream(&[document, Section::Named(Vec::new())])?,
        ),
    ])
}
