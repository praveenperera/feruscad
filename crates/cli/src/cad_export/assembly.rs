//! A whole design for one CAD file. A part whose history nobody can capture stays as its verified
//! solid, and all others keep their steps, places and mates

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use feruscad::Design;
use feruscad_exchange::{DroppedMate, Origin, Outcome, Transfer};
use feruscad_files::parametric::{
    AssemblyPlan, FirstFeature, FirstWork, Key, ModelError, ModelParts, Occurrence, OccurrenceFace,
    ParametricModel, PlannedMate, PlannedPart, Rebuilt,
};
use feruscad_files::{FcstdModel, FcstdPart};
use feruscad_kernel::{Placement, Solid, v3};
use feruscad_lang::parametric::part_key;
use feruscad_lang::source::Source;

use super::{Omitted, capture_model, history_loss, rebuild};

/// How far in mm a rebuilt part may be from the place of the verified one
const PLACES_AGREE: f64 = 1e-6;

/// A design whose parts and places are those of the verified one
pub(super) struct Assembled {
    pub model: Rebuilt,
    /// What the model cannot say about the design, which strict mode refuses
    pub losses: Vec<Transfer>,
    /// The named sizes that steps of the model only have as numbers, which strict mode refuses too
    pub lost_sizes: Vec<Transfer>,
    /// The mates that are not in the model
    pub dropped: Vec<DroppedMate>,
    /// The occurrences of parts that the capture does not have
    pub unknown: Vec<Key>,
    /// What the model leaves out without a change of any part or place
    pub notes: Vec<Transfer>,
}

/// Rebuilds the design and compares every part with the verified one
pub(super) fn assemble(
    source: &Source,
    design: &Design,
    verified: &FcstdModel,
) -> Result<Assembled, String> {
    let name = design.name().as_str();
    let (captured, omitted) = match capture_model(source, design, None) {
        Ok(own) => (Some(own.model), own.omitted),
        Err(losses) => {
            let omitted = Omitted {
                losses,
                ..Default::default()
            };
            (None, omitted)
        }
    };
    let told = omitted.all();
    let Omitted {
        losses,
        sizes,
        notes,
    } = omitted;
    let mut draft = Draft::new(name, captured.as_ref(), verified)?;
    if losses.is_empty()
        && let Some(model) = &captured
        && let Ok(model) = model.rebuild()
        && draft.differences(&model)?.is_empty()
    {
        return Ok(Assembled {
            model,
            losses,
            lost_sizes: sizes,
            dropped: Vec::new(),
            unknown: Vec::new(),
            notes,
        });
    }
    draft.losses = losses;
    for part in &verified.parts {
        if let Some(mut why) = draft.lost_steps(source, design, part)? {
            why.retain(|own| {
                let mut told = told.iter().chain(&draft.losses);
                !told.any(|old| {
                    (&old.item, old.reason, &old.consequence)
                        == (&own.item, own.reason, &own.consequence)
                })
            });
            draft.fix_part(part, why)?;
        }
    }
    let model = draft.settle()?;
    Ok(Assembled {
        model,
        losses: draft.losses,
        lost_sizes: sizes,
        dropped: draft.dropped,
        unknown: draft.unknown,
        notes,
    })
}

/// How a rebuilt part is not the verified one
enum Difference {
    Solid,
    /// It is this many mm away
    Place(f64),
}

/// A captured design while the parts that it cannot describe turn into solids
struct Draft<'a> {
    name: Key,
    verified: &'a [FcstdPart<'a>],
    own: ModelParts,
    assembly: AssemblyPlan,
    /// The parts that are verified solids now
    fixed: BTreeSet<Key>,
    /// The occurrences that lost what places them, and stand where the verified ones are
    held: BTreeSet<Key>,
    losses: Vec<Transfer>,
    dropped: Vec<DroppedMate>,
    unknown: Vec<Key>,
}

