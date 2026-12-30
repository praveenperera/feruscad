//! The joint that holds an occurrence at a place that sizes compute

use eyre::{OptionExt, Result};

use super::super::item::{self, Beside, Shared};
use super::super::names;
use super::super::parameter::{Formula, Parameter};
use super::super::tables::{Need, Owned};
use super::records::{self, Around, Joint, Side, Use};
use super::{Added, Held, Pose, Root, Standing, base, catalog, change};

/// What each size of a joint is for
const ROLES: [&str; 4] = ["alignAngle", "alignOffsetX", "alignOffsetY", "alignOffsetZ"];

/// The component that one side of a joint is in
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
    /// The side of the occurrence has the identity of the joint
    Moved(&'a str),
    /// The side of the design names the joint
    Fixed(u64),
}

impl Root {
    /// Lets sizes compute the place of an occurrence. Returns what ties the joint to the places of
    /// the design
    pub(super) fn join(
        &mut self,
        added: &Added,
        standing: &[Standing],
        place: usize,
        held: &Held,
    ) -> Result<u64> {
        let own = standing.get(place).ok_or_eyre("no such occurrence")?;
        let around = self.around();
        let [relation, joint] = self.reserve();
        let operands = [self.reserve(), self.reserve()];
        let by_joint = (joint, Use::Join);
        let (_, at) = *own
            .after
            .last()
            .ok_or_eyre("the occurrence stands nowhere")?;
        self.operand(operands[0], by_joint, Some((own, &added.context)), &at)?;
        self.operand(operands[1], by_joint, None, &super::STILL)?;
        let identity = self.varied(&own.identity)?;

        let component = Within {
            around: Around {
                owned: added.by.record(base::OWNED),
                context: added.context.clone(),
                ..around.clone()
            },
            counters: added.by.record(base::CONTEXT),
            origin: added.by.record(base::ORIGIN),
            point: added.by.record(base::POINT),
        };
        let moved = self.side(&component, &held.frames[0], Of::Moved(&identity))?;
        let design = Within {
            around: around.clone(),
            counters: base::CONTEXT,
            origin: base::ORIGIN,
            point: base::POINT,
        };
        let fixed = self.side(&design, &held.frames[1], Of::Fixed(joint))?;

        let mut sizes = [0; 4];
        for (((id, role), size), local) in sizes.iter_mut().zip(ROLES).zip(&held.sizes).zip(0..) {
            *id = self.size(joint, local, role, size)?;
        }
        let ends = self.reserve_ends();
        let [tie, group] = self.reserve();
        let sides = [moved, fixed];
        let identities = [self.varied(&identity)?, self.varied(&identity)?];
        let draft = records::joint(
            &around,
            &Joint {
                sides,
                frames: held.frames,
                identities: [&identities[0], &identities[1], &identity],
                sizes,
                operands: operands.map(|own| own[0]),
                relation,
                made: ends.made,
                scene: base::SCENE,
                number: self.count(base::CONTEXT, "DcJointAssembleFeatureMetaType")?,
            },
            ends.beside,
        )?;
        self.put(joint, records::JOINT, draft)?;
        let places: Vec<u64> = standing.iter().map(|other| other.placed).collect();
        let mut of = vec![base::ORIGIN, joint];
        of.extend(places.iter().chain(&sides).chain(&sizes));
        self.beside(joint, &of, ends.beside)?;
        self.made_nothing(ends.made)?;

        let links = [catalog::ROOT, base::COMPONENT];
        let draft = records::relation(
            own.occurrence,
            own.number,
            &held.frames,
            links,
            base::RELATIONS,
        )?;
        self.put(relation, records::RELATION, draft)?;
        let draft = records::relation_group(relation, links, base::RELATION_GROUPS)?;
        self.put(group, records::RELATION_GROUP, draft)?;
        let draft = records::relation_use(joint, group, base::PLACES);
        self.put(tie, records::RELATION_USE, draft)?;
        self.relate(base::RELATIONS, base::RELATION_LIST, relation)?;
        self.relate(base::RELATION_GROUPS, base::GROUP_LIST, group)?;

        self.number(joint);
        self.owned.extend(sizes.into_iter().chain([joint]));
        self.ordered.extend(sizes.into_iter().chain([joint]));
        let mut needs = vec![(base::ORIGIN, Need::Origin)];
        needs.extend(places.iter().map(|&other| {
            let is_own = other == own.placed;
            (other, if is_own { Need::Input } else { Need::Changed })
        }));
        needs.extend(sides.map(|side| (side, Need::Geometry)));
        needs.extend(sizes.map(|size| (size, Need::Input)));
        self.needs.push((joint, needs));
        self.timeline.push(joint);
        Ok(tie)
    }

    /// Adds to a list of relations, which states their count twice
    fn relate(&mut self, list: u64, [count, at]: [usize; 2], id: u64) -> Result<()> {
        self.lengthen(list, at, &[id])?;
        let record = self.segment.get_mut(list)?;
        let (before, own) = record.body.split_at_mut(at);
        before[count..count + 4].copy_from_slice(&own[..4]);
        Ok(())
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
            Of::Moved(identity) => (identity, None),
            Of::Fixed(joint) => (records::NOBODY, Some(joint)),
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
        if around.owned == base::OWNED {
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
