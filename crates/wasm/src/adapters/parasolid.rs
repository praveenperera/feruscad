//! Parasolid text and neutral binary files, without any code or data of the vendor
//!
//! Reads closed solids of the published schemas 12006 and 13006, and of newer files that carry their
//! own changes to schema 13006. Writes solids of STEP files with exact edges in either schema. No
//! licensed Parasolid kernel has read or checked any output
//!
//! Lengths are in meters in the files and in millimeters everywhere else. Parasolid is a trademark
//! of Siemens, which has no connection to this code

use std::collections::BTreeSet;

use feruscad_exchange::{Outcome, Refusal, Transfer};
use feruscad_kernel::{FaceNumber, Id, Painted};

use crate::experimental::{
    Body, Encoded, Encoding, ExperimentalAdapter, ExperimentalFormatMeta, Model, Part as Selected,
    Schema as WantedSchema, Target, body_id, has_extension, parasolid_encoding, transfer,
};
use bridge::Exported;
use geometry::{Curve, Surface, Unit, Vector};
use intent::{Changed, Kept};
use look::{Color, Name};
use nodes::{Instance, Part, Transform, Transmission};
use records::Schema;
use solid::{Draft, DraftEdge, DraftFace, EdgeId, Ends, FaceId, Fault, Solid, Use, VertexId};
use spline::{Basis, Spline};

mod binary;
mod bridge;
mod edges;
mod geometry;
mod intent;
mod look;
mod nodes;
mod read;
mod records;
mod smooth;
mod solid;
mod spline;
mod text;

#[cfg(test)]
mod tests;

/// Reads and writes Parasolid transmissions
pub(crate) struct Parasolid;

const SOURCE_SUBSET: &str = "Closed solids in schemas 12006, 13006, 38101, and newer files with embedded changes to 13006. Planes, cylinders, cones, spheres, tori and B-splines. Assemblies, names and plain colors";
const WRITER_SUBSET: &str = "Closed solids from STEP with exact edges, as schema 13006 or 12006. Shared parts, placements, part names and body colors";
const DISCLAIMER: &str = "Unverified by a licensed Parasolid kernel · No parametric history/mates/PMI · Processed 100% locally in your browser";

/// What no direction carries over
const OMISSIONS: &[&str] = &[
    "Feature history, parameters and sketches",
    "Mates between parts",
    "PMI, tolerances, materials and notes",
    "Sheet bodies, wire bodies and general bodies",
    "Attributes other than names and colors",
    "Exact intersection, offset, blend and foreign geometry",
];

const fn meta(
    source: &'static str,
    label: &'static str,
    extensions: &'static [&'static str],
    targets: &'static [&'static str],
    tested_subset: &'static str,
) -> ExperimentalFormatMeta {
    ExperimentalFormatMeta {
        source,
        label,
        extensions,
        targets,
        stability: "experimental",
        tested_subset,
        omissions: OMISSIONS,
        disclaimer: DISCLAIMER,
        unverified_kernel: true,
    }
}

const FORMATS: &[ExperimentalFormatMeta] = &[
    meta(
        "xt",
        "Parasolid XT (text)",
        &["x_t", "xt"],
        &["step", "glb", "stl"],
        SOURCE_SUBSET,
    ),
    meta(
        "xb",
        "Parasolid XB (neutral binary)",
        &["x_b", "xb"],
        &["step", "glb", "stl"],
        SOURCE_SUBSET,
    ),
    meta(
        "step",
        "STEP to Parasolid",
        &["step", "stp"],
        &["xt", "xb"],
        WRITER_SUBSET,
    ),
];

impl ExperimentalAdapter for Parasolid {
    fn formats(&self) -> &'static [ExperimentalFormatMeta] {
        FORMATS
    }

    fn recognizes(&self, name: &str, bytes: &[u8]) -> Option<&'static str> {
        // the contents decide, and a damaged file goes by its name to a reader that says what is wrong
        match parasolid_encoding(bytes) {
            Some(Encoding::Text) => Some("xt"),
            Some(Encoding::Binary) => Some("xb"),
            None if has_extension(name, &["x_t", "xt"]) => Some("xt"),
            None if has_extension(name, &["x_b", "xb"]) => Some("xb"),
            None => None,
        }
    }

    fn decode(&self, bytes: &[u8]) -> Result<Model, Refusal> {
        let file = read::read(bytes).map_err(|e| match e {
            read::ReadError::Limit => Refusal::LimitExceeded,
            other => Refusal::InvalidInput {
                message: other.to_string(),
            },
        })?;
        Ok(model(file))
    }

    fn encode(
        &self,
        target: Target,
        name: &str,
        parts: &[Selected<'_>],
    ) -> Result<Encoded, Refusal> {
        let (schema, is_text) = match target {
            Target::Xt { schema } => (schema, true),
            Target::Xb { schema } => (schema, false),
            _ => return Err(Refusal::UnsupportedPair),
        };
        let schema = match schema {
            WantedSchema::V13006 => Schema::V13006,
            WantedSchema::V12006 => Schema::V12006,
        };
        write(name, parts, schema, is_text)
    }
}

