//! Native joints, grounded parts and formulas for places, apart from places that are only numbers
//!
//! Every mate becomes a joint that the assembly solver keeps, or a loss with its reason. The solver
//! starts from the solved places, so it only has work once a size changes

use std::collections::{HashMap, HashSet};

use feruscad_kernel::{Affine, Placement};
use feruscad_units::Dimension;

use super::connector::{Frame, Source};
use super::{Bindings, Reason, expression};
use crate::PartName;
use crate::fcstd::joint::{Joint, Relation};
use crate::fcstd::object::{Id, Kind, Objects};
use crate::fcstd::relationships::{
    FcstdAssemblyReport, FcstdRelationship, FcstdRelationshipKind, FcstdRelationshipSource,
    FcstdUnsupportedRelationship,
};
use crate::fcstd::{Grouped, Planner, document};
use crate::parametric::{
    Formula, HistoryMode, Key, OccurrenceFace, OutputError, PlacedPart, PlannedMate,
    PlannedMateRule, PlannedTransform, Rebuilt,
};

/// How close to straight an angle may come, in degrees. The solver of FreeCAD leaves the parts of
/// such a joint where they are, as the slope of its equation is zero there
const STRAIGHT: f64 = 0.1;

/// A joint that FreeCAD can keep
struct PlannedJoint<'a> {
    mate: &'a Key,
    relation: Relation,
    /// The formulas for its distance or angle
    amount: Bindings,
    sides: [Side; 2],
}

/// The face of one occurrence
struct Side {
    /// The row of the occurrence
    row: usize,
    path: [Id; 2],
    /// Where the body is in the assembly
    place: Placement,
    frame: Frame,
}

/// What the document has around its parts
pub(super) struct Related {
    pub(super) report: FcstdAssemblyReport,
    /// The assembly that encloses all parts, if there is one
    pub(super) assembly: Option<Id>,
}

/// What holds one placed part
enum Hold {
    /// Nothing but the numbers in the document
    Fixed,
    /// The solver moves it by its joints
    Joined,
    Grounded(Option<String>),
    Driven(String),
}

pub(super) struct Relating<'a> {
    pub(super) built: &'a Rebuilt,
    pub(super) mode: HistoryMode,
    /// The single body of each part that has just one, by the row of the part
    pub(super) sources: HashMap<usize, Source<'a>>,
}