impl<'a> Draft<'a> {
    fn new(
        name: &str,
        captured: Option<&ParametricModel>,
        verified: &'a FcstdModel<'a>,
    ) -> Result<Self, String> {
        let own = captured.map(|model| ModelParts {
            parameters: model.parameters().clone(),
            parts: model.parts().to_vec(),
            occurrences: model.occurrences().to_vec(),
            mates: model.mates().to_vec(),
            requirements: model.requirements().map(|(own, _)| own.clone()).collect(),
            outputs: model.outputs().to_vec(),
        });
        Ok(Self {
            name: key(name)?,
            verified: &verified.parts,
            own: own.unwrap_or_default(),
            assembly: captured.map(|m| m.assembly().clone()).unwrap_or_default(),
            fixed: BTreeSet::new(),
            held: BTreeSet::new(),
            losses: Vec::new(),
            dropped: Vec::new(),
            unknown: Vec::new(),
        })
    }

    /// Why the steps of a part are not in the draft as they should be
    fn lost_steps(
        &self,
        source: &Source,
        design: &Design,
        part: &FcstdPart,
    ) -> Result<Option<Vec<Transfer>>, String> {
        let label = part.name.to_string();
        let [body] = part.bodies.as_slice() else {
            let names: Vec<_> = part.bodies.iter().map(|own| own.name.to_string()).collect();
            let why = format!(
                "a component needs one body, found {} ({})",
                names.len(),
                names.join(", ")
            );
            return Ok(Some(history_loss(&label, "multiple_bodies", why)));
        };
        let pieces = body.solid.bodies().map_err(|e| e.to_string())?.len();
        if pieces != 1 {
            let why = format!("a component needs one connected solid, found {pieces}");
            return Ok(Some(history_loss(&label, "disconnected_pieces", why)));
        }
        let key = key(&label)?;
        Ok(match rebuild(source, design, &label, body.solid) {
            Err(why) => Some(why),
            Ok(_) if self.own.parts.iter().any(|own| own.name == key) => None,
            Ok(_) => {
                let why = "the capture of the whole design does not have it";
                Some(history_loss(&label, "capture_omission", why.into()))
            }
        })
    }

    /// Puts the verified solid of a part in the place of its steps. Separate pieces of it become
    /// parts of their own
    fn fix_part(&mut self, part: &FcstdPart, why: Vec<Transfer>) -> Result<(), String> {
        self.losses.extend(why);
        let key = key(&part.name.to_string())?;
        let mut old = self.own.parts.iter();
        let is_reference = old.any(|own| own.name == key && own.reference);
        let mut pieces: Vec<Arc<Solid>> = Vec::new();
        for body in &part.bodies {
            let all = body.solid.bodies().map_err(|e| e.to_string())?;
            if all.len() == 1 {
                pieces.push(Arc::clone(body.solid));
            } else {
                pieces.extend(all.into_iter().map(Arc::new));
            }
        }
        self.own.parts.retain(|own| own.name != key);
        self.fixed.insert(key.clone());
        if let [solid] = pieces.as_slice() {
            let names = solid.face_names();
            let is_lost = |own: &OccurrenceFace| {
                own.of == key && !names.iter().any(|name| **name == *own.face.feature_name())
            };
            let lost = self.mates(|own| is_lost(&own.stays) || is_lost(&own.moves));
            self.own.parts.push(imported(&key, solid, is_reference)?);
            let mut all = self.own.occurrences.iter_mut();
            match all.find(|own| own.name == key) {
                Some(own) => own.place = part.place,
                None => {
                    self.own.occurrences.push(standing(&key, part.place));
                    self.unknown.push(key.clone());
                }
            }
            self.lose(&lost, "its verified solid has no face of this name")?;
            return Ok(());
        }
        let lost = self.mates(|own| own.stays.of == key || own.moves.of == key);
        self.lose(&lost, "its part is in separate pieces")?;
        self.own.occurrences.retain(|own| own.name != key);
        for solid in &pieces {
            let mut names = (1..).map(|n| format!("{key}_{n}").parse::<Key>());
            let name = names.find(|own| own.as_ref().is_ok_and(|own| self.is_free(own)));
            let name = name.ok_or("no name is left")?.map_err(|e| e.to_string())?;
            self.own.parts.push(imported(&name, solid, is_reference)?);
            self.own.occurrences.push(standing(&name, part.place));
            self.unknown.push(name);
        }
        Ok(())
    }

