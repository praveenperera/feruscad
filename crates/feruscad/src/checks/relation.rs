//! What a report says about how two parts sit in relation to each other

use feruscad_kernel::Bounds;
use feruscad_kernel::relation::{DeepCorner, Relation};
use feruscad_units::Volume;

use super::{Outcome, inside, unclear};
use crate::name::Name;
use crate::report::{Answer, Basis, Limits, Subject};
use crate::text::{plain, point_text, settled};

/// What to add about a corner in which two parts are deeper in each other. `walls` is what to call
/// those that meet there
pub(super) fn corner_told(corner: &DeepCorner, walls: &str) -> String {
    format!(
        ". In a corner where {walls} meet, near {}, they may be up to {} mm deep in each other",
        point_text(corner.place),
        plain(corner.most())
    )
}

/// The answer for two parts that may not share material, and do or may do so. None for parts
/// that are apart
pub(super) fn fault(
    relation: &Relation,
    subject: Subject,
    parts: [&Name; 2],
    place: &str,
) -> Option<Answer> {
    let (answer, space): (Answer, Option<Bounds>) = match relation {
        Relation::Apart { .. } => return None,
        Relation::Share(shared) => {
            let s = shared.solid();
            let text = format!("of shared material {place}, {}", inside(s.bounds()));
            let volume = Volume::mm3(settled(s.volume()));
            let answer = Answer {
                measured: Some(volume.into()),
                ..Outcome::Failed.answer(Basis::Bounded, subject, &parts, text)
            };
            (answer, Some(s.bounds()))
        }
        Relation::Touch => {
            let text = format!(
                "they touch on several sides {place}, so an overlap cannot be ruled out. Leave a gap between them"
            );
            (unclear(subject, &parts, text), None)
        }
        Relation::Unknown(e) => {
            let text = format!(
                "what they share cannot be computed {place}, so they may overlap by any depth: {e}. Leave a gap between them"
            );
            (unclear(subject, &parts, text), None)
        }
    };
    Some(Answer {
        limits: Some(Limits::AtMost(Volume::ZERO.into())),
        place: space.map(|b| b.center().into()),
        ..answer
    })
}