impl Relating<'_> {
    /// Relates the parts in the document, each with the row of its place. Encloses them in an
    /// assembly when there are mates
    pub(super) fn relate(
        &self,
        name: &str,
        parts: &[(usize, &Grouped)],
        planner: &mut Planner,
    ) -> Result<Related, OutputError> {
        let mut lost = Vec::new();
        let joints = self.joints(parts, &planner.objects, &mut lost)?;
        let holds = self.holds(&joints, &mut lost)?;
        let mut found = Vec::new();
        let mut fixed_placements = Vec::new();
        for (row, part) in parts {
            let objects = &mut planner.objects;
            match &holds[*row] {
                Hold::Fixed => fixed_placements.push(label(objects, part.group)?),
                Hold::Joined | Hold::Grounded(None) => {}
                Hold::Grounded(Some(formula)) => objects.bind(part.group, at(formula)),
                Hold::Driven(formula) => {
                    objects.bind(part.group, at(formula));
                    let occurrence = self.built.placed()[*row].name.clone();
                    let kind = FcstdRelationshipKind::Placement { occurrence };
                    found.push((part.group, kind, true));
                }
            }
        }
        let assembly = if self.built.model().mates().is_empty() {
            None
        } else {
            Some(self.enclose(name, parts, &holds, joints, planner, &mut found)?)
        };
        Ok(Related {
            report: FcstdAssemblyReport {
                functioning_relationships: told(&planner.objects, found),
                fixed_placements,
                unsupported_relationships: lost,
            },
            assembly,
        })
    }

    /// An assembly around the parts, with everything that its solver needs
    fn enclose(
        &self,
        name: &str,
        parts: &[(usize, &Grouped)],
        holds: &[Hold],
        joints: Vec<PlannedJoint>,
        planner: &mut Planner,
        found: &mut Vec<(Id, FcstdRelationshipKind, bool)>,
    ) -> Result<Id, OutputError> {
        let groups = parts.iter().map(|(_, own)| own.group).collect();
        let assembly = planner.assembly(name.to_owned(), groups);
        let objects = &mut planner.objects;
        let mut members = Vec::new();
        for (row, part) in parts {
            let Hold::Grounded(formula) = &holds[*row] else {
                continue;
            };
            let PlacedPart { name, place, .. } = &self.built.placed()[*row];
            let id = objects.add_placed(Kind::Ground(part.group), *place);
            objects.name(id, format!("{name} grounded"));
            // the solver takes the place of a grounded part from here
            objects.bind(id, formula.iter().flat_map(|own| at(own)).collect());
            let occurrence = name.clone();
            let kind = FcstdRelationshipKind::Grounded { occurrence };
            found.push((id, kind, formula.is_some()));
            members.push(id);
        }
        for own in joints {
            let refused = |why: Reason| OutputError::History(format!("{}: {why}", own.mate));
            let [first, second] = &own.sides;
            let mut bindings = own.amount;
            bindings.extend(first.frame.bindings("Placement1").map_err(refused)?);
            bindings.extend(second.frame.bindings("Placement2").map_err(refused)?);
            let connectors = [
                first.frame.connector(first.path).map_err(refused)?,
                second.frame.connector(second.path).map_err(refused)?,
            ];
            let id = objects.add_hidden(Kind::Joint(Joint {
                assembly,
                relation: own.relation,
                connectors: Box::new(connectors),
            }));
            objects.name(id, own.mate.to_string());
            let kind = FcstdRelationshipKind::Joint {
                mate: own.mate.clone(),
                joint: own.relation.family(),
            };
            found.push((id, kind, !bindings.is_empty()));
            objects.bind(id, bindings);
            members.push(id);
        }
        let folder = objects.add_hidden(Kind::JointGroup(members.clone()));
        objects.enclose(assembly, std::iter::once(folder).chain(members));
        Ok(assembly)
    }

    fn lose(
        &self,
        of: FcstdRelationshipSource,
        why: &str,
        lost: &mut Vec<FcstdUnsupportedRelationship>,
    ) -> Result<(), OutputError> {
        let why = why.to_owned();
        let own = FcstdUnsupportedRelationship { of, why };
        if self.mode == HistoryMode::Strict {
            return Err(OutputError::History(own.to_string()));
        }
        lost.push(own);
        Ok(())
    }

    /// The joints that hang on a grounded part, in the order of the mates
    fn joints(
        &self,
        parts: &[(usize, &Grouped)],
        objects: &Objects,
        lost: &mut Vec<FcstdUnsupportedRelationship>,
    ) -> Result<Vec<PlannedJoint<'_>>, OutputError> {
        let model = self.built.model();
        let mut joints = Vec::new();
        for mate in model.mates() {
            match self.joint(mate, parts, objects) {
                Ok(joint) => joints.push(joint),
                Err(why) => {
                    self.lose(FcstdRelationshipSource::Mate(mate.name.clone()), why, lost)?;
                }
            }
        }
        let held = model.occurrences().iter().enumerate();
        let mut reached: HashSet<usize> = (held.filter(|(_, own)| own.is_held))
            .map(|(row, _)| row)
            .collect();
        loop {
            let before = reached.len();
            for PlannedJoint { sides, .. } in &joints {
                if sides.iter().any(|own| reached.contains(&own.row)) {
                    reached.extend(sides.iter().map(|own| own.row));
                }
            }
            if reached.len() == before {
                break;
            }
        }
        let (kept, loose): (Vec<_>, Vec<_>) = joints
            .into_iter()
            .partition(|own| reached.contains(&own.sides[0].row));
        for own in loose {
            let why = "no other joint leads from it to a grounded part, and FreeCAD ignores it";
            self.lose(FcstdRelationshipSource::Mate(own.mate.clone()), why, lost)?;
        }
        Ok(kept)
    }

    fn joint<'a>(
        &'a self,
        mate: &'a PlannedMate,
        parts: &[(usize, &Grouped)],
        objects: &Objects,
    ) -> Result<PlannedJoint<'a>, Reason> {
        let parameters = self.built.model().parameters();
        let side = |own: &OccurrenceFace| -> Result<Side, Reason> {
            let missing: Reason = "one of its parts has no single body in the document";
            let is_own = |(row, _): &&(usize, &Grouped)| self.built.placed()[*row].name == own.of;
            let (row, part) = parts.iter().find(is_own).ok_or(missing)?;
            let placed = &self.built.placed()[*row];
            let root = part.single_root().ok_or(missing)?;
            let source = self.sources.get(&placed.part).ok_or(missing)?;
            let local = objects.get(root).place;
            Ok(Side {
                row: *row,
                path: [part.group, root],
                place: local.then(placed.place),
                frame: source.frame(&own.face, local, parameters)?,
            })
        };
        let (stays, mut moves) = (side(&mate.stays)?, side(&mate.moves)?);
        let [a, b] = [&stays, &moves].map(|own| own.place.direction(own.frame.along).vector());
        let is_angle = matches!(mate.rule, PlannedMateRule::Angle(_));
        // both z axes point the same way, so the solver never turns a part over
        if !is_angle && a.dot(b) < 0.0 {
            moves.frame = moves.frame.flipped();
        }
        let are_round = [stays.frame.is_round, moves.frame.is_round];
        let amount = |formula: &Formula, dimension: Dimension| {
            let value = parameters.value_of(formula);
            let value = value.ok().filter(|own| own.dimension == dimension);
            value.map(|own| own.value).ok_or("its size has no value")
        };
        let (relation, amount) = match &mate.rule {
            PlannedMateRule::Concentric => (Relation::Cylindrical, Bindings::new()),
            PlannedMateRule::Coincident if are_round == [true, true] => {
                (Relation::Cylindrical, Bindings::new())
            }
            PlannedMateRule::Coincident | PlannedMateRule::Distance(_)
                if are_round != [false, false] =>
            {
                return Err("the distance joint of FreeCAD keeps a gap between flat faces only");
            }
            PlannedMateRule::Coincident => (Relation::Distance(0.0), Bindings::new()),
            PlannedMateRule::Distance(gap) => {
                let mut bindings = Bindings::new();
                super::bind(&mut bindings, "Distance".into(), gap)?;
                (
                    Relation::Distance(amount(gap, Dimension::LENGTH)?),
                    bindings,
                )
            }
            PlannedMateRule::Angle(angle) => {
                let degrees = amount(angle, Dimension::ANGLE)?;
                if (degrees.rem_euclid(360.0) - 180.0).abs() < STRAIGHT {
                    return Err("the angle joint of FreeCAD does not solve for 180 degrees");
                }
                let mut bindings = Bindings::new();
                if !angle.is_fixed() {
                    let formula = expression(angle.view(), "Parameters.")?;
                    // FreeCAD 1.0 takes the degrees from the distance and later ones from the angle
                    bindings.push(("Distance".into(), format!("({formula}) * 1 mm")));
                    bindings.push(("Angle".into(), format!("({formula}) * 1 deg")));
                }
                (Relation::Angle(degrees), bindings)
            }
        };
        Ok(PlannedJoint {
            mate: &mate.name,
            relation,
            amount,
            sides: [stays, moves],
        })
    }

    /// What holds each placed part
    fn holds(
        &self,
        joints: &[PlannedJoint],
        lost: &mut Vec<FcstdUnsupportedRelationship>,
    ) -> Result<Vec<Hold>, OutputError> {
        let model = self.built.model();
        let mut holds = Vec::with_capacity(self.built.placed().len());
        for (row, placed) in self.built.placed().iter().enumerate() {
            let motion = model.parts()[placed.part].place.as_ref();
            let motion = motion.filter(|own| is_driven(own));
            let occurrence = model.occurrences().get(row);
            let start = occurrence.map_or(Placement::STILL, |own| own.place);
            let is_mated = |own: &PlannedMate| {
                [&own.stays, &own.moves]
                    .iter()
                    .any(|side| side.of == placed.name)
            };
            let is_joined = (joints.iter()).any(|own| own.sides.iter().any(|side| side.row == row));
            let is_held = !model.mates().is_empty() && occurrence.is_some_and(|own| own.is_held);
            let is_moved = !is_held && model.mates().iter().any(is_mated);
            let hold = match motion {
                // a part without any freedom goes where its joints want it, from wherever it starts
                Some(_) if is_moved && !(is_joined && placed.freedom == 0) => {
                    let why = "its mates leave it free to move, and FreeCAD does not start again \
                               from the place that a parameter gives";
                    let of = FcstdRelationshipSource::Placement(placed.name.clone());
                    self.lose(of, why, lost)?;
                    None
                }
                Some(_) if is_moved => None,
                Some(motion) => match placement(motion, start) {
                    Ok(formula) => Some(formula),
                    Err(why) => {
                        let of = FcstdRelationshipSource::Placement(placed.name.clone());
                        self.lose(of, why, lost)?;
                        None
                    }
                },
                None => None,
            };
            holds.push(match (hold, is_held, is_joined) {
                (formula, true, _) => Hold::Grounded(formula),
                (Some(formula), false, _) => Hold::Driven(formula),
                (None, false, true) => Hold::Joined,
                (None, false, false) => Hold::Fixed,
            });
        }
        Ok(holds)
    }
}

