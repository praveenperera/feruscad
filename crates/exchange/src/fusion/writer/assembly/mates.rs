//! The mates of a model as joints between two components
//!
//! All mates that hold one occurrence to another one become one joint. Its frames stand where the
//! mates bring both sides together, with z along whatever stays free. What a mate asks for along the
//! other directions becomes an offset or the angle of the joint, as a formula. A direction that no
//! mate asks for stays where the model has it now

mod frames;

use std::collections::VecDeque;

use eyre::{OptionExt, Result, WrapErr, ensure, eyre};
use feruscad_files::parametric::{Key, OccurrenceFace, PlannedMate, PlannedMateRule, Rebuilt};
use feruscad_kernel::Placement;

use super::super::formula::Formula;
use super::super::model::assembly::{Datum, Joint, Shift, angle, datum, face_now, length, stated};
use super::super::recipe::Recipe;
use super::distance;
use crate::parametric::JointKind;
use frames::{Asked, Refused};

/// How far in mm a joint may be from the place that the search for the mates found
const SLACK: f64 = 1e-5;

/// How a part is in the file, which tells what its faces can follow
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Follows {
    /// Its steps are there, and they use parameters
    Steps,
    /// Some of its steps are stored as one body, so only faces that no parameter moves are safe
    SomeSteps,
    /// No parameter changes it
    Nothing,
}

/// A mate as a joint can keep it. The first of its faces is the one that stays
#[derive(Clone, Debug)]
enum Rule {
    /// Two flat faces are a gap apart, which counts along the normal of the one that stays
    Planes { faces: [Datum; 2], gap: Shift },
    /// Two axes lie in each other
    Axes([Datum; 2]),
    /// Two flat faces look this many degrees apart
    Angle { faces: [Datum; 2], angle: Formula },
}

/// A mate between two occurrences of the model
#[derive(Debug)]
pub(super) struct Link {
    mate: Key,
    /// The occurrence that stays and the one that moves, by their places in the model
    ends: [usize; 2],
    rule: Result<Rule>,
}

/// A joint that keeps the mates between two occurrences
#[derive(Clone, Debug)]
pub(super) struct Mated {
    /// The occurrence that it hangs on
    pub parent: usize,
    /// Whether the parent is the first side of the joint. Only the frame of the second side takes
    /// offsets, so the side with an axis that parameters move has to be the second one
    pub is_parent_first: bool,
    /// What it leaves free
    pub kind: JointKind,
    /// Its frames and sizes. The seat is the frame of the first side
    pub joint: Joint,
    /// The mates that it keeps, in the order of the model
    pub mates: Vec<Key>,
}

impl Mated {
    /// Where the occurrence is, for a place of its parent
    pub fn on(&self, parent: Placement) -> Result<Placement> {
        let first = self.joint.now()?;
        let own = if self.is_parent_first {
            first.inverse()
        } else {
            first
        };
        Ok(own.then(parent))
    }

    /// Whether no parameter changes how the two occurrences stand
    fn is_stiff(&self) -> bool {
        let mut lengths = self.joint.shift.iter();
        self.kind == JointKind::Rigid
            && self.joint.angle.formula().is_fixed()
            && lengths.all(|own| own.formula().is_fixed())
    }
}

/// What holds an occurrence that mates name
#[derive(Clone, Debug)]
pub(super) enum Hold {
    /// The model lets it stand still, and other occurrences hang on it
    Still,
    /// A joint keeps its mates
    Mated(Box<Mated>),
    /// No joint can keep all of its mates, so it stays where it is now
    Lost {
        /// The mates that nothing keeps
        mates: Vec<Key>,
        /// What stands in the way
        because: String,
    },
}

