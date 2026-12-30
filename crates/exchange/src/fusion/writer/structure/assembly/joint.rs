//! The joint that holds an occurrence to another one, or to the design

use eyre::{OptionExt, Result};

use super::super::item::{self, Beside, Shared};
use super::super::names;
use super::super::parameter::{Formula, Parameter};
use super::super::tables::{Need, Owned};
use super::records::motion::{self, Connector, Kept, Motion, Partner};
use super::records::{self, Around, Joint, Side, Use};
use super::{Added, Held, Pose, Root, Standing, With, base, catalog, change};

/// What each size of a joint is for
const ROLES: [&str; 4] = ["alignAngle", "alignOffsetX", "alignOffsetY", "alignOffsetZ"];

/// The number of the first value that a design shows
const FIRST_VALUE: u32 = 4;

/// The component that one side of a joint is in
#[derive(Clone)]
struct Within {
    /// What its records and those of its steps share
    around: Around,
    /// The table that counts its steps
    counters: u64,
    origin: u64,
    /// The origin as a point
    point: u64,
}

/// What a side says about its joint
enum Of<'a> {
    /// A side in an occurrence has the identity of the joint
    Occurrence(&'a str),
    /// The side of the design names the joint
    Design(u64),
}

impl Root {
    /// The component of an occurrence, or the design
    fn within(&self, added: Option<&Added>) -> Within {
        let around = self.around();
        let Some(added) = added else {
            return Within {
                around,
                counters: self.host.tables.context,
                origin: self.host.origin,
                point: self.host.point,
            };
        };
        Within {
            around: Around {
                owned: added.by.record(added.part.host.tables.owned),
                context: added.context.clone(),
                ..around
            },
            counters: added.by.record(added.part.host.tables.context),
            origin: added.by.record(added.part.host.origin),
            point: added.by.record(added.part.host.point),
        }
    }