    fn is_free(&self, name: &Key) -> bool {
        let mut verified = self.verified.iter();
        !self.own.parts.iter().any(|own| own.name == *name)
            && !verified.any(|own| key(&own.name.to_string()).is_ok_and(|own| own == *name))
    }

    fn mates(&self, is_meant: impl Fn(&PlannedMate) -> bool) -> Vec<Key> {
        let mates = self.own.mates.iter().filter(|own| is_meant(own));
        mates.map(|own| own.name.clone()).collect()
    }

    /// Whether the mates can move an occurrence
    fn is_loose(&self, name: &Key) -> bool {
        let mut all = self.own.occurrences.iter();
        all.any(|own| own.name == *name && !own.is_held)
            && self.own.mates.iter().any(|own| own.moves.of == *name)
    }

    /// Takes mates out, and lets what they move stand at the verified place. The other mates that
    /// move it go too, since it cannot follow them any more
    fn lose(&mut self, mates: &[Key], because: &str) -> Result<(), String> {
        let mut left = VecDeque::from(mates.to_vec());
        while let Some(name) = left.pop_front() {
            let Some(at) = self.own.mates.iter().position(|own| own.name == name) else {
                continue;
            };
            let ends = {
                let own = &self.own.mates[at];
                [&own.moves.of, &own.stays.of].map(Key::clone)
            };
            let is_moved = |own: &&Key| self.held.contains(*own) || self.is_loose(own);
            let moved = ends.iter().find(is_moved).cloned();
            self.own.mates.remove(at);
            if let Some(moved) = &moved {
                left.extend(self.mates(|own| own.moves.of == *moved));
                self.hold(moved)?;
            }
            let occurrences = moved.map_or(ends.to_vec(), |own| vec![own]);
            let words: Vec<_> = occurrences.iter().map(Key::as_str).collect();
            self.losses.push(Transfer {
                item: name.to_string(),
                property: "mate",
                origin: Origin::Authored,
                outcome: Outcome::Unsupported,
                reason: "mate_not_written",
                consequence: Some(format!(
                    "{} keeps the place that this mate gives now: {because}",
                    words.join(" and ")
                )),
                remedy: None,
            });
            self.dropped.push(DroppedMate {
                mate: name,
                occurrences,
                because: because.into(),
            });
        }
        Ok(())
    }

    /// Lets an occurrence stand where the verified part is
    fn hold(&mut self, name: &Key) -> Result<(), String> {
        let mut verified = self.verified.iter();
        let verified =
            verified.find(|own| key(&own.name.to_string()).is_ok_and(|own| own == *name));
        let place = verified.ok_or_else(|| format!("no verified part named {name}"))?;
        for own in &mut self.own.occurrences {
            if own.name == *name {
                *own = standing(name, place.place);
            }
        }
        for own in &mut self.own.parts {
            if own.name == *name {
                own.place = None;
            }
        }
        self.held.insert(name.clone());
        Ok(())
    }

    /// Rebuilds the draft until every part is the verified one at its place
    fn settle(&mut self) -> Result<Rebuilt, String> {
        loop {
            let model = self.model().map_err(|e| e.to_string())?;
            let rebuilt = match model.rebuild() {
                Ok(rebuilt) => rebuilt,
                Err(why) if !self.own.mates.is_empty() => {
                    let all = self.mates(|_| true);
                    self.lose(&all, &why.to_string())?;
                    continue;
                }
                Err(why) => return Err(why.to_string()),
            };
            let found = self.differences(&rebuilt)?;
            if found.is_empty() {
                return Ok(rebuilt);
            }
            self.repair(found)?;
        }
    }