fn at(formula: &str) -> Bindings {
    vec![("Placement".into(), formula.to_owned())]
}

fn label(objects: &Objects, id: Id) -> Result<PartName, OutputError> {
    let label = objects.get(id).label.as_deref().unwrap_or_default();
    Ok(label.parse()?)
}

fn told(
    objects: &Objects,
    found: Vec<(Id, FcstdRelationshipKind, bool)>,
) -> Vec<FcstdRelationship> {
    let names = document::Names::of(objects);
    let own = |(id, kind, is_driven)| FcstdRelationship {
        object: names.get(id).to_owned(),
        kind,
        is_driven,
    };
    found.into_iter().map(own).collect()
}

fn is_driven(motion: &PlannedTransform) -> bool {
    match motion {
        PlannedTransform::ShapeOp(_) => true,
        PlannedTransform::Translate(by) => by.iter().any(|own| !own.is_fixed()),
        PlannedTransform::RotateAxis { angle, .. } => !angle.is_fixed(),
        PlannedTransform::Compose(all) => all.iter().any(is_driven),
    }
}

/// The formula for a place that a motion gives, and `next` after it
fn placement(motion: &PlannedTransform, next: Placement) -> Result<String, Reason> {
    let mut factors = Vec::new();
    collect(motion, &mut factors)?;
    if next != Placement::STILL {
        let Affine { origin, .. } = next.map();
        let [x, y, z, w] = document::quaternion(next);
        factors.push(format!(
            "create(<<placement>>; create(<<vector>>; {}; {}; {}); \
             create(<<rotation>>; {x}; {y}; {z}; {w}))",
            origin.x, origin.y, origin.z
        ));
    }
    // FreeCAD applies the last factor first
    factors.reverse();
    Ok(factors.join(" * "))
}

