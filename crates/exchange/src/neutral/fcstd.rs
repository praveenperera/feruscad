//! Saved FreeCAD results, without the features that made them

use std::collections::BTreeMap;

use feruscad_files::{FcstdCache, FcstdObject, FcstdReadError, read_fcstd_within};
use feruscad_kernel::Placement;

use super::{Definition, Found, Role, damaged};
use crate::{ExchangeError, Outcome, Refusal, Transfer};

/// What one document object is for, as far as its type and its containers tell
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// A finished shape of its own
    Result,
    /// A result made from the shapes of other objects. The reader does not say which
    Consumer,
    /// A step or a tool inside a body whose own shape is the result
    Step,
    /// A copy of another object, which the reader does not place
    Link,
    /// Triangles or points instead of a boundary
    Mesh,
    Sketch,
    /// Borrowed geometry that only guides other features
    Reference,
    /// A container, an axis or other object without a shape of its own
    Other,
}

fn usage(objects: &[FcstdObject], object: &FcstdObject) -> Use {
    let kind = object.kind.as_str();
    let mut parent = object.parent;
    while let Some(index) = parent {
        let owner = &objects[index];
        if matches!(
            owner.kind.as_str(),
            "PartDesign::Body" | "PartDesign::Boolean"
        ) {
            return Use::Step;
        }
        parent = owner.parent;
    }
    match kind {
        "Part::Cut" | "Part::Fuse" | "Part::Common" | "Part::MultiFuse" | "Part::MultiCommon"
        | "Part::Section" | "Part::Fillet" | "Part::Chamfer" | "Part::Mirroring"
        | "Part::Offset" | "Part::Thickness" | "Part::Compound" | "Part::Compound2"
        | "Part::Refine" | "Part::Reverse" | "Part::Scale" => Use::Consumer,
        // a script can take any other shape as its input
        _ if kind.starts_with("Part::FeaturePython") => Use::Consumer,
        _ if kind.starts_with("App::Link") => Use::Link,
        _ if kind.starts_with("Mesh::") || kind.starts_with("Points::") => Use::Mesh,
        _ if kind.starts_with("Sketcher::") => Use::Sketch,
        _ if kind.ends_with("ShapeBinder") => Use::Reference,
        _ if matches!(object.cache, FcstdCache::NotSolid) && !kind.starts_with("Part::") => {
            Use::Other
        }
        _ => Use::Result,
    }
}

pub(super) fn read(
    bytes: &[u8],
    expanded_bytes: usize,
    found: &mut Found,
) -> Result<(), ExchangeError> {
    let file = read_fcstd_within(bytes, expanded_bytes).map_err(|error| match error {
        FcstdReadError::Limit => Refusal::LimitExceeded.into(),
        error => damaged(error),
    })?;
    found.inventory.millimeters_per_unit = Some(1.);
    let mut document = |property, outcome, reason, detail| {
        found.note(Transfer::imported("document", property, outcome, reason).detail(detail));
    };
    document(
        "feature_history",
        Outcome::Unsupported,
        "fcstd_history_omitted",
        "Only the shapes saved in the file are read. Features, sketches, constraints and equations are omitted, and nothing is recomputed",
    );
    document(
        "appearance",
        Outcome::Unsupported,
        "fcstd_appearance_omitted",
        "Colors, materials and visibility are not read. Hidden objects are included",
    );

    let uses: Vec<_> = file
        .objects
        .iter()
        .map(|object| usage(&file.objects, object))
        .collect();
    let has_solid = |object: &FcstdObject| matches!(object.cache, FcstdCache::Solids(_));
    let consumers = file
        .objects
        .iter()
        .zip(&uses)
        .filter(|&(object, &own)| own == Use::Consumer && has_solid(object))
        .count();
    let role = |own| match (own, consumers) {
        // only another consumer could take the result of this one
        (_, 0) | (Use::Consumer, 1) => Role::Part,
        _ => Role::Unclear,
    };
    let mut steps = vec![0_usize; file.objects.len()];
    for (object, _) in file
        .objects
        .iter()
        .zip(&uses)
        .filter(|(_, own)| **own == Use::Step)
    {
        // count a step for its outermost body, which is the item that replaces it
        let mut owner = object.parent;
        let mut body = None;
        while let Some(index) = owner {
            if file.objects[index].kind == "PartDesign::Body" {
                body = Some(index);
            }
            owner = file.objects[index].parent;
        }
        if let Some(body) = body {
            steps[body] += 1;
        }
    }

    let mut omitted = BTreeMap::<(String, &str), usize>::new();
    let mut unclear = 0;
    for ((object, own), steps) in file.objects.into_iter().zip(uses).zip(steps) {
        let skipped = match own {
            Use::Step | Use::Other => continue,
            Use::Mesh => Some("fcstd_mesh_omitted"),
            Use::Sketch => Some("fcstd_sketch_omitted"),
            Use::Reference => Some("fcstd_reference_omitted"),
            Use::Result | Use::Consumer | Use::Link => None,
        };
        if let Some(reason) = skipped {
            *omitted.entry((object.kind, reason)).or_default() += 1;
            continue;
        }
        if own == Use::Link {
            let why = "linked copies are not read".into();
            found.missing(object.label, 1, "fcstd_link_omitted", why);
            continue;
        }
        let why = match object.cache {
            FcstdCache::Solids(solids) => {
                let count = solids.len();
                for (index, solid) in solids.into_iter().enumerate() {
                    let name = if count == 1 {
                        object.label.clone()
                    } else {
                        format!("{} ({})", object.label, index + 1)
                    };
                    let role = role(own);
                    unclear += usize::from(role == Role::Unclear);
                    let id = found.solid(
                        name,
                        role,
                        Definition {
                            shape: solid.painted(),
                            places: vec![Placement::STILL],
                            lost_colors: false,
                        },
                    );
                    if object.kind != "Part::Feature" {
                        let mut detail = format!("Fixed result of {}", object.kind);
                        if steps > 0 {
                            detail += &format!(" with {steps} inner objects");
                        }
                        found.note(
                            Transfer::imported(
                                &id,
                                "feature_history",
                                Outcome::Unsupported,
                                "fcstd_history_omitted",
                            )
                            .detail(detail),
                        );
                    }
                }
                continue;
            }
            FcstdCache::NotSolid => {
                let key = (object.kind, "fcstd_non_solid_omitted");
                *omitted.entry(key).or_default() += 1;
                continue;
            }
            FcstdCache::Unrecomputed => {
                "no saved shape. Recompute and save the file in FreeCAD".into()
            }
            FcstdCache::Missing(file) => format!("the archive lacks {file}"),
            FcstdCache::Fault(error) => error.to_string(),
        };
        let why = format!("{} {}: {why}", object.kind, object.name);
        found.missing(object.label, 1, "unavailable_body", why);
    }
    if unclear > 0 {
        found.note(
            Transfer::imported(
                "document",
                "solid",
                Outcome::Unsupported,
                "fcstd_inputs_unclear",
            )
            .detail(format!(
                "{unclear} solids can be inputs of a Boolean, a finish or a script in the file. Select the ones to convert"
            )),
        );
    }
    for ((kind, reason), count) in omitted {
        found.note(
            Transfer::imported(&kind, "geometry", Outcome::Unsupported, reason)
                .detail(format!("Objects omitted: {count}")),
        );
    }
    Ok(())
}