/// How the mates of a model hold its occurrences
#[derive(Debug)]
pub(super) struct Holds {
    /// What holds each occurrence, or nothing for one that no mate names
    pub all: Vec<Option<Hold>>,
    /// Where each occurrence stands in the file
    pub worlds: Vec<Placement>,
    /// Mates between two occurrences that stand still, which no joint keeps
    pub idle: Vec<(Key, [usize; 2])>,
}

/// Reads the mates of a model with their faces as formulas. `follows` tells how each part is in the
/// file, or nothing for one that is not there
pub(super) fn links(
    rebuilt: &Rebuilt,
    shared: &mut Recipe,
    follows: &[Option<Follows>],
) -> Result<Vec<Link>> {
    let row = |own: &OccurrenceFace| {
        let mut placed = rebuilt.placed().iter();
        let row = placed.position(|placed| placed.name == own.of);
        row.ok_or_else(|| eyre!("there is no occurrence {}", own.of))
    };
    let mates = rebuilt.model().mates().iter();
    mates
        .map(|mate| {
            let ends = [row(&mate.stays)?, row(&mate.moves)?];
            Ok(Link {
                mate: mate.name.clone(),
                ends,
                rule: rule(rebuilt, shared, follows, (mate, ends)),
            })
        })
        .collect()
}

fn rule(
    rebuilt: &Rebuilt,
    shared: &mut Recipe,
    follows: &[Option<Follows>],
    (mate, [stays, moves]): (&PlannedMate, [usize; 2]),
) -> Result<Rule> {
    let model = rebuilt.model();
    let mut face = |own: &OccurrenceFace, end: usize| -> Result<Datum> {
        let part = rebuilt.placed()[end].part;
        let follows = follows[part].ok_or_eyre("its part is not in the file")?;
        let built = rebuilt.parts()[part].single_body();
        let built = built.ok_or_eyre("its part has several bodies")?;
        if follows == Follows::Nothing {
            return Datum::fixed(face_now(built, &own.face)?);
        }
        let plan = model.parts()[part].single_body();
        let plan = plan.ok_or_eyre("the steps of its part have no formulas")?;
        let found = datum(model, shared, (plan, built), &own.face)?;
        ensure!(
            follows == Follows::Steps || found.is_fixed()?,
            "a parameter moves it, and the file stores the first steps of its part as one body"
        );
        Ok(found)
    };
    let faces = [
        face(&mate.stays, stays).wrap_err_with(|| mate.stays.of.to_string())?,
        face(&mate.moves, moves).wrap_err_with(|| mate.moves.of.to_string())?,
    ];
    let is_round = |own: &Datum| matches!(own, Datum::Axis { .. });
    Ok(match (&mate.rule, faces.each_ref().map(is_round)) {
        (PlannedMateRule::Coincident, [false, false]) => Rule::Planes {
            faces,
            gap: Shift::default(),
        },
        (PlannedMateRule::Distance(gap), [false, false]) => Rule::Planes {
            faces,
            gap: length(model, shared, gap)?,
        },
        (PlannedMateRule::Coincident | PlannedMateRule::Concentric, [true, true]) => {
            Rule::Axes(faces)
        }
        (PlannedMateRule::Distance(gap), [true, true])
            if length(model, shared, gap)?.formula().is_none() =>
        {
            Rule::Axes(faces)
        }
        (PlannedMateRule::Distance(_), [true, true]) => {
            eyre::bail!("no joint of Fusion keeps two axes at a distance")
        }
        (PlannedMateRule::Angle(own), [false, false]) => Rule::Angle {
            faces,
            angle: angle(model, shared, own)?,
        },
        _ => eyre::bail!("it is between a flat and a round face"),
    })
}

/// What an occurrence cannot move against, whatever the parameters are
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Carrier {
    Ground,
    /// This occurrence, which can move itself
    On(usize),
}

/// The occurrences while the joints of a model come together
struct Tree<'a> {
    rebuilt: &'a Rebuilt,
    links: &'a [Link],
    holds: Holds,
    /// What carries each occurrence that is held already
    carriers: Vec<Option<Carrier>>,
}

