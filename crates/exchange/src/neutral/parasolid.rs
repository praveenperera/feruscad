//! Definitions and placed occurrences of one Parasolid transmission

use std::collections::{BTreeMap, HashMap};

use feruscad_files::{
    ParasolidBody, ParasolidMissing, ParasolidOccurrence, ParasolidReadError, read_parasolid,
};
use feruscad_kernel::Placement;

use super::{Definition, Found, Role, damaged};
use crate::{ExchangeError, Outcome, Refusal, Transfer};

enum Source {
    Solid(ParasolidBody),
    Missing(ParasolidMissing),
}

pub(super) fn read(bytes: &[u8], found: &mut Found) -> Result<(), ExchangeError> {
    let model = read_parasolid(bytes).map_err(|error| match error {
        ParasolidReadError::Limit => Refusal::LimitExceeded.into(),
        error => damaged(error),
    })?;
    found.inventory.millimeters_per_unit = Some(1000.);
    found.note(
        Transfer::imported(
            "document",
            "units",
            Outcome::Translated,
            "physical_scale_to_mm",
        )
        .detail("Parasolid stores lengths in m. The decoded geometry uses mm."),
    );
    let mut places = HashMap::<u32, Vec<ParasolidOccurrence>>::new();
    let report = model.report;
    for own in model
        .occurrences
        .into_iter()
        .chain(report.missing_occurrences)
    {
        places.entry(own.body).or_default().push(own);
    }
    let mut sources: Vec<_> = model
        .bodies
        .into_iter()
        .map(|body| (body.id, Source::Solid(body)))
        .chain(
            report
                .missing
                .into_iter()
                .map(|lost| (lost.id, Source::Missing(lost))),
        )
        .collect();
    sources.sort_by_key(|&(id, _)| id);

    // a loss names a body, one of its faces, or an assembly record
    let mut owners = HashMap::new();
    for (index, (id, source)) in sources.iter().enumerate() {
        owners.insert(*id, index);
        match source {
            Source::Solid(body) => owners.extend(body.faces.iter().map(|&(face, _)| (face, index))),
            Source::Missing(lost) => owners.extend(lost.faces.iter().map(|&face| (face, index))),
        }
    }
    let count = |records: &[u32]| {
        let mut counts = BTreeMap::<Option<usize>, usize>::new();
        for id in records {
            *counts.entry(owners.get(id).copied()).or_default() += 1;
        }
        counts
    };
    let mut lost_colors = count(&report.missing_colors);
    let lost_names = count(&report.missing_names);

    for (index, (id, source)) in sources.into_iter().enumerate() {
        let own = places.remove(&id).unwrap_or_default();
        let labels: Vec<_> = own
            .iter()
            .map(|copy| copy.path.last().and_then(|id| model.names.get(id)))
            .collect();
        let name = model
            .names
            .get(&id)
            .or(labels.first().copied().flatten())
            .cloned()
            .unwrap_or_default();
        match source {
            Source::Solid(body) => {
                let differ = labels.iter().flatten().filter(|&&own| *own != name).count();
                let painted = body.painted();
                if painted.is_err() {
                    let faces = body.faces.iter().filter(|(_, color)| color.is_some());
                    *lost_colors.entry(Some(index)).or_default() += faces.count().max(1);
                }
                let id = found.solid(
                    name,
                    Role::Part,
                    Definition {
                        shape: painted.unwrap_or_else(|_| body.solid.painted()),
                        places: own
                            .iter()
                            .map(|copy| copy.placement)
                            .collect::<Vec<Placement>>(),
                        lost_colors: lost_colors.contains_key(&Some(index)),
                    },
                );
                found
                    .inventory
                    .transfers
                    .extend(Transfer::boundary_repairs(&id, body.repair));
                if differ > 0 {
                    let copies = if differ == 1 {
                        "copy has"
                    } else {
                        "copies have"
                    };
                    found.note(
                        Transfer::imported(
                            &id,
                            "name",
                            Outcome::Unsupported,
                            "instance_names_omitted",
                        )
                        .detail(format!("{differ} placed {copies} another name in the file")),
                    );
                }
            }
            Source::Missing(lost) => found.missing(
                name,
                own.len(),
                "unavailable_body",
                format!("record {id}: {}", lost.reason),
            ),
        }
    }
    let mut note = |counts: BTreeMap<Option<usize>, usize>, property, reason, what: &str| {
        for (owner, count) in counts {
            let item = match owner {
                Some(index) => format!("body-{}", index + 1),
                None => "document".into(),
            };
            let detail = format!("Records with an unreadable or unapplied {what}: {count}");
            found
                .note(Transfer::imported(&item, property, Outcome::Missing, reason).detail(detail));
        }
    };
    note(lost_colors, "color", "parasolid_color_lost", "color");
    note(lost_names, "name", "parasolid_name_lost", "name");
    Ok(())
}