/// Every body in the order of the file, whether it has a solid or not
fn model(file: read::Model) -> Model {
    let read::Model {
        bodies,
        instances,
        occurrences,
        names,
        report,
    } = file;
    let schema = Some(format!("The file says {}", report.schema));
    let intent = "Feature history, sketches, mates, PMI and materials are not read";
    let mut transfers = vec![
        transfer(
            "document",
            "schema",
            Outcome::Translated,
            "supported_schema",
            schema,
        ),
        transfer(
            "document",
            "design_intent",
            Outcome::Unsupported,
            "not_in_tested_subset",
            Some(intent.into()),
        ),
    ];
    let count = |n: usize, one: &str, many: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {many}")
        }
    };
    if !instances.is_empty() {
        let is_nested = occurrences.iter().any(|o| o.path.len() > 1);
        let reason = if is_nested {
            "nested_groups_flattened"
        } else {
            "shared_bodies_and_placements"
        };
        let detail = "Every copy keeps its place in the whole assembly".into();
        transfers.push(transfer(
            "document",
            "assembly",
            Outcome::Translated,
            reason,
            Some(detail),
        ));
    }
    let is_body =
        |id: &u32| bodies.iter().any(|b| b.id == *id) || report.missing.iter().any(|b| b.id == *id);
    let groups = names.keys().filter(|id| !is_body(id)).count();
    for (found, property, reason, detail) in [
        (
            groups,
            "group_and_copy_names",
            "only_body_names_kept",
            count(
                groups,
                "name of a group or copy",
                "names of groups or copies",
            ),
        ),
        (
            report.missing_names.len(),
            "name",
            "unreadable_name",
            count(report.missing_names.len(), "name", "names"),
        ),
        (
            report.other_attributes,
            "attributes",
            "only_names_and_colors_read",
            count(
                report.other_attributes,
                "other attribute",
                "other attributes",
            ),
        ),
        (
            report.local_tolerances,
            "local_tolerances",
            "edges_read_without_own_tolerance",
            count(
                report.local_tolerances,
                "edge or corner",
                "edges or corners",
            ),
        ),
    ] {
        if found > 0 {
            let lost = Outcome::Unsupported;
            transfers.push(transfer("document", property, lost, reason, Some(detail)));
        }
    }

    let mut all: Vec<(u32, Result<read::Body, String>)> = Vec::new();
    all.extend(bodies.into_iter().map(|b| (b.id, Ok(b))));
    all.extend(report.missing.into_iter().map(|m| {
        let faces = count(m.faces.len(), "face", "faces");
        (m.id, Err(format!("{} ({faces} left out)", m.reason)))
    }));
    all.sort_by_key(|(id, _)| *id);
    let bodies = all.into_iter().enumerate().map(|(i, (number, body))| {
        let id = body_id(i);
        let mut own = occurrences.iter().filter(|o| o.body == number).peekable();
        // a body without a name shows that of its only copy or of the group around it
        let nearby = own.peek().and_then(|o| {
            let copy = o.path.last()?;
            names.get(copy).or_else(|| names.get(instances.get(copy)?))
        });
        let name = names.get(&number).or(nearby).cloned();
        let shape = body.map(|b| painted(&id, b, &mut transfers));
        if let Err(reason) = &shape {
            let missing = Outcome::Missing;
            transfers.push(transfer(
                &id,
                "solid",
                missing,
                "unavailable_body",
                Some(reason.clone()),
            ));
        }
        Body {
            name: name.unwrap_or_else(|| format!("Body {}", i + 1)),
            shape,
            is_repaired: false,
            places: own.map(|o| Some(o.placement)).collect(),
        }
    });
    Model {
        bodies: bodies.collect(),
        transfers,
    }
}

/// The solid in the colors of its faces, by the numbers that the kernel gives them
fn painted(id: &str, body: read::Body, transfers: &mut Vec<Transfer>) -> Painted {
    let read::Body { solid, faces, .. } = body;
    let colors: Vec<_> = faces.iter().map(|(_, color)| *color).collect();
    let plain = solid.painted();
    let Some(first) = colors.iter().flatten().next() else {
        return plain;
    };
    if colors.iter().all(|c| c.as_ref() == Some(first)) {
        return plain.with_color(*first);
    }
    let numbers = solid.face_numbers();
    // flush faces that touch are one face of the solid, under the lowest of their numbers
    let shown: BTreeSet<usize> = numbers.iter().map(|n: &FaceNumber| n.row()).collect();
    let mut lost = (0..colors.len()).filter(|n| !shown.contains(n)).count();
    let mut paint = plain.clone();
    for color in colors.iter().flatten().collect::<BTreeSet<_>>() {
        let own: Vec<_> = numbers
            .numbered()
            .filter(|(_, n)| colors.get(n.row()) == Some(&Some(*color)))
            .map(|(t, _)| t)
            .collect();
        if own.is_empty() {
            continue;
        }
        let done = solid
            .choose_faces(&own)
            .ok()
            .and_then(|faces| paint.with_face_color(&faces, *color).ok());
        match done {
            Some(made) => paint = made,
            None => lost += 1,
        }
    }
    if lost > 0 {
        transfers.push(transfer(
            id,
            "face_colors",
            Outcome::Missing,
            "flush_faces_joined",
            Some(format!(
                "{lost} faces take the color of the face beside them"
            )),
        ));
    }
    paint
}