/// Holds every occurrence that mates name. `stand` says which places parameters do not move, for
/// all occurrences that stand still
pub(super) fn holds(
    rebuilt: &Rebuilt,
    shared: &mut Recipe,
    links: &[Link],
    stand_fixed: &[bool],
) -> Result<Holds> {
    let count = rebuilt.placed().len();
    let mut tree = Tree {
        rebuilt,
        links,
        holds: Holds {
            all: vec![None; count],
            worlds: rebuilt.placed().iter().map(|own| own.place).collect(),
            idle: Vec::new(),
        },
        carriers: vec![None; count],
    };
    let still = still(rebuilt, links);
    let mut next = VecDeque::new();
    for own in 0..count {
        if still[own] && links.iter().any(|link| link.ends.contains(&own)) {
            tree.holds.all[own] = Some(Hold::Still);
            tree.carriers[own] = Some(if stand_fixed[own] {
                Carrier::Ground
            } else {
                Carrier::On(own)
            });
            next.push_back(own);
        }
    }
    for link in links {
        if link.ends.iter().all(|&end| still[end]) {
            tree.holds.idle.push((link.mate.clone(), link.ends));
        }
    }
    while let Some(parent) = next.pop_front() {
        for link in links {
            let own = match link.ends {
                [a, b] if a == parent => b,
                [a, b] if b == parent => a,
                _ => continue,
            };
            if tree.carriers[own].is_none() {
                tree.hold(own, shared)?;
                next.push_back(own);
            }
        }
    }
    let mut named = links.iter().flat_map(|link| link.ends);
    ensure!(
        named.all(|own| tree.carriers[own].is_some()),
        "the mates hold an occurrence to nothing"
    );
    Ok(tree.holds)
}

/// The occurrences that the search for the mates does not move
pub(super) fn still(rebuilt: &Rebuilt, links: &[Link]) -> Vec<bool> {
    let occurrences = rebuilt.model().occurrences();
    let placed = rebuilt.placed().iter().enumerate();
    placed
        .map(|(row, own)| {
            let mut all = occurrences.iter();
            all.any(|other| other.name == own.name && other.is_held)
                || !links.iter().any(|link| link.ends[1] == row)
        })
        .collect()
}

