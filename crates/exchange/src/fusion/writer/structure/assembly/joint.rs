//! The joint that holds an occurrence to another one, or to the design

use eyre::{OptionExt, Result, bail};

use super::super::super::joint::{Along, Frame, Origin};
use super::super::item::{self, Beside, Line, Shared};
use super::super::names;
use super::super::parameter::{Formula, Parameter, Unit};
use super::super::tables::{Need, Owned};
use super::base::Datums;
use super::records::motion::{self, Connector, Kept, Motion, Partner};
use super::records::side::{self, Away, Of, Picked, Side};
use super::records::{self, Around, Joint, Sizes, Use};
use super::{Added, Held, Pose, Root, Standing, With, base, catalog, change};

/// What the angles of a joint around x and y are for
pub const TILTS: [&str; 2] = ["alignAngleX", "alignAngleY"];

/// What the angle of a joint around z and its offsets are for
pub const ROLES: [&str; 4] = ["alignAngle", "alignOffsetX", "alignOffsetY", "alignOffsetZ"];

/// What the offsets of a frame and its angle are for
pub const FRAME_ROLES: [&str; 4] = ["OffsetX", "OffsetY", "OffsetZ", "AngleZ"];

/// The angle around y of a joint, which only goes with one around x
pub const NO_TILT: &str = "0 deg";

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
    datums: Datums,
}

/// A side of a joint in the design
struct Placed {
    scope: u64,
    /// Whether it is a step of its own, which comes before the joint
    is_step: bool,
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
                datums: self.host.datums,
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
            datums: added.part.host.datums.moved(|id| added.by.record(id)),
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
        for ((ids, side), rest) in operands.iter().zip(sides).zip(&held.rests) {
            let of = side.map(|side| (side, own_component(side).context.as_str()));
            self.operand(*ids, (joint, Use::Join), of, rest)?;
        }
        let own_identity = &standing[place].identity;
        let identity = self.varied(own_identity)?;
        let [first, second] = &held.joint.frames;
        let mut placed = Vec::with_capacity(2);
        for ((side, frame), at) in sides.iter().zip([first, second]).zip(&held.frames) {
            let within = self.within(side.map(own_component));
            // a side of the design names its joint
            let step = side.is_none().then_some(joint);
            placed.push(self.side(&within, (frame, at), (&identity, step))?);
        }
        let [first, second] = placed.as_slice() else {
            bail!("a joint has two sides");
        };
        let scopes = [first.scope, second.scope];
        // only a side that is no step of its own finds the joint by its identity
        let identity = if first.is_step && second.is_step {
            records::NOBODY
        } else {
            &identity
        };