fn encoding(id: &str, e: impl std::fmt::Display) -> Refusal {
    Refusal::EncodingFailed {
        message: format!("{id}: {e}"),
    }
}

/// Lays out one body as it is, and anything else as an assembly that shares its parts
fn write(
    stem: &str,
    parts: &[Selected<'_>],
    schema: Schema,
    is_text: bool,
) -> Result<Encoded, Refusal> {
    let mut transfers = vec![
        transfer("document", "units", Outcome::Translated, "mm_to_m", None),
        transfer(
            "document",
            "native_check",
            Outcome::Missing,
            "unverified_kernel",
            Some("No licensed Parasolid kernel has read or checked this file".into()),
        ),
    ];
    let mut children = Vec::new();
    let (mut bodies, mut occurrences) = (0, 0);
    for selected in parts {
        let id = &selected.id;
        let name = name_for(id, selected.name, schema, &mut transfers)?;
        let Exported { part, intent } =
            bridge::part(selected.shape, name).map_err(|e| encoding(id, e))?;
        let own = intent.kept(Kept::Bodies);
        bodies += own;
        occurrences += own * selected.places.len();
        account(id, selected.shape, &intent, &mut transfers);
        for &place in &selected.places {
            children.push(Instance {
                part: part.clone(),
                transform: bridge::transform(place).map_err(|e| encoding(id, e))?,
                name: None,
            });
        }
    }
    let part = match &children[..] {
        [only] if only.transform == Transform::IDENTITY => only.part.clone(),
        _ => {
            transfers.push(transfer(
                "document",
                "assembly",
                Outcome::Translated,
                "shared_bodies_and_placements",
                Some("Nested groups are flattened to placed parts".into()),
            ));
            let name = name_for("document", stem, schema, &mut transfers)?;
            let made = Part::assembly(children).map_err(|e| encoding("document", e))?;
            made.named(name)
        }
    };
    let file = Transmission::from_part(&part, schema).map_err(|e| encoding("document", e))?;
    Ok(Encoded {
        bytes: if is_text {
            file.text().into_bytes()
        } else {
            file.binary()
        },
        bodies,
        occurrences,
        transfers,
    })
}

/// What became of one part, with a count of each change
fn account(id: &str, shape: &Painted, intent: &intent::Intent, transfers: &mut Vec<Transfer>) {
    let bodies = intent.kept(Kept::Bodies);
    let faces = intent.kept(Kept::Faces);
    let detail = Some(format!("Solids: {bodies}. Faces: {faces}"));
    transfers.push(transfer(
        id,
        "solid",
        Outcome::Preserved,
        "exact_closed_solid",
        detail,
    ));
    if intent.kept(Kept::FaceColors) > 0 {
        transfers.push(transfer(
            id,
            "color",
            Outcome::Translated,
            "color_on_every_face",
            None,
        ));
    }
    let names = shape.solid().face_names().len();
    if names > 0 {
        transfers.push(transfer(
            id,
            "face_names",
            Outcome::Unsupported,
            "not_in_tested_subset",
            Some(format!("Face names: {names}")),
        ));
    }
    for (change, count) in intent.changes() {
        let (property, outcome, reason) = match change {
            Changed::FacesFromCuts => ("faces", Outcome::Translated, "split_at_seams_and_creases"),
            Changed::EdgesFromCuts => ("edges", Outcome::Translated, "split_at_seams_and_creases"),
            Changed::ConicsAsSplines => ("edges", Outcome::Translated, "conics_as_exact_splines"),
            Changed::PartsAsGroups => ("part", Outcome::Translated, "separate_bodies_as_group"),
        };
        let detail = Some(format!("Count: {count}"));
        transfers.push(transfer(id, property, outcome, reason, detail));
    }
}

/// A name that the schema can hold, with an account of a change
fn name_for(
    id: &str,
    label: &str,
    schema: Schema,
    transfers: &mut Vec<Transfer>,
) -> Result<Name, Refusal> {
    let clean: String = label
        .chars()
        .map(|c| {
            let fits = match schema {
                Schema::V13006 => c.len_utf16() == 1,
                Schema::V12006 => c.is_ascii(),
            };
            if fits && !c.is_control() { c } else { '_' }
        })
        .take(look::MOST_CHARACTERS)
        .collect();
    let written = if clean.trim().is_empty() { id } else { &clean };
    transfers.push(if written == label {
        transfer(id, "name", Outcome::Preserved, "named_part", None)
    } else {
        let detail = Some(format!("The name in the file is {written}"));
        transfer(
            id,
            "name",
            Outcome::Translated,
            "part_name_sanitized",
            detail,
        )
    });
    Name::new(written).map_err(|e| encoding(id, e))
}