    /// Fixes the parts that differ. A wrong shape can move other parts, so that places come after all
    /// shapes. Of those only the ones go first that nothing else can have moved there
    fn repair(&mut self, found: Vec<(&'a FcstdPart<'a>, Key, Difference)>) -> Result<(), String> {
        let away: BTreeSet<&Key> = found
            .iter()
            .filter(|own| matches!(own.2, Difference::Place(_)))
            .map(|own| &own.1)
            .collect();
        let follows = |name: &Key| {
            let mut mates = self.own.mates.iter();
            mates.any(|own| own.moves.of == *name && away.contains(&own.stays.of))
        };
        let first: BTreeSet<Key> = away
            .iter()
            .copied()
            .filter(|own| !follows(own))
            .cloned()
            .collect();
        let has_first = !first.is_empty();
        let has_shape = found.iter().any(|own| matches!(own.2, Difference::Solid));
        for (part, name, difference) in found {
            match difference {
                Difference::Solid if self.fixed.contains(&name) => {
                    return Err(format!("the solid of {name} changed"));
                }
                Difference::Solid => {
                    let why = "the captured design has another shape than the verified part";
                    let why = history_loss(name.as_str(), "geometry_mismatch", why.into());
                    self.fix_part(part, why)?;
                }
                Difference::Place(_) if has_shape => {}
                Difference::Place(off) if self.held.contains(&name) => {
                    return Err(format!("{name} stands {off} mm away from its place"));
                }
                Difference::Place(_) if has_first && !first.contains(&name) => {}
                Difference::Place(off) => {
                    let why = format!("the captured design has it {off} mm away");
                    let mates = self.mates(|own| own.moves.of == name);
                    if self.is_loose(&name) {
                        self.lose(&mates, &why)?;
                    } else {
                        let why = history_loss(name.as_str(), "placement_mismatch", why);
                        self.losses.extend(why);
                        self.hold(&name)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The draft as a model, without the requirements on faces that are gone
    fn model(&mut self) -> Result<ParametricModel, ModelError> {
        let restore = |parts| {
            ParametricModel::new(self.name.clone(), parts)?.with_assembly(self.assembly.clone())
        };
        let asked = std::mem::take(&mut self.own.requirements);
        restore(self.own.clone())?;
        for own in asked {
            let mut parts = self.own.clone();
            parts.requirements = vec![own.clone()];
            match restore(parts) {
                Ok(_) => self.own.requirements.push(own),
                Err(why) => self.losses.push(Transfer {
                    item: own.name.to_string(),
                    property: "requirement",
                    origin: Origin::Authored,
                    outcome: Outcome::Unsupported,
                    reason: "requirement_not_kept",
                    consequence: Some(why.to_string()),
                    remedy: None,
                }),
            }
        }
        restore(self.own.clone())
    }

    /// The verified parts that the model has with another shape or elsewhere
    fn differences(
        &self,
        model: &Rebuilt,
    ) -> Result<Vec<(&'a FcstdPart<'a>, Key, Difference)>, String> {
        let mut found = Vec::new();
        for part in self.verified {
            let name = key(&part.name.to_string())?;
            let mut placed = model.placed().iter();
            let Some(placed) = placed.find(|own| own.name == name) else {
                if !self.fixed.contains(&name) {
                    found.push((part, name, Difference::Solid));
                }
                continue;
            };
            let own = model.parts()[placed.part].single_body();
            let is_same = match (part.bodies.as_slice(), own) {
                ([verified], Some(own)) => {
                    let pieces = verified.solid.bodies().map_err(|e| e.to_string())?;
                    pieces.len() == 1 && own.matches_solid(verified.solid)
                }
                _ => false,
            };
            let off = apart(placed.place, part.place);
            if !is_same {
                found.push((part, name, Difference::Solid));
            } else if off > PLACES_AGREE {
                found.push((part, name, Difference::Place(off)));
            }
        }
        Ok(found)
    }
}

fn key(label: &str) -> Result<Key, String> {
    part_key(label).map_err(|e| e.to_string())
}

/// A part that is a finished solid
fn imported(name: &Key, solid: &Arc<Solid>, reference: bool) -> Result<PlannedPart, String> {
    let taken = solid.face_names();
    let mut names = (1..).map(|n| match n {
        1 => "solid".to_owned(),
        n => format!("solid_{n}"),
    });
    let free = names.find(|own| !taken.iter().any(|name| **name == **own));
    let first = FirstFeature {
        name: key(&free.ok_or("no name is left")?)?,
        work: FirstWork::Imported(Arc::clone(solid)),
    };
    let mut part = PlannedPart::single(name.clone(), first, Vec::new());
    part.reference = reference;
    Ok(part)
}

/// The only occurrence of a part that nothing moves
fn standing(name: &Key, place: Placement) -> Occurrence {
    Occurrence {
        name: name.clone(),
        part: name.clone(),
        place,
        is_held: true,
    }
}

/// How far two places take a point apart that is as far from the origin as a large part reaches
fn apart(a: Placement, b: Placement) -> f64 {
    const REACH: f64 = 100.0;
    let ends = [
        v3(0.0, 0.0, 0.0),
        v3(REACH, 0.0, 0.0),
        v3(0.0, REACH, 0.0),
        v3(0.0, 0.0, REACH),
    ];
    let apart = ends.map(|at| a.point(at).distance_to(b.point(at)));
    apart.into_iter().fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use feruscad_files::parametric::{
        Formula, NestedOccurrence, OccurrenceTarget, PlannedPlacement, PlannedShape,
    };
    use feruscad_files::{FcstdBody, FcstdPaint};

    #[test]
    fn fixed_component_retry_preserves_nested_placements() {
        let name = key("cap").unwrap();
        let first = FirstFeature {
            name: key("ball").unwrap(),
            work: FirstWork::Shape(PlannedShape::Sphere {
                center: [0.; 3].map(Formula::mm),
                radius: Formula::mm(2.),
            }),
        };
        let placed = Placement::shift(v3(17., 0., 0.)).unwrap();
        let captured = ParametricModel::new(
            key("kit").unwrap(),
            ModelParts {
                parts: vec![PlannedPart::single(name.clone(), first, vec![])],
                occurrences: vec![standing(&name, Placement::STILL)],
                ..Default::default()
            },
        )
        .unwrap()
        .with_assembly(AssemblyPlan {
            occurrences: vec![NestedOccurrence {
                name: key("spare").unwrap(),
                target: OccurrenceTarget::Part(name.clone()),
                place: PlannedPlacement::Static(placed),
            }],
            ..Default::default()
        })
        .unwrap();
        let built = captured.rebuild().unwrap();
        let body = built.parts()[0].single_body().unwrap();
        let verified = FcstdModel {
            name: "kit".parse().unwrap(),
            parts: vec![FcstdPart {
                name: "cap".parse().unwrap(),
                place: Placement::STILL,
                bodies: vec![FcstdBody {
                    name: "cap".parse().unwrap(),
                    solid: &body.solid,
                    history: &body.history,
                    paint: FcstdPaint::Plain,
                }],
            }],
        };
        let mut draft = Draft::new("kit", Some(&captured), &verified).unwrap();
        let lost = history_loss("cap", "geometry_mismatch", "fixed component".into());
        draft.fix_part(&verified.parts[0], lost).unwrap();
        let fixed = draft.settle().unwrap();
        assert_eq!(fixed.model().assembly(), captured.assembly());
        assert!(
            draft
                .losses
                .iter()
                .any(|loss| loss.reason == "geometry_mismatch")
        );
        let resolved = fixed.resolved_assembly().unwrap();
        assert_eq!(resolved.occurrences.len(), 2);
        assert_eq!(resolved.occurrences[1].path.to_string(), "spare");
        assert_eq!(resolved.occurrences[1].world, placed);
    }
}