    /// Holds an occurrence to another one or to the design. Returns what ties the joint to the places
    /// of the design
    pub(super) fn join(
        &mut self,
        added: &[Added],
        standing: &mut [Standing],
        place: usize,
        held: &Held,
    ) -> Result<u64> {
        let sides = match held.with {
            With::Design => [Some(place), None],
            With::Occurrence {
                place: other,
                is_first: false,
            } => [Some(place), Some(other)],
            With::Occurrence {
                place: other,
                is_first: true,
            } => [Some(other), Some(place)],
        };
        // the first number of an occurrence is left for the relations with the design
        let least = if held.with == With::Design { 1 } else { 2 };
        for side in sides.into_iter().flatten() {
            let own = standing.get_mut(side).ok_or_eyre("no such occurrence")?;
            own.run = least.max(own.run + 1);
        }
        let standing = &*standing;
        let own_component = |side: &Standing| &added[side.component];
        let sides = sides.map(|side| side.map(|side| &standing[side]));

        let [relation, joint] = self.reserve();
        let operands = [self.reserve(), self.reserve()];
        let rests = [held.rest, held.frames[1]];
        for ((ids, side), rest) in operands.iter().zip(sides).zip(&rests) {
            let of = side.map(|side| (side, own_component(side).context.as_str()));
            self.operand(*ids, (joint, Use::Join), of, rest)?;
        }
        let identity = self.varied(&standing[place].identity)?;
        let mut scopes = [0; 2];
        for ((scope, side), frame) in scopes.iter_mut().zip(sides).zip(&held.frames) {
            let within = self.within(side.map(own_component));
            let of = match side {
                Some(_) => Of::Occurrence(&identity),
                None => Of::Design(joint),
            };
            *scope = self.side(&within, frame, of)?;
        }

        let mut sizes = [0; 4];
        for (((id, role), size), local) in sizes.iter_mut().zip(ROLES).zip(&held.sizes).zip(0..) {
            *id = self.size(joint, local, role, size)?;
        }
        let ends = self.reserve_ends();
        let [tie, group] = self.reserve();
        let motions = Motion::of(held.kind);
        let values: Vec<u64> = motions.iter().map(|_| self.segment.reserve()).collect();
        let identities = [self.varied(&identity)?, self.varied(&identity)?];
        let ordinal = self.count(self.host.tables.context, "DcJointAssembleFeatureMetaType")?;
        let around = self.around();
        let draft = records::joint(
            &around,
            &Joint {
                sides: scopes,
                frames: held.frames,
                identities: [&identities[0], &identities[1], &identity],
                sizes,
                operands: operands.map(|own| own[0]),
                relation,
                made: ends.made,
                scene: self.host.scene,
                number: ordinal,
            },
            ends.beside,
        )?;
        self.put(joint, records::JOINT, draft)?;

        // a joint comes after the one before, and the first one after all places
        let is_own = |other: &Standing| {
            let mut sides = sides.iter().flatten();
            sides.any(|side| side.placed == other.placed)
        };
        let (own, others): (Vec<&Standing>, Vec<&Standing>) =
            standing.iter().partition(|other| is_own(other));
        let mut needs = vec![(self.host.origin, Need::Origin)];
        needs.extend(own.iter().map(|own| (own.placed, Need::Input)));
        match self.joints.last() {
            Some(last) => needs.push((*last, Need::Changed)),
            None => needs.extend(others.iter().map(|own| (own.placed, Need::Changed))),
        }
        needs.extend(scopes.map(|side| (side, Need::Geometry)));
        needs.extend(sizes.map(|size| (size, Need::Input)));
        let mut of: Vec<u64> = needs.iter().map(|need| need.0).collect();
        of.push(joint);
        self.beside(joint, &of, ends.beside)?;
        self.made_nothing(ends.made)?;

        let kept = Kept {
            kind: held.kind,
            ordinal,
            links: [catalog::ROOT, self.host.component],
        };
        let [first, second] = sides.map(|side| {
            side.map(|side| Partner {
                occurrence: side.occurrence,
                number: side.number,
                run: side.run,
            })
        });
        let [first_rest, second_rest] = rests;
        let connectors = [
            Connector {
                partner: first,
                rest: first_rest,
            },
            Connector {
                partner: second,
                rest: second_rest,
            },
        ];
        let draft = motion::relation(relation, kept, &connectors, self.host.relations)?;
        self.put(relation, records::RELATION, draft)?;
        let draft = motion::relation_group(relation, kept, &values, self.host.relation_groups)?;
        self.put(group, records::RELATION_GROUP, draft)?;
        for (own, motion) in values.iter().zip(motions) {
            let draft = motion::value(*motion, group, FIRST_VALUE + self.values)?;
            self.put(*own, motion.value_kind(), draft)?;
            self.values += 1;
        }
        let draft = motion::relation_use(held.kind, joint, group, self.host.places);
        self.put(tie, records::RELATION_USE, draft)?;
        base::lengthen(&mut self.segment, self.host.relations, &[relation])?;
        base::lengthen(&mut self.segment, self.host.relation_groups, &[group])?;

        self.number(joint);
        self.owned.extend(sizes.into_iter().chain([joint]));
        self.ordered.extend(sizes.into_iter().chain([joint]));
        self.needs.push((joint, needs));
        self.timeline.push(joint);
        self.joints.push(joint);
        Ok(tie)
    }

