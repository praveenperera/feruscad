//! The mates of an assembly as mates between the occurrences of a model

use feruscad_files::parametric::{IntentKind, OccurrenceFace, PlannedMate, PlannedMateRule};

use super::ParametricError as Error;
use super::design::{About, Draft, Names, key_of};
use crate::Part;
use crate::assembly::{Mate, Mating, Motion, Relation, Seat, SeatOrigin};

type Result<T> = std::result::Result<T, Error>;

/// Puts the mates into the draft, which has the parts where the mates placed them
///
/// The solver looks at all mates at once, so without one of them the others could put a part
/// elsewhere. The draft gets all or none, and without them every part stays where it is
pub(super) fn lower(draft: &mut Draft, mating: &Mating, parts: &[Part]) -> Result<()> {
    for own in mating.parts().iter().filter(|own| own.was_mated) {
        let why = format!(
            "part {}: other mates had placed it before, and the design has only the last ones",
            own.name
        );
        draft.lose(
            About::Occurrence(key_of(&own.name)?),
            IntentKind::Mates,
            why,
        );
    }
    let mut is_flat = true;
    for group in mating.rigid() {
        is_flat = false;
        let why = format!("rigid group {group}: the model does not move its parts as one");
        draft.lose(About::Model, IntentKind::Mates, why);
    }
    for own in mating.parts() {
        if let Motion::Carried(by) = &own.motion {
            is_flat = false;
            let why = format!(
                "part {}: it moves along with {by}, and the model has no groups",
                own.name
            );
            draft.lose(
                About::Occurrence(key_of(&own.name)?),
                IntentKind::Mates,
                why,
            );
        }
    }

    let mut sides = Vec::with_capacity(mating.mates().len());
    let mut reasons = Vec::with_capacity(mating.mates().len());
    for mate in mating.mates() {
        let found = [mate.stays(), mate.moves()].map(|seat| side(draft, mating, parts, seat));
        match found {
            [Ok(stays), Ok(moves)] => {
                sides.push([stays, moves]);
                reasons.push(None);
            }
            [Err(why), _] | [_, Err(why)] => reasons.push(Some(why)),
        }
    }
    if !is_flat || sides.len() < mating.mates().len() {
        for (mate, reason) in mating.mates().iter().zip(reasons) {
            let why = reason.unwrap_or_else(|| {
                "the model needs all mates of an assembly, and cannot have another one".into()
            });
            let mut all = mating.parts().iter();
            let about = match all.find(|own| own.name.as_str() == mate.moves().part()) {
                Some(own) => About::Occurrence(key_of(&own.name)?),
                None => About::Model,
            };
            draft.lose(about, IntentKind::Mates, format!("{}: {why}", told(mate)));
        }
        return Ok(());
    }

    let mut names = Names::default();
    for (mate, [stays, moves]) in mating.mates().iter().zip(sides) {
        let kind = mate.relation().as_str();
        let name = names.free(&format!("{}_{}", stays.of, moves.of), &format!("_{kind}"));
        let rule = match mate.relation() {
            Relation::Coincident => PlannedMateRule::Coincident,
            Relation::Concentric => PlannedMateRule::Concentric,
            Relation::Distance(gap) => {
                PlannedMateRule::Distance(draft.sizes.size(mate, "gap", gap))
            }
            Relation::Angle(angle) => {
                PlannedMateRule::Angle(draft.sizes.size(mate, "angle", angle))
            }
        };
        draft.mates.push(PlannedMate {
            name,
            stays,
            moves,
            rule,
        });
    }
    start_again(draft, mating)
}

/// Moves the parts back to where the mates found them, in the order in which the solver had them
fn start_again(draft: &mut Draft, mating: &Mating) -> Result<()> {
    let mut others = std::mem::take(&mut draft.occurrences);
    for own in mating.parts() {
        let key = key_of(&own.name)?;
        let Some(row) = others.iter().position(|other| other.name == key) else {
            continue;
        };
        let mut occurrence = others.remove(row);
        occurrence.place = own.start;
        occurrence.is_held = own.motion == Motion::Still;
        draft.occurrences.push(occurrence);
    }
    draft.occurrences.append(&mut others);
    Ok(())
}

/// The face of an occurrence behind a seat, or why the model has none
fn side(
    draft: &Draft,
    mating: &Mating,
    parts: &[Part],
    seat: &Seat,
) -> std::result::Result<OccurrenceFace, String> {
    let name = seat.part();
    let SeatOrigin::Named(face) = seat.origin() else {
        return Err(format!(
            "its seat on {name} is {}, which no edit can find again. Use `Seat::named_face`",
            seat.origin()
        ));
    };
    let is_in = |part: &&Part| part.name().as_str() == name && mating.part(part.name()).is_some();
    let Some(part) = parts.iter().find(is_in) else {
        return Err(format!("{name} is no part of the assembly"));
    };
    // the model takes the face of the part that the design has
    if !Seat::named_face(part, face).is_ok_and(|own| own == *seat) {
        return Err(format!(
            "its seat on {name} is from a part of that name with another shape"
        ));
    }
    let of = key_of(part.name()).map_err(|e| e.to_string())?;
    let faces = match draft.faces.get(&of).map(Vec::as_slice) {
        Some([only]) => only,
        Some(several) => {
            return Err(format!(
                "{name} has {} bodies, and a mate of the model needs a part of one",
                several.len()
            ));
        }
        None => return Err(format!("the part {name} is not in the model")),
    };
    let face = faces.face(face).map_err(|e| e.to_string())?;
    Ok(OccurrenceFace { of, face })
}

fn told(mate: &Mate) -> String {
    format!(
        "{} mate of {} and {}",
        mate.relation().as_str(),
        mate.stays().part(),
        mate.moves().part()
    )
}