fn collect(motion: &PlannedTransform, factors: &mut Vec<String>) -> Result<(), Reason> {
    let amount = |own: &Formula, unit: &str| -> Result<String, Reason> {
        Ok(format!(
            "({}) * 1 {unit}",
            expression(own.view(), "Parameters.")?
        ))
    };
    match motion {
        PlannedTransform::ShapeOp(_) => return Err("a change of shape is no place"),
        PlannedTransform::Translate([x, y, z]) => {
            let [x, y, z] = [x, y, z].map(|own| amount(own, "mm"));
            factors.push(format!(
                "create(<<placement>>; create(<<vector>>; {}; {}; {}); \
                 create(<<rotation>>; 0; 0; 0; 1))",
                x?, y?, z?
            ));
        }
        PlannedTransform::RotateAxis { axis, angle } => {
            let along = axis.direction().vector();
            factors.push(format!(
                "create(<<placement>>; create(<<vector>>; 0; 0; 0); \
                 create(<<rotation>>; create(<<vector>>; {}; {}; {}); {}))",
                along.x,
                along.y,
                along.z,
                amount(angle, "deg")?
            ));
        }
        PlannedTransform::Compose(all) => {
            for own in all {
                collect(own, factors)?;
            }
        }
    }
    Ok(())
}