    /// The frame at the origin of a component, as one side of a joint
    fn side(&mut self, within: &Within, at: &Pose, of: Of) -> Result<u64> {
        let around = &within.around;
        let [scope, frame, settings, point] = self.reserve();
        let point_beside = self.reserve_beside();
        let [place] = self.reserve();
        let place_beside = self.reserve_beside();
        let [names] = self.reserve();
        let frame_beside = self.reserve_beside();
        let ends = self.reserve_ends();
        let [point_wrapper, frame_wrapper, track, pointer, tracked] = self.reserve();
        let side = Side {
            scope,
            frame,
            settings,
            point,
            place,
        };
        let shared = Shared {
            scope,
            owned: around.owned,
            clock: around.clock,
            asset: around.asset.clone(),
            context: around.context.clone(),
        };
        let number = self.count(within.counters, "DcJointOriginFeatureMetaType")?;
        let (identity, joint) = match of {
            Of::Occurrence(identity) => (identity, None),
            Of::Design(joint) => (records::NOBODY, Some(joint)),
        };
        let draft = records::side(
            around,
            side,
            (identity, number),
            ends.made,
            joint,
            ends.beside,
        )?;
        self.put(scope, records::SIDE, draft)?;
        let draft = records::frame(around, side, at, frame_wrapper, frame_beside);
        self.put(frame, records::FRAME, draft)?;
        self.put(
            settings,
            records::FRAME_SETTINGS,
            records::frame_settings(frame),
        )?;
        let draft = item::hole_point(&shared, [0.0; 3], place, point_wrapper, point_beside);
        self.put_item(point, &item::HOLE_POINT, draft)?;
        self.beside(point, &[place], point_beside)?;
        let draft = item::place(&shared, names, track, place_beside)?;
        self.put_item(place, &item::PLACE, draft)?;
        self.beside(place, &[place], place_beside)?;
        self.beside(frame, &[point], frame_beside)?;
        self.beside(scope, &[within.origin, scope, frame], ends.beside)?;
        self.made_nothing(ends.made)?;
        for id in [names, tracked] {
            self.put_item(id, &item::WHOLE, item::whole(within.point))?;
        }
        for id in [point_wrapper, frame_wrapper] {
            self.put_item(id, &item::WRAPPER, item::wrapper())?;
        }
        self.put_item(track, &item::POINT_TRACK, records::point_track(pointer))?;
        self.put_item(pointer, &item::POINTER, item::pointer(tracked))?;

        self.number(scope);
        let owned = [point, place, frame, scope];
        if around.owned == self.host.tables.owned {
            self.owned.extend(owned);
        } else {
            change(&mut self.segment, around.owned, |t: &mut Owned| {
                t.records().extend(owned);
                Ok(())
            })?;
        }
        self.ordered.extend([place, point, frame, scope]);
        self.needs.extend([
            (
                scope,
                vec![(within.origin, Need::Origin), (frame, Need::Input)],
            ),
            (frame, vec![(point, Need::Input)]),
            (point, vec![(place, Need::Input)]),
        ]);
        Ok(scope)
    }

    fn reserve_beside(&mut self) -> Beside {
        let [times, companion] = self.reserve();
        Beside { times, companion }
    }

    /// A size of a joint with its owner
    fn size(&mut self, joint: u64, local: u32, role: &str, size: &Formula) -> Result<u64> {
        let [parameter, owner, time] = self.reserve();
        let ordinal = names::last_place(&self.segment, &self.sizes)? + 1;
        let first = self
            .sizes
            .members
            .first()
            .ok_or_eyre("the design has no size")?;
        let kind = self.segment.type_of(self.segment.get(*first)?).clone();
        let name = self.taken.next(ordinal);
        let made = Parameter::read(&self.segment, *first)?.like(ordinal, owner, role, size, name);
        self.segment.add(parameter, &kind, made.encode()?, None)?;
        names::append(&mut self.segment, &self.sizes, &[parameter], ordinal)?;
        self.sizes.members.push(parameter);
        let around = self.around();
        let shared = Shared {
            scope: joint,
            owned: around.owned,
            clock: around.clock,
            asset: around.asset,
            context: around.context,
        };
        let draft = item::owner(&shared, local, ordinal, size.value, parameter, time);
        self.put_item(owner, &item::OWNER, draft)?;
        self.put_item(time, &item::TIMES, item::owner_time(owner, self.clock))?;
        Ok(owner)
    }
}
