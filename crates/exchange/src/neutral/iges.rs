//! Placed IGES solids and every entity that did not become one

use std::collections::{BTreeMap, BTreeSet, HashMap};

use feruscad_files::{IgesBody, IgesIssue, IgesReadError, IgesReadReport, read_iges};
use feruscad_kernel::{Color, Id, Painted, Placement, Surface, Triangle, TrimmedSurface};

use super::{Definition, Found, Role, damaged};
use crate::{ExchangeError, Outcome, Refusal, Transfer};

pub(super) fn read(bytes: &[u8], found: &mut Found) -> Result<(), ExchangeError> {
    let model = read_iges(bytes).map_err(|error| match error {
        IgesReadError::Limit | IgesReadError::WorkLimit => Refusal::LimitExceeded.into(),
        error => damaged(error),
    })?;
    let scale = model.report.unit_mm / model.report.scale;
    found.inventory.millimeters_per_unit = Some(scale);
    if scale != 1. {
        found.note(Transfer::imported(
            "document",
            "units",
            Outcome::Translated,
            "physical_scale_to_mm",
        ));
    }
    if !model.bodies.is_empty() {
        found.note(
            Transfer::imported(
                "document",
                "instances",
                Outcome::Translated,
                "world_coordinates",
            )
            .detail("Each placed solid is its own item in assembly coordinates"),
        );
    }
    for body in model.bodies {
        let (shape, lost) = paint(&body);
        let id = found.solid(
            body.name,
            Role::Part,
            Definition {
                shape,
                places: vec![Placement::STILL],
                lost_colors: lost > 0,
            },
        );
        if lost > 0 {
            found.note(
                Transfer::imported(&id, "color", Outcome::Missing, "iges_color_lost")
                    .detail(format!("Colored faces merged into a neighbor: {lost}")),
            );
        }
    }
    losses(model.report, found);
    Ok(())
}

/// Applies the source color of each face and counts those that no kernel face kept
fn paint(body: &IgesBody) -> (Painted, usize) {
    let plain = || body.solid.painted();
    let colors: Vec<Option<Color>> = body.face_colors.iter().map(|face| face.color).collect();
    let Some(&first) = colors.first() else {
        return (plain(), 0);
    };
    if colors.iter().all(|&color| color == first) {
        let shape = first.map_or_else(plain, |color| plain().with_color(color));
        return (shape, 0);
    }
    let mut groups = BTreeMap::<Color, Vec<Triangle>>::new();
    let mut used = vec![false; colors.len()];
    for (triangle, face) in body.solid.face_numbers().numbered() {
        if let Some(slot) = used.get_mut(face.row()) {
            *slot = true;
        }
        if let Some(&Some(color)) = colors.get(face.row()) {
            groups.entry(color).or_default().push(triangle);
        }
    }
    let mut shape = plain();
    for (&color, triangles) in &groups {
        let painted = body
            .solid
            .choose_faces(triangles)
            .ok()
            .and_then(|faces| shape.with_face_color(&faces, color).ok());
        let Some(painted) = painted else {
            return (plain(), colors.iter().flatten().count());
        };
        shape = painted;
    }
    // flush faces share one kernel face, which loses nothing when their colors agree
    let mut kept = HashMap::<Color, Vec<Surface>>::new();
    let mut merged = Vec::new();
    for ((face, &color), &used) in body.boundary.faces.iter().zip(&colors).zip(&used) {
        let Some(color) = color else { continue };
        match (&face.surface, used) {
            (TrimmedSurface::Plain(surface), true) => kept.entry(color).or_default().push(*surface),
            (_, true) => {}
            (surface, false) => merged.push((color, surface)),
        }
    }
    let lost = merged.into_iter().filter(|(color, surface)| {
        let TrimmedSurface::Plain(surface) = surface else {
            return true;
        };
        !kept
            .get(color)
            .is_some_and(|all| all.iter().any(|other| other.is_flush_with(*surface)))
    });
    (shape, lost.count())
}

/// What an omitted entity means for the solids of the file
enum Effect {
    /// A solid is absent or may be another one
    Solid(&'static str),
    /// Only something beside the solids is absent
    Notice(&'static str, &'static str),
}

fn effect(issue: IgesIssue, kind: usize) -> Effect {
    use Effect::{Notice, Solid};
    // faces, solids, their instances and groups of them
    let holds_solid = matches!(kind, 143 | 144 | 184 | 186 | 402 | 408 | 430);
    match issue {
        IgesIssue::Surface => Solid("an unsupported surface"),
        IgesIssue::Curve => Solid("an unsupported boundary curve"),
        IgesIssue::Trim => Solid("no usable boundary in space"),
        IgesIssue::Shell => Solid("an open, invalid or non-manifold shell"),
        IgesIssue::Transform => Solid("an unusable transformation"),
        IgesIssue::WorkLimit => Solid("the import work limit"),
        IgesIssue::Ambiguous => Solid("several valid readings of its shells"),
        IgesIssue::Blanked if holds_solid => Solid("hidden in the file"),
        IgesIssue::Blanked => Notice("geometry", "iges_hidden_entity"),
        IgesIssue::NonSolid => Notice("geometry", "iges_non_solid"),
        IgesIssue::Definition => Notice("instances", "iges_unplaced_definition"),
        IgesIssue::Color => Notice("color", "iges_color_lost"),
        IgesIssue::GroupName => Notice("name", "iges_group_name_omitted"),
    }
}

fn losses(report: IgesReadReport, found: &mut Found) {
    // a rejected set of faces repeats its cause for each face
    let mut solids = BTreeMap::new();
    let mut notices = BTreeMap::new();
    for loss in report.losses {
        let kind = loss.kind.number();
        match effect(loss.issue, kind) {
            Effect::Solid(why) => {
                let (places, count) = solids
                    .entry((loss.entity.number(), kind, why))
                    .or_insert_with(|| (BTreeSet::new(), 0_usize));
                places.insert(loss.occurrence);
                *count += 1;
            }
            Effect::Notice(property, reason) => {
                *notices.entry((kind, property, reason)).or_insert(0_usize) += 1;
            }
        }
    }
    for ((entity, kind, why), (places, count)) in solids {
        let mut detail = format!("entity {entity} (type {kind}): {why}");
        if count > places.len() {
            detail += &format!(", with {count} entities omitted");
        }
        found.missing(String::new(), places.len(), "unavailable_body", detail);
    }
    for ((kind, property, reason), count) in notices {
        let outcome = if property == "color" {
            Outcome::Missing
        } else {
            Outcome::Unsupported
        };
        found.note(
            Transfer::imported(&format!("type {kind}"), property, outcome, reason)
                .detail(format!("Entities omitted: {count}")),
        );
    }
}