impl Tree<'_> {
    /// Holds one occurrence to those that are held already
    fn hold(&mut self, own: usize, shared: &mut Recipe) -> Result<()> {
        let beside = |link: &&Link| {
            let [a, b] = link.ends;
            let other = if a == own {
                b
            } else if b == own {
                a
            } else {
                return false;
            };
            self.carriers[other].is_some()
        };
        let links: Vec<&Link> = self.links.iter().filter(beside).collect();
        let mates: Vec<Key> = links.iter().map(|link| link.mate.clone()).collect();
        let mut sizes = shared.clone();
        match self.joint(own, &links, &mut sizes) {
            Ok(mated) => {
                *shared = sizes;
                let parent = mated.parent;
                self.holds.worlds[own] = mated.on(self.holds.worlds[parent])?;
                self.carriers[own] = if mated.is_stiff() {
                    self.carriers[parent]
                } else {
                    Some(Carrier::On(own))
                };
                self.holds.all[own] = Some(Hold::Mated(Box::new(mated)));
            }
            Err(why) => {
                self.carriers[own] = Some(Carrier::Ground);
                self.holds.all[own] = Some(Hold::Lost {
                    mates,
                    because: format!("{why:#}"),
                });
            }
        }
        Ok(())
    }

    fn joint(&self, own: usize, links: &[&Link], shared: &mut Recipe) -> Result<Mated> {
        let other = |link: &Link| link.ends[usize::from(link.ends[0] == own)];
        let parent = links.first().map(|link| other(link));
        let parent = parent.ok_or_eyre("no mate holds it")?;
        let placed = self.rebuilt.placed();
        for link in links {
            let end = other(link);
            ensure!(
                self.carriers[end] == self.carriers[parent],
                "its mates hold it to {} and {}, which can move against each other",
                placed[parent].name,
                placed[end].name
            );
        }

        let world = self.holds.worlds[parent];
        let own_place = placed[own].place;
        let mut refused = None;
        for is_parent_first in [false, true] {
            let asked = links.iter().map(|link| {
                let beside = self.holds.worlds[other(link)].then(world.inverse());
                asked(link, own, beside, is_parent_first)
            });
            let asked = asked.collect::<Result<Vec<_>>>()?;
            let [first, second] = if is_parent_first {
                [world, own_place]
            } else {
                [own_place, world]
            };
            let between = first.then(second.inverse());
            let found = match frames::between(between, &asked, shared) {
                Ok(found) => found,
                Err(Refused::FirstAxisMoves) if !is_parent_first => continue,
                Err(why) => {
                    refused = Some(why);
                    break;
                }
            };
            let name = &placed[own].name;
            let model = self.rebuilt.model();
            let (angle, shift) = stated(model, shared, name, (found.angle, found.shift))?;
            let mated = Mated {
                parent,
                is_parent_first,
                kind: found.kind,
                joint: Joint {
                    base: found.base,
                    seat: found.seat,
                    angle,
                    shift,
                },
                mates: links.iter().map(|link| link.mate.clone()).collect(),
            };
            let off = distance(mated.on(world)?, own_place);
            ensure!(off <= SLACK, "the joint would leave it {off} mm away");
            self.check_freedom(own, links.len(), &mated)?;
            return Ok(mated);
        }
        Err(refused.map_or_else(
            || eyre!("no joint of Fusion keeps its mates"),
            eyre::Report::new,
        ))
    }

    /// Compares what a joint leaves free with what the mates of the source do. An occurrence with
    /// more mates than those of the joint can move in fewer ways
    fn check_freedom(&self, own: usize, kept: usize, mated: &Mated) -> Result<()> {
        let mates = self.links.iter().filter(|link| link.ends.contains(&own));
        if mates.count() != kept || self.carriers[mated.parent] != Some(Carrier::Ground) {
            return Ok(());
        }
        let wanted = self.rebuilt.placed()[own].freedom;
        ensure!(
            mated.kind.freedom() == wanted,
            "a {} joint moves in {} ways, and its mates leave {wanted}",
            mated.kind,
            mated.kind.freedom()
        );
        Ok(())
    }
}

/// What a mate asks of a joint whose first side is the occurrence or its parent. `beside` is the
/// place of the other occurrence in the space of the parent
fn asked(link: &Link, own: usize, beside: Placement, is_parent_first: bool) -> Result<Asked> {
    let rule = link.rule.as_ref();
    let rule = rule.map_err(|why| eyre!("{} cannot be kept: {why:#}", link.mate))?;
    let is_own_moving = link.ends[1] == own;
    // the faces of the first and of the second side, in the spaces of the two occurrences
    let sides = |[stays, moves]: &[Datum; 2]| {
        let (own, other) = if is_own_moving {
            (moves, stays)
        } else {
            (stays, moves)
        };
        let other = other.moved(beside)?;
        Ok::<_, eyre::Report>(if is_parent_first {
            [other, own.clone()]
        } else {
            [own.clone(), other]
        })
    };
    let does_second_stay = is_own_moving != is_parent_first;
    Ok(match rule {
        Rule::Planes { faces, gap } => Asked::Planes {
            faces: sides(faces)?,
            gap: gap.clone(),
            does_second_stay,
        },
        Rule::Axes(faces) => Asked::Axes(sides(faces)?),
        Rule::Angle { faces, angle } => Asked::Angle {
            faces: sides(faces)?.map(|own| own.direction()),
            angle: angle.clone(),
        },
    })
}
