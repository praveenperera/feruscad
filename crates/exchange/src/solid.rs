//! Keep exact geometry and placement together until target encoding

use crate::select::SolidPart;
#[cfg(feature = "inventor")]
use crate::{ExactBody, Outcome, Refusal, Transfer, inventor, plan::encoding, select::Boundary};
#[cfg(feature = "fusion")]
use feruscad_files::{StepChild, StepGroup, StepPart};

#[cfg(feature = "inventor")]
#[derive(Debug)]
pub(super) struct Ipt<'a> {
    pub body: &'a ExactBody,
    pub world: feruscad_kernel::Placement,
    pub occurrence: &'a str,
}

#[cfg(feature = "inventor")]
impl<'a> Ipt<'a> {
    pub fn new(parts: &[SolidPart<'a>], transfers: &mut Vec<Transfer>) -> Result<Self, Refusal> {
        let one = || Refusal::OneSolidRequired {
            remedy: "Run feruscad inspect <file> and pass --select <id> for one occurrence",
        };
        let [part] = parts else {
            return Err(one());
        };
        let &[(occurrence, world)] = part.places.as_slice() else {
            return Err(one());
        };
        let body = match part.boundary {
            Boundary::Step(source) => source.for_solid(part.shape.solid())?,
            #[cfg(feature = "fusion")]
            Boundary::Fusion(body) => body,
        };
        inventor::supported(body).map_err(encoding)?;
        transfers.extend(inventor::notices(Outcome::Translated));
        transfers.push(
            Transfer::imported(occurrence, "name", Outcome::Unsupported, "ipt_name_omitted")
                .detail(format!(
                    "IPT uses a generated part name. Source name omitted: {}",
                    part.item.name
                )),
        );
        transfers.push(Transfer::imported(
            occurrence,
            "placement",
            Outcome::Translated,
            "world_coordinates",
        ));
        if let crate::select::Colors::MissingFaces(count) = part.colors {
            let faces = if count.get() == 1 { "face" } else { "faces" };
            transfers.push(
                Transfer::imported(
                    occurrence,
                    "color",
                    Outcome::Missing,
                    "step_face_color_lost",
                )
                .detail(format!(
                    "Could not apply the assigned color to {count} STEP {faces}"
                )),
            );
        }
        if part.shape.triangle_colors().iter().any(Option::is_some) {
            transfers.push(Transfer::imported(
                occurrence,
                "color",
                Outcome::Unsupported,
                "ipt_color_omitted",
            ));
        }
        Ok(Self {
            body,
            world,
            occurrence,
        })
    }
}

#[cfg(feature = "fusion")]
pub(super) fn step<'a>(
    parts: Vec<SolidPart<'a>>,
    transfers: &mut Vec<crate::Transfer>,
) -> StepGroup<'a> {
    let children = parts
        .into_iter()
        .map(|part| {
            let name = crate::output::label(&part.item.id, &part.item.name);
            let label_text = name.to_string();
            if label_text != part.item.name {
                transfers.push(
                    crate::Transfer::imported(
                        &part.item.id,
                        "name",
                        crate::Outcome::Translated,
                        "step_label",
                    )
                    .detail(label_text),
                );
            }
            StepChild::Part(StepPart {
                name,
                shape: part.shape,
                places: part.places.into_iter().map(|(_, world)| world).collect(),
            })
        })
        .collect();
    StepGroup {
        name: "assembly".parse().unwrap(),
        children,
    }
}

/// Triangles of the shapes in a flat assembly, each counted once for all of its copies
#[cfg(feature = "fusion")]
pub(super) fn shared_triangles(group: &StepGroup<'_>) -> usize {
    group
        .children
        .iter()
        .map(|child| match child {
            StepChild::Part(part) => part.shape.solid().triangle_count(),
            StepChild::Kept(part) => part.shape.solid().triangle_count(),
            StepChild::Group(inner, _) => shared_triangles(inner),
        })
        .fold(0, usize::saturating_add)
}

#[cfg(feature = "fusion")]
pub(super) fn verify_step(
    group: &StepGroup<'_>,
    model: &feruscad_files::StepModel,
    analytic: bool,
) -> eyre::Result<()> {
    use eyre::ensure;
    let whole = model.whole()?;
    ensure!(
        group.children.len() == whole.bodies().len(),
        "STEP body count changed"
    );
    for (child, body) in group.children.iter().zip(whole.bodies()) {
        let StepChild::Part(part) = child else {
            eyre::bail!("expected a STEP part")
        };
        ensure!(
            part.places.len() == body.copies.len()
                && part.places.iter().zip(body.copies).all(|(place, copy)| {
                    place
                        .map()
                        .columns()
                        .into_iter()
                        .zip(copy.place.map().columns())
                        .all(|(a, b)| a.distance_to(b) < 1e-6)
                }),
            "STEP placement changed"
        );
        let source = part.shape.solid();
        let saved = body.painted.solid();
        crate::exact::check_volume(source, saved, if analytic { 0.004 } else { 0.029 })?;
        if analytic {
            ensure!(
                crate::exact::matches(&source.topology()?, &saved.topology()?)?,
                "STEP analytic faces or edges changed"
            );
        }
    }
    Ok(())
}