        let sizes = self.joint_sizes(joint, held)?;
        let owners = sizes.in_order();
        let ends = self.reserve_ends();
        let [tie, group] = self.reserve();
        let motions = Motion::of(held.joint.freedom);
        let values: Vec<u64> = motions.iter().map(|_| self.segment.reserve()).collect();
        let identities = [self.varied(own_identity)?, self.varied(own_identity)?];
        let ordinal = self.count(self.host.tables.context, "DcJointAssembleFeatureMetaType")?;
        let around = self.around();
        let draft = records::joint(
            &around,
            &Joint {
                sides: scopes,
                frames: held.frames,
                identities: [&identities[0], &identities[1], identity],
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
        needs.extend(owners.iter().map(|&size| (size, Need::Input)));
        let mut of: Vec<u64> = needs.iter().map(|need| need.0).collect();
        of.push(joint);
        self.beside(joint, &of, ends.beside)?;
        self.made_nothing(ends.made)?;

        let kept = Kept {
            freedom: held.joint.freedom,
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
        let [first_rest, second_rest] = held.rests;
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
        let draft = motion::relation_use(held.joint.freedom, joint, group, self.host.places);
        self.put(tie, records::RELATION_USE, draft)?;
        base::lengthen(&mut self.segment, self.host.relations, &[relation])?;
        base::lengthen(&mut self.segment, self.host.relation_groups, &[group])?;

        self.number(joint);
        self.owned.extend(owners.iter().copied().chain([joint]));
        self.ordered.extend(owners.into_iter().chain([joint]));
        self.needs.push((joint, needs));
        let steps = placed.iter().filter(|own| own.is_step);
        self.timeline.extend(steps.map(|own| own.scope));
        self.timeline.push(joint);
        self.joints.push(joint);
        Ok(tie)
    }

    /// The sizes of a joint with their owners
    fn joint_sizes(&mut self, joint: u64, held: &Held) -> Result<Sizes> {
        let owned = self.host.tables.owned;
        let mut locals = 0..;
        let mut size = |root: &mut Self, role, own: &Formula| {
            let local = locals.next().unwrap_or_default();
            root.size((joint, owned), local, role, own)
        };
        let of = &held.joint;
        let tilts = match &of.tilt {
            None => None,
            Some(tilt) => {
                let none = Formula {
                    name: None,
                    equation: NO_TILT.to_owned(),
                    value: 0.0,
                    unit: Unit::Angle,
                };
                let [around_x, around_y] = TILTS;
                Some([size(self, around_x, tilt)?, size(self, around_y, &none)?])
            }
        };
        let [angle, x, y, z] = ROLES;
        let [along_x, along_y, along_z] = &of.shift;
        Ok(Sizes {
            tilts,
            angle: size(self, angle, &of.angle)?,
            shift: [
                size(self, x, along_x)?,
                size(self, y, along_y)?,
                size(self, z, along_z)?,
            ],
        })
    }

    /// One side of a joint, whose frame is at a place now. `joint` has the identity of the joint,
    /// and its step for the side of the design
    fn side(
        &mut self,
        within: &Within,
        (frame, at): (&Frame<Formula>, &Pose),
        (identity, step): (&str, Option<u64>),
    ) -> Result<Placed> {
        let around = &within.around;
        let [scope, own, settings] = self.reserve();
        let shared = Shared {
            scope,
            owned: around.owned,
            clock: around.clock,
            asset: around.asset.clone(),
            context: around.context.clone(),
        };
        let point = self.origin_point(&shared, within.datums.point)?;
        let of = match frame {
            Frame::Plain => Of::Joint { step },
            Frame::Origin(origin) => Of::Away(self.away(within, &shared, origin, at)?),
        };
        let side = Side {
            scope,
            frame: own,
            settings,
            point,
            of,
        };
        let frame_beside = self.reserve_beside();
        let ends = self.reserve_ends();
        let [wrapper] = self.reserve();
        let number = self.count(within.counters, "DcJointOriginFeatureMetaType")?;
        let draft = side::side(around, &side, (identity, number), ends.made, ends.beside)?;
        self.put(scope, records::SIDE, draft)?;
        let draft = side::frame(around, &side, at, wrapper, frame_beside)?;
        self.put(own, records::FRAME, draft)?;
        let draft = side::frame_settings(&side);
        self.put(settings, records::FRAME_SETTINGS, draft)?;
        self.put_item(wrapper, &item::WRAPPER, item::wrapper())?;

        let inputs = side.inputs().into_iter().map(|own| own.own);
        let inputs: Vec<u64> = side.sizes().iter().copied().chain(inputs).collect();
        self.beside(own, &inputs, frame_beside)?;
        self.beside(scope, &[within.origin, scope, own], ends.beside)?;
        self.made_nothing(ends.made)?;
        self.number(scope);

        // each record comes after those that it needs
        let mut ordered = Vec::new();
        for own in side.inputs() {
            ordered.extend([own.place, own.own]);
        }
        let after_point = 2;
        ordered.splice(after_point..after_point, side.sizes().iter().copied());
        self.ordered.extend(ordered);
        self.ordered.extend([own, scope]);
        let mut owned = side.parts();
        owned.extend([own, scope]);
        if around.owned == self.host.tables.owned {
            self.owned.extend(owned);
        } else {
            change(&mut self.segment, around.owned, |t: &mut Owned| {
                t.records().extend(owned);
                Ok(())
            })?;
        }
        let needs = inputs.into_iter().map(|id| (id, Need::Input)).collect();
        self.needs.extend([
            (
                scope,
                vec![(within.origin, Need::Origin), (own, Need::Input)],
            ),
            (own, needs),
        ]);
        let picked = side.inputs().into_iter();
        let picked = picked.map(|own| (own.own, vec![(own.place, Need::Input)]));
        self.needs.extend(picked);
        Ok(Placed {
            scope,
            is_step: matches!(frame, Frame::Origin(_)),
        })
    }

    /// What puts a frame away from the origin of its component
    fn away(
        &mut self,
        within: &Within,
        shared: &Shared,
        origin: &Origin<Formula>,
        at: &Pose,
    ) -> Result<Away> {
        let mut sizes = [0; 4];
        let [x, y, z] = &origin.shift;
        let all = [x, y, z, &origin.turn];
        for (((id, role), size), local) in sizes.iter_mut().zip(FRAME_ROLES).zip(all).zip(0..) {
            *id = self.size((shared.scope, shared.owned), local, role, size)?;
        }
        let axes = match origin.up.beside() {
            None => None,
            Some(beside) => Some([
                self.direction(shared, within, origin.up)?,
                self.direction(shared, within, beside)?,
            ]),
        };
        let [shown] = self.reserve();
        let list = within.datums.frames;
        self.put(shown, records::JOINT_ORIGIN, side::shown(shown, at, list)?)?;
        base::lengthen(&mut self.segment, list, &[shown])?;
        Ok(Away {
            shown,
            sizes,
            axes,
            is_flipped: origin.is_flipped,
        })
    }

    /// The origin of a component as the point of a frame
    fn origin_point(&mut self, shared: &Shared, point: u64) -> Result<Picked> {
        let [own, wrapper, track, pointer] = self.reserve();
        let beside = self.reserve_beside();
        let place = self.place(shared, point, (track, pointer))?;
        let draft = item::hole_point(shared, [0.0; 3], place, wrapper, beside);
        self.put_item(own, &item::HOLE_POINT, draft)?;
        self.beside(own, &[place], beside)?;
        self.put_item(wrapper, &item::WRAPPER, item::wrapper())?;
        self.put_item(track, &item::POINT_TRACK, side::point_track(pointer))?;
        Ok(Picked { own, place })
    }

    /// An axis of a component as a direction of a frame
    fn direction(&mut self, shared: &Shared, within: &Within, axis: Along) -> Result<Picked> {
        let [along_x, along_y] = within.datums.axes;
        let record = match axis {
            Along::X => along_x,
            Along::Y => along_y,
            Along::Z => bail!("a frame with z upright names no axis"),
        };
        let line: Line = side::read_axis(&self.segment.get(record)?.body)?;
        let [own, wrapper, track, pointer] = self.reserve();
        let beside = self.reserve_beside();
        let place = self.place(shared, record, (track, pointer))?;
        let number = side::axis_number(axis);
        let draft = item::axis_direction(shared, number, line, [place, wrapper], beside);
        self.put_item(own, &item::HOLE_CARRIER, draft)?;
        self.beside(own, &[place], beside)?;
        self.put_item(wrapper, &item::WRAPPER, item::wrapper())?;
        let draft = item::edge_track(line, Some(pointer));
        self.put_item(track, &item::EDGE_TRACK, draft)?;
        Ok(Picked { own, place })
    }

    /// Names a datum of a component as something that was picked. The track gets a pointer to it
    fn place(&mut self, shared: &Shared, datum: u64, (track, pointer): (u64, u64)) -> Result<u64> {
        let [place, names, tracked] = self.reserve();
        let beside = self.reserve_beside();
        let draft = item::place(shared, names, track, beside)?;
        self.put_item(place, &item::PLACE, draft)?;
        self.beside(place, &[place], beside)?;
        for id in [names, tracked] {
            self.put_item(id, &item::WHOLE, item::whole(datum))?;
        }
        self.put_item(pointer, &item::POINTER, item::pointer(tracked))?;
        Ok(place)
    }

    fn reserve_beside(&mut self) -> Beside {
        let [times, companion] = self.reserve();
        Beside { times, companion }
    }

    /// A size of a joint or a frame with its owner. The list of the design has all sizes, whichever
    /// component has the step
    fn size(
        &mut self,
        (scope, owned): (u64, u64),
        local: u32,
        role: &str,
        size: &Formula,
    ) -> Result<u64> {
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
            scope,
            owned,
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
