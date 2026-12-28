//! Adds finished items to the timeline of a design
//!
//! The design has to start with extrusions that each made a body. Each item then changes one of
//! those bodies, and stands with its sizes, inputs and needs in every list of the file

use std::collections::{BTreeMap, BTreeSet};

use eyre::{OptionExt, Result, bail, ensure};

use super::bytes::{Reader, Writer};
use super::item::{
    self, Beside, BodyUse, Clock, Draft, EdgeRecipe, Kind, Neighbors, Role, Shared, Tail,
};
use super::names::{self, Collection};
use super::parameter::{Formula, Parameter, Unit};
use super::segment::{Record, Segment};
use super::tables::{Context, Identities, Need, Needs, Ordered, Owned, Table, Timeline};

/// The type of the item of a sketch
pub const SKETCH: &str = "8DA771B7-52ED-42FC-94E2-2353FE141373";
pub(crate) const CONTAINER: &str = "44A64366-4BD3-4B24-881A-F94C206E8F2D";
const POINT: &str = "C2CEDAE7-1716-47C1-B7B1-07B70081D0FB";
const LINE: &str = "DCA267ED-D615-4934-B64F-AD805E8003E2";
const CIRCLE: &str = "F0130424-8B7E-4092-93C9-1CA807482534";
const NODE: &str = "D26351F0-5940-4D23-AA20-2C35475A6D9E";
const MADE_BODY: &str = "ABA79BE7-D8D2-4C17-B59B-C2035E111F77";
const ORIGIN: &str = "5D15E992-1E93-4D79-A553-10D2624148AE";
const SNAPSHOT: &str = "E55D0457-898F-4A8E-B1A5-C85BDBA8794F";

/// A sketch of the timeline
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch {
    scope: u64,
    container: u64,
    /// Its points
    pub points: Vec<Point>,
    /// Its curves in the order in which they were drawn
    pub curves: Vec<Drawn>,
}

/// A point of a sketch
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    record: u64,
    /// Its lasting tag
    pub tag: u64,
    /// Its place in cm
    pub at: [f64; 2],
}

/// A curve of a sketch
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    /// Its lasting number
    pub id: u64,
    /// What it is
    pub form: Form,
}

/// What a curve of a sketch is
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// A line between two points, from its start to its end
    Line([Point; 2]),
    /// A part of a circle between two points, from its start to its end
    Arc([Point; 2]),
    /// A whole circle around a point
    Circle(Point),
}

impl Form {
    fn ends(&self) -> Option<[u64; 2]> {
        match self {
            Self::Line(ends) | Self::Arc(ends) => Some(ends.map(|point| point.record)),
            Self::Circle(_) => None,
        }
    }
}

/// Where a cut goes from the plane of its sketch
#[derive(Clone, Debug, PartialEq)]
pub struct Depth {
    /// How far from the sketch it starts, or nothing for one that starts on the sketch
    pub from: Option<Formula>,
    /// How far it goes from there along the normal, or against it for a number below 0
    pub along: Formula,
}

/// An edge of an extrusion that a fillet or chamfer changes
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    /// How it is found again
    pub recipe: EdgeRecipe,
    /// Where it starts, in cm
    pub from: [f64; 3],
    /// How it runs from there to its end
    pub along: [f64; 3],
}

/// The size of a hole and its way
#[derive(Clone, Debug, PartialEq)]
pub struct Drill {
    /// How wide it is
    pub diameter: Formula,
    /// The angle of its tip, which leaves no trace when it goes through everything
    pub tip: Formula,
}

/// An item that was added
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    /// Its scope
    pub scope: u64,
    /// Its first lasting number, which the names of its faces have
    pub identity: u64,
    /// The state of the solid after it
    pub state: u32,
}

/// The place of a body among all that extrusions made
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BodyIndex(usize);

/// A body that items change
#[derive(Clone, Debug)]
struct Body {
    node: u64,
    name: String,
    record: u64,
    made_by: u64,
    identity: u64,
    key: u32,
    /// The items that changed it later, in their order
    changed_by: Vec<u64>,
}

/// The lists that name every item
#[derive(Clone, Debug)]
struct Lists {
    timeline: (u64, Timeline),
    owned: (u64, Owned),
    ordered: (u64, Ordered),
    needs: (u64, Needs),
    identities: (u64, Identities),
    context: (u64, Context),
}

/// A design that takes more items
#[derive(Clone, Debug)]
pub struct Design {
    segment: Segment,
    lists: Lists,
    parameters: Collection,
    taken: names::Taken,
    origin: u64,
    bodies: Vec<Body>,
    clock: Clock,
    asset: String,
    context: String,
    /// The last item that changed the solid, and the state after it
    last: (u64, u32),
    next_identity: u32,
}

/// The records of an item while they are collected
struct Work {
    /// The body that the item changes
    target: BodyIndex,
    shared: Shared,
    refs: Vec<u64>,
    /// A record that the scope names behind all others, whatever its number is
    set: Option<u64>,
    needs: BTreeMap<u64, Vec<(u64, Need)>>,
}

/// The numbers of the records for a group of edges, which stand in two runs
struct EdgeIds {
    group: [u64; 3],
    members: Vec<[u64; 4]>,
}

/// The second run, which follows the sizes of the item
struct FaceIds {
    tracks: Vec<u64>,
    wrapper: u64,
    rounds: Vec<[u64; 2]>,
}

impl Work {
    fn input(&mut self, id: u64, needs: &[(u64, Need)]) {
        self.refs.push(id);
        if !needs.is_empty() {
            self.needs.insert(id, needs.to_vec());
        }
    }
}

fn scope_state(record: &Record, family: &str) -> Result<u32> {
    let mut wanted = Writer::default();
    wanted.utf16(family)?;
    let mut places = record.body.windows(wanted.0.len());
    let at = places
        .position(|w| w == wanted.0)
        .ok_or_eyre("the scope has no family")?;
    Reader::at(
        &record.body,
        at.checked_sub(4).ok_or_eyre("the scope is too short")?,
    )
    .u32()
}

/// The only record of a type that a scope names
fn of_scope<'a>(segment: &'a Segment, scope: &Record, guid: &str) -> Result<&'a Record> {
    let all = segment.all_of(guid).into_iter();
    let all: Vec<_> = all.filter(|r| scope.names(r.id)).collect();
    match all.as_slice() {
        [one] => Ok(*one),
        _ => bail!("item {} has {} records {guid}", scope.id, all.len()),
    }
}

/// The extrusion that made the body which an item names as its input, or nothing for an item that
/// names no whole body. A body stands there twice, and a hole names it for two reasons, and all of
/// them have to agree
pub fn changed_body(segment: &Segment, item: u64) -> Result<Option<u64>> {
    let scope = segment.get(item)?;
    let bodies = segment.all_of(item::BODY.guid()).into_iter();
    let mut named = BTreeSet::new();
    for body in bodies.filter(|record| scope.names(record.id)) {
        let mut r = Reader::new(&body.body);
        r.take(10 + 4)?;
        named.insert(r.u64()?.to_string());
        r.take(4)?;
        let recipe = r.reference()?.ok_or_eyre("the body has no recipe")?;
        let mut r = Reader::new(&segment.get(recipe)?.body);
        r.take(10 + 4 * 4)?;
        named.insert(r.ascii()?);
    }
    let Some(identity) = named.pop_first() else {
        return Ok(None);
    };
    ensure!(
        named.is_empty(),
        "item {item} names the bodies of {identity} and {named:?}"
    );
    let identities: Identities = Table::of(segment)?.1;
    let made_by = identities.scope(identity.parse()?);
    let made_by = made_by.ok_or_eyre(format!("no item has the number {identity}"))?;
    Ok(Some(made_by))
}

impl Body {
    /// The body that an extrusion made
    fn made_by(segment: &Segment, lists: &Lists, extrusion: u64) -> Result<Self> {
        let scope = segment.get(extrusion)?;
        let numbers = lists.identities.1.of_scope(extrusion);
        let &identity = numbers.first().ok_or_eyre("an extrusion has no number")?;

        let node = of_scope(segment, scope, NODE)?;
        let mut r = Reader::new(&node.body);
        r.take(10)?;
        let name = r.utf16()?;
        r.take(2)?;
        let record = r.reference()?.ok_or_eyre("the body has no record")?;
        ensure!(
            r.reference()? == Some(extrusion),
            "the body is not of the extrusion"
        );

        // the table of what the extrusion made has its body as the last entry
        let made = of_scope(segment, scope, item::MADE.guid())?;
        let mut r = Reader::new(&made.body);
        r.take(10)?;
        let entries = (0..r.count(19)?).map(|_| Ok((r.reference()?, r.u64()?)));
        let entries = entries.collect::<Result<Vec<_>>>()?;
        let bodies: BTreeSet<_> = segment
            .all_of(MADE_BODY)
            .into_iter()
            .map(|r| r.id)
            .collect();
        let key = entries
            .iter()
            .find(|entry| entry.0.is_some_and(|id| bodies.contains(&id)));
        let key = key.ok_or_eyre("the body has no key")?.1.try_into()?;
        Ok(Self {
            node: node.id,
            name,
            record,
            made_by: extrusion,
            identity,
            key,
            changed_by: Vec::new(),
        })
    }
}

/// A number that a record keeps by name
fn property(record: &Record, name: &str) -> Result<u64> {
    let mut wanted = Writer::default();
    wanted.ascii(name)?.ascii("IntrinsicMetaTypeuint64")?;
    let mut places = record.body.windows(wanted.0.len());
    let at = places.position(|w| w == wanted.0);
    let at = at.ok_or_eyre(format!("record {} has no {name}", record.id))?;
    Reader::at(&record.body, at + wanted.0.len()).u64()
}

impl Design {
    /// Takes a design of sketches and extrusions that each made a body
    pub fn open(segment: Segment, parameters: BTreeSet<String>) -> Result<Self> {
        let mut timeline: Timeline = Table::of(&segment)?.1;
        let mut extrusions = Vec::new();
        for &id in timeline.items().iter() {
            let guid = &segment.type_of(segment.get(id)?).guid;
            if guid == item::CUT.guid() {
                extrusions.push(id);
            } else {
                ensure!(guid == SKETCH, "item {id} is no sketch");
            }
        }
        let taken = names::Taken::new(&segment, parameters)?;
        Self::with_bodies(segment, &extrusions, taken)
    }

    fn with_bodies(segment: Segment, extrusions: &[u64], taken: names::Taken) -> Result<Self> {
        let lists = Lists {
            timeline: Table::of(&segment)?,
            owned: Table::of(&segment)?,
            ordered: Table::of(&segment)?,
            needs: Table::of(&segment)?,
            identities: Table::of(&segment)?,
            context: Table::of(&segment)?,
        };
        let (Some(&first), Some(&last)) = (extrusions.first(), extrusions.last()) else {
            bail!("no extrusion made a body");
        };
        let bodies = extrusions
            .iter()
            .map(|&id| Body::made_by(&segment, &lists, id));
        let bodies = bodies.collect::<Result<Vec<_>>>()?;
        let state = scope_state(segment.get(last)?, "Extrude")?;

        let start = of_scope(&segment, segment.get(first)?, item::START.guid())?;
        let mut r = Reader::new(&start.body);
        r.take(10 + 11 + 4)?;
        let picked = r.reference()?.ok_or_eyre("the start has no identity")?;
        let (epoch, seconds) = (r.u32()?, r.f64()?);
        let mut r = Reader::new(&segment.get(picked)?.body);
        r.take(18)?;
        let (asset, context) = (r.utf16()?, r.utf16()?);

        let origin = segment.only(ORIGIN)?.id;
        let time = |of: u64| {
            let all = segment.all_of(item::TIMES.guid()).into_iter();
            let mut times = all.filter_map(|record| {
                // a time follows each reference
                let mut wanted = Writer::default();
                wanted.reference(of);
                let at = record
                    .body
                    .windows(wanted.0.len())
                    .position(|w| w == wanted.0)?;
                Reader::at(&record.body, at + wanted.0.len()).u64().ok()
            });
            times.next().ok_or_eyre(format!("record {of} has no time"))
        };
        let clock = Clock {
            origin: time(origin)?,
            item: time(first)?,
            epoch,
            seconds,
        };
        for &id in extrusions {
            ensure!(time(id)? == clock.item, "the extrusions have several times");
        }

        let all = segment.all_of(item::IDENTITY.guid()).into_iter();
        let numbers = all.map(|record| Reader::at(&record.body, 10).u32());
        let numbers = numbers.collect::<Result<Vec<_>>>()?;
        let next_identity = numbers.into_iter().max().unwrap_or(0) + 1;

        let mut collections = names::collections(&segment)?;
        ensure!(collections.len() == 1, "{} components", collections.len());
        Ok(Self {
            parameters: collections.remove(0),
            taken,
            last: (last, state),
            segment,
            lists,
            origin,
            bodies,
            clock,
            asset,
            context,
            next_identity,
        })
    }

    /// The bodies in the order of the extrusions that made them, each with the first lasting number
    /// of its extrusion and its key there
    pub fn bodies(&self) -> impl Iterator<Item = (BodyIndex, u64, u32)> {
        let bodies = self.bodies.iter().enumerate();
        bodies.map(|(place, body)| (BodyIndex(place), body.identity, body.key))
    }

    /// The sketches in the order of the timeline
    pub fn sketches(&mut self) -> Result<Vec<Sketch>> {
        let items = self.lists.timeline.1.items().clone();
        let mut sketches = Vec::new();
        for id in items {
            let scope = self.segment.get(id)?;
            if self.segment.type_of(scope).guid == SKETCH {
                sketches.push(self.sketch(scope)?);
            }
        }
        Ok(sketches)
    }

    fn sketch(&self, scope: &Record) -> Result<Sketch> {
        let containers = self.segment.all_of(CONTAINER).into_iter();
        let containers: Vec<_> = containers.filter(|c| scope.names(c.id)).collect();
        let [container] = containers.as_slice() else {
            bail!("sketch {} has {} containers", scope.id, containers.len());
        };
        let inside = |guid| {
            let all = self.segment.all_of(guid).into_iter();
            all.filter(|record| {
                let end = record.body.len().checked_sub(11);
                let owner = end.map(|at| Reader::at(&record.body, at).reference());
                matches!(owner, Some(Ok(Some(id))) if id == container.id)
            })
        };
        // the sketch frame has its own origin, even when a hole is drawn there
        let points = inside(POINT)
            .filter(|record| record.body.get(162) == Some(&1))
            .map(|record| {
                // the place stands after the tag, a reference and eight more bytes
                let mut r = Reader::at(&record.body, 130);
                Ok(Point {
                    record: record.id,
                    tag: property(record, "pt_tag")?,
                    at: [r.f64()?, r.f64()?],
                })
            });
        let points = points.collect::<Result<Vec<_>>>()?;
        let point = |r: &mut Reader<'_>| {
            let id = r.reference()?.ok_or_eyre("a curve lacks a point")?;
            let found = points.iter().find(|point| point.record == id);
            found.copied().ok_or_eyre("a curve lacks a point")
        };
        let mut curves = Vec::new();
        for (guid, is_line) in [(LINE, true), (CIRCLE, false)] {
            for record in inside(guid) {
                // the points stand after the geometry, the end before the start
                let mut r = Reader::at(&record.body, 270);
                let form = if is_line {
                    let end = point(&mut r)?;
                    Form::Line([point(&mut r)?, end])
                } else {
                    let center = point(&mut r)?;
                    match r.reference() {
                        Ok(Some(_)) => {
                            let mut r = Reader::at(&record.body, 281);
                            let end = point(&mut r)?;
                            Form::Arc([point(&mut r)?, end])
                        }
                        // a circle has other values here
                        _ => Form::Circle(center),
                    }
                };
                let id = property(record, "crv_primary_id")?;
                curves.push(Drawn { id, form });
            }
        }
        curves.sort_by_key(|curve| curve.id);
        Ok(Sketch {
            scope: scope.id,
            container: container.id,
            points,
            curves,
        })
    }

    fn reserve<const N: usize>(&mut self) -> [u64; N] {
        std::array::from_fn(|_| self.segment.reserve())
    }

    fn put(&mut self, id: u64, kind: &Kind, draft: Draft) -> Result<()> {
        let inner = kind.inner();
        let second = match (&inner, draft.inner) {
            (Some(inner), Some(at)) => Some((inner, at)),
            (None, None) => None,
            _ => bail!("the form of record {id} does not fit its kind {kind:?}"),
        };
        self.segment.add(id, &kind.row(), draft.values.0, second)
    }

    fn number(&mut self) -> u32 {
        self.next_identity += 1;
        self.next_identity - 1
    }

    fn work(&self, scope: u64, target: BodyIndex) -> Work {
        let shared = Shared {
            scope,
            owned: self.lists.owned.0,
            clock: self.clock,
            asset: self.asset.clone(),
            context: self.context.clone(),
        };
        Work {
            target,
            shared,
            refs: Vec::new(),
            set: None,
            needs: BTreeMap::new(),
        }
    }

    /// The records beside another: its times, which start with those of its inputs, and an empty one
    fn beside(&mut self, own: u64, inputs: &[u64], ids: Beside) -> Result<()> {
        let times = self.times(inputs);
        self.put(
            ids.times,
            &item::TIMES,
            item::times(&times, (own, self.clock.item))?,
        )?;
        self.put(ids.companion, &item::COMPANION, item::companion())
    }

    fn times(&self, of: &[u64]) -> Vec<(u64, u64)> {
        let time = |id| {
            if id == self.origin {
                self.clock.origin
            } else {
                self.clock.item
            }
        };
        let mut times: Vec<_> = of.iter().map(|&id| (id, time(id))).collect();
        times.sort_unstable();
        times
    }

    /// A size with its owner, as the next of the item
    fn size(
        &mut self,
        work: &mut Work,
        [parameter, owner, time]: [u64; 3],
        role: &str,
        size: &Formula,
    ) -> Result<()> {
        let is_owner = |id| {
            let record = self.segment.get(id);
            record.is_ok_and(|record| self.segment.type_of(record).guid == item::OWNER.guid())
        };
        let local = work
            .refs
            .iter()
            .filter(|&&id| is_owner(id))
            .count()
            .try_into()?;
        let ordinal = names::last_place(&self.segment, &self.parameters)? + 1;
        let first = *self
            .parameters
            .members
            .first()
            .ok_or_eyre("the design has no size")?;
        let kind = self.segment.type_of(self.segment.get(first)?).clone();
        let name = size
            .name
            .clone()
            .unwrap_or_else(|| self.taken.next(ordinal));
        let made = Parameter::read(&self.segment, first)?.like(ordinal, owner, role, size, name);
        self.segment.add(parameter, &kind, made.encode()?, None)?;
        names::append(&mut self.segment, &self.parameters, &[parameter], ordinal)?;
        self.parameters.members.push(parameter);
        let record = item::owner(&work.shared, local, ordinal, size.value, parameter, time);
        self.put(owner, &item::OWNER, record)?;
        self.put(time, &item::TIMES, item::owner_time(owner, self.clock))?;
        work.input(owner, &[]);
        Ok(())
    }

    /// The body as the input of an item, in a group of its own
    fn body_group(
        &mut self,
        work: &mut Work,
        ids: [u64; 7],
        role: Role,
        wrapper: u64,
    ) -> Result<()> {
        let [
            group,
            times,
            companion,
            member,
            own_times,
            own_companion,
            recipe,
        ] = ids;
        let Body {
            node,
            name,
            record,
            made_by,
            identity,
            key,
            changed_by,
        } = self.body(work.target)?.clone();
        let (used, why) = if role == Role::Through {
            let [itself, pointer, whole] = self.reserve();
            let number = self.number();
            let draft = item::identity(&work.shared, number, Some(pointer))?;
            self.put(itself, &item::IDENTITY, draft)?;
            self.put(pointer, &item::POINTER, item::pointer(whole))?;
            self.put(whole, &item::WHOLE, item::whole(record))?;
            (BodyUse::Through { itself }, Need::Geometry)
        } else {
            (BodyUse::Changed, Need::Input)
        };
        let beside = Beside { times, companion };
        self.put(
            group,
            &item::GROUP,
            item::group(&work.shared, &[member], role, wrapper, beside)?,
        )?;
        self.beside(group, &[member], beside)?;
        let beside = Beside {
            times: own_times,
            companion: own_companion,
        };
        let draft = item::body(&work.shared, identity, recipe, node, used, beside)?;
        self.put(member, &item::BODY, draft)?;
        let time = self.clock.item;
        let mut needs = vec![(made_by, why)];
        needs.extend(changed_by.into_iter().map(|id| (id, Need::Changed)));
        let of = self.times(&needs.iter().map(|need| need.0).collect::<Vec<_>>());
        let draft = item::body_times(&name, time, &of, (member, time))?;
        self.put(own_times, &item::TIMES, draft)?;
        self.put(own_companion, &item::COMPANION, item::companion())?;
        self.put(recipe, &item::RECIPE, item::body_recipe(identity, key)?)?;
        work.input(group, &[(member, Need::Input)]);
        work.input(member, &needs);
        Ok(())
    }

    fn body(&self, index: BodyIndex) -> Result<&Body> {
        self.bodies.get(index.0).ok_or_eyre("no such body")
    }

    /// Takes the region inside a loop of curves of a sketch away from a body. Each wall is named
    /// after its curve, so that the first curve makes the wall `3`
    pub fn cut(
        &mut self,
        target: BodyIndex,
        sketch: &Sketch,
        around: &[u64],
        depth: &Depth,
    ) -> Result<Made> {
        let walls = neighbors(sketch, around)?;
        let [scope] = self.reserve();
        let mut work = self.work(scope, target);
        let body: [u64; 7] = self.reserve();
        let [profile, profile_times, profile_companion] = self.reserve();
        let [region, region_times, region_companion, curves] = self.reserve();
        let offset = depth.from.as_ref().map(|from| (from, self.reserve()));
        let (along, taper) = (self.reserve(), self.reserve());
        let [start, start_times, start_companion] = self.reserve();
        let [times, companion, made] = self.reserve();
        let [body_wrapper, region_identity, wrapper] = self.reserve();
        let wall_ids: Vec<[u64; 2]> = walls.iter().map(|_| self.reserve()).collect();
        let [start_identity] = self.reserve();

        self.body_group(&mut work, body, Role::Treated, body_wrapper)?;
        self.put(body_wrapper, &item::WRAPPER, item::wrapper())?;

        let beside = Beside {
            times: profile_times,
            companion: profile_companion,
        };
        let draft = item::group(&work.shared, &[region], Role::Drawn, wrapper, beside)?;
        self.put(profile, &item::GROUP, draft)?;
        self.beside(profile, &[region], beside)?;
        self.put(wrapper, &item::WRAPPER, item::wrapper())?;
        work.input(profile, &[(region, Need::Input)]);

        let beside = Beside {
            times: region_times,
            companion: region_companion,
        };
        let (container, identity) = (sketch.container, region_identity);
        let draft = item::region(&work.shared, curves, container, identity, beside)?;
        self.put(region, &item::REGION, draft)?;
        self.beside(region, &[sketch.scope], beside)?;
        self.put(curves, &item::CURVES, item::curves(region, around)?)?;
        let number = self.number();
        self.put(
            region_identity,
            &item::IDENTITY,
            item::identity(&work.shared, number, None)?,
        )?;
        work.input(region, &[(sketch.scope, Need::Geometry)]);

        if let Some((from, ids)) = offset {
            self.size(&mut work, ids, "ProfileOffset", from)?;
        }
        self.size(&mut work, along, "AlongDistance", &depth.along)?;
        let straight = Formula {
            name: None,
            equation: "0.0 deg".to_owned(),
            value: 0.0,
            unit: Unit::Angle,
        };
        self.size(&mut work, taper, "TaperAngle", &straight)?;

        let beside = Beside {
            times: start_times,
            companion: start_companion,
        };
        self.put(
            start,
            &item::START,
            item::start(&work.shared, start_identity, beside),
        )?;
        let offset = offset.map(|(_, ids)| ids[1]);
        let inputs: Vec<u64> = [Some(profile), offset, Some(along[1]), Some(taper[1])]
            .into_iter()
            .flatten()
            .collect();
        self.beside(start, &inputs, beside)?;
        let number = self.number();
        self.put(
            start_identity,
            &item::IDENTITY,
            item::identity(&work.shared, number, None)?,
        )?;
        let needs: Vec<_> = inputs.iter().map(|&id| (id, Need::Input)).collect();
        work.input(start, &needs);

        let faces: Vec<u64> = wall_ids.iter().map(|ids| ids[0]).collect();
        self.put(made, &item::MADE, item::made(&faces, 3)?)?;
        for ((&[wall, wall_curve], &curve), beside) in wall_ids.iter().zip(around).zip(&walls) {
            self.put(wall, &item::WALL, item::wall_of(wall_curve))?;
            let draft = item::wall_curve(curve, beside)?;
            self.put(wall_curve, &item::WALL_CURVE, draft)?;
        }

        let parts = item::CutParts {
            offset,
            depth: along[1],
            taper: taper[1],
            start,
            profile,
            body: body[0],
        };
        let beside = Beside { times, companion };
        let kind = ItemKind {
            row: &item::CUT,
            family: "Extrude",
            counter: "DcExtrudeFeatureMetaType",
            identities: 2,
        };
        self.finish_item(
            work,
            kind,
            &[body[0], start],
            made,
            beside,
            |shared, _, refs, tail| item::cut(shared, parts, refs, tail, beside),
        )
    }

    /// Drills through everything at a point of a sketch
    pub fn hole(
        &mut self,
        target: BodyIndex,
        sketch: &Sketch,
        point: u64,
        drill: &Drill,
    ) -> Result<Made> {
        let at = sketch.points.iter().find(|p| p.tag == point);
        let [x, y] = at
            .ok_or_eyre(format!("point {point} is not in the sketch"))?
            .at;
        let at = [x, y, 0.0];
        let [scope] = self.reserve();
        let mut work = self.work(scope, target);
        let body: [u64; 7] = self.reserve();
        let picked: [u64; 4] = self.reserve();
        let [place, place_times, place_companion] = self.reserve();
        let [track, track_name] = self.reserve();
        let [carrier, carrier_times, carrier_companion] = self.reserve();
        let plane: [u64; 4] = self.reserve();
        let (wide, tip) = (self.reserve(), self.reserve());
        let through: [u64; 7] = self.reserve();
        let [settings, settings_times, settings_companion] = self.reserve();
        let [times, companion, made, body_wrapper] = self.reserve();
        let [point_track, pointer, point_name] = self.reserve();
        let [place_wrapper, carrier_wrapper, plane_track] = self.reserve();
        let [through_wrapper] = self.reserve();

        self.body_group(&mut work, body, Role::Drilled, body_wrapper)?;
        self.put(body_wrapper, &item::WRAPPER, item::wrapper())?;

        let name = item::sketch_point(sketch.container, point);
        self.picked(
            &mut work,
            picked,
            sketch,
            name,
            &item::SKETCH_POINT,
            point_track,
        )?;
        self.put(
            point_track,
            &item::POINT_TRACK,
            item::point_track(at, pointer),
        )?;
        self.put(pointer, &item::POINTER, item::pointer(point_name))?;
        let name = || item::sketch_point(sketch.container, point);
        self.put(point_name, &item::SKETCH_POINT, name())?;
        self.put(track, &item::POINTER, item::held_pointer(track_name))?;
        self.put(track_name, &item::SKETCH_POINT, name())?;

        let beside = Beside {
            times: place_times,
            companion: place_companion,
        };
        let draft = item::hole_point(&work.shared, at, picked[0], place_wrapper, beside);
        self.put(place, &item::HOLE_POINT, draft)?;
        self.beside(place, &[picked[0]], beside)?;
        self.put(place_wrapper, &item::WRAPPER, item::wrapper())?;
        work.input(place, &[(picked[0], Need::Input)]);

        let beside = Beside {
            times: carrier_times,
            companion: carrier_companion,
        };
        let draft = item::hole_carrier(&work.shared, plane[0], carrier_wrapper, beside);
        self.put(carrier, &item::HOLE_CARRIER, draft)?;
        self.beside(carrier, &[plane[0]], beside)?;
        self.put(carrier_wrapper, &item::WRAPPER, item::wrapper())?;
        work.input(carrier, &[(plane[0], Need::Input)]);
        let name = item::whole(sketch.container);
        self.picked(&mut work, plane, sketch, name, &item::WHOLE, plane_track)?;
        self.put(plane_track, &item::PLANE_TRACK, item::plane_track())?;

        self.size(&mut work, wide, "HoleDiameter", &drill.diameter)?;
        self.size(&mut work, tip, "TipAngle", &drill.tip)?;
        self.body_group(&mut work, through, Role::Through, through_wrapper)?;
        self.put(through_wrapper, &item::WRAPPER, item::wrapper())?;

        let [identity] = self.reserve();
        let beside = Beside {
            times: settings_times,
            companion: settings_companion,
        };
        self.put(
            settings,
            &item::SETTINGS,
            item::start(&work.shared, identity, beside),
        )?;
        let inputs = [place, carrier, wide[1], tip[1], through[0]];
        self.beside(settings, &inputs, beside)?;
        let number = self.number();
        self.put(
            identity,
            &item::IDENTITY,
            item::identity(&work.shared, number, None)?,
        )?;
        work.input(settings, &inputs.map(|id| (id, Need::Input)));

        self.put(made, &item::MADE, item::made(&[], 1)?)?;
        let beside = Beside { times, companion };
        let kind = ItemKind {
            row: &item::HOLE,
            family: "Hole",
            counter: "DcHoleFeatureMetaType",
            identities: 1,
        };
        self.finish_item(
            work,
            kind,
            &[body[0], settings],
            made,
            beside,
            |shared, own, refs, tail| {
                let parts = item::HoleParts {
                    track,
                    identity: own,
                    point: place,
                    carrier,
                    diameter: wide[1],
                    tip: tip[1],
                    settings,
                    through: through[0],
                    body: body[0],
                };
                item::hole(shared, parts, refs, tail, beside)
            },
        )
    }

    /// A point of a sketch or its plane as an input
    fn picked(
        &mut self,
        work: &mut Work,
        [place, times, companion, name]: [u64; 4],
        sketch: &Sketch,
        named: Draft,
        kind: &Kind,
        track: u64,
    ) -> Result<()> {
        let beside = Beside { times, companion };
        self.put(
            place,
            &item::PLACE,
            item::place(&work.shared, name, track, beside)?,
        )?;
        // the record stands in its own list as well
        self.beside(place, &[sketch.scope, place], beside)?;
        self.put(name, kind, named)?;
        work.input(place, &[(sketch.scope, Need::Geometry)]);
        Ok(())
    }

    /// Rounds edges of a body with one radius
    pub fn fillet(
        &mut self,
        target: BodyIndex,
        edges: &[Picked],
        radius: &Formula,
    ) -> Result<Made> {
        let [scope, set] = self.reserve();
        let mut work = self.work(scope, target);
        let ids = self.edge_ids(edges);
        let (weight, round) = (self.reserve(), self.reserve());
        let [times, companion, made] = self.reserve();
        let later = self.face_ids(edges);
        let group = ids.group[0];
        let faces = self.edge_group(&mut work, edges, &ids, &later)?;

        let smooth = Formula {
            name: None,
            equation: "1".to_owned(),
            value: 1.0,
            unit: Unit::Number,
        };
        self.size(&mut work, weight, "TangencyWeight", &smooth)?;
        self.size(&mut work, round, "Radius", radius)?;
        self.put(
            set,
            &item::FILLET_SET,
            item::fillet_set(group, round[1], weight[1]),
        )?;

        self.put(made, &item::MADE, item::made(&faces, 1)?)?;
        let beside = Beside { times, companion };
        let kind = ItemKind {
            row: &item::FILLET,
            family: "Fillet",
            counter: "DcFilletEdgeFeatureMetaType",
            identities: 1,
        };
        let inputs = [group, weight[1], round[1]];
        self.finish_item(
            work,
            kind,
            &inputs,
            made,
            beside,
            |shared, _, refs, tail| item::fillet(shared, [set, group], refs, tail, beside),
        )
    }

    /// Takes the corner along edges of a body away
    pub fn chamfer(&mut self, target: BodyIndex, edges: &[Picked], size: &Formula) -> Result<Made> {
        let [scope] = self.reserve();
        let mut work = self.work(scope, target);
        let ids = self.edge_ids(edges);
        let [set] = self.reserve();
        let owner = self.reserve();
        let [set_times, times, companion, made] = self.reserve();
        let later = self.face_ids(edges);
        let group = ids.group[0];
        let faces = self.edge_group(&mut work, edges, &ids, &later)?;
        self.size(&mut work, owner, "Distance", size)?;
        let draft = item::chamfer_set(&work.shared, group, owner[1], set_times);
        self.put(set, &item::CHAMFER_SET, draft)?;
        let draft = item::owner_time(set, self.clock);
        self.put(set_times, &item::TIMES, draft)?;
        work.set = Some(set);

        self.put(made, &item::MADE, item::made(&faces, 1)?)?;
        let beside = Beside { times, companion };
        let kind = ItemKind {
            row: &item::CHAMFER,
            family: "Chamfer",
            counter: "DcChamferFeatureMetaType",
            identities: 1,
        };
        let inputs = [group, owner[1]];
        self.finish_item(
            work,
            kind,
            &inputs,
            made,
            beside,
            |shared, _, refs, tail| item::chamfer(shared, [set, group], refs, tail, beside),
        )
    }

    fn edge_ids(&mut self, edges: &[Picked]) -> EdgeIds {
        EdgeIds {
            group: self.reserve(),
            members: edges.iter().map(|_| self.reserve()).collect(),
        }
    }

    fn face_ids(&mut self, edges: &[Picked]) -> FaceIds {
        let tracks = edges.iter().map(|_| self.segment.reserve()).collect();
        FaceIds {
            tracks,
            wrapper: self.segment.reserve(),
            rounds: edges.iter().map(|_| self.reserve()).collect(),
        }
    }

    /// Edges of one body in a group of their own. Gives the names of the faces that take their place
    fn edge_group(
        &mut self,
        work: &mut Work,
        edges: &[Picked],
        EdgeIds { group, members }: &EdgeIds,
        later: &FaceIds,
    ) -> Result<Vec<u64>> {
        ensure!(!edges.is_empty(), "the item needs an edge");
        let known: BTreeSet<_> = edges.iter().map(|e| &e.recipe.sides).collect();
        ensure!(known.len() == edges.len(), "an edge is there twice");
        let Body {
            node,
            made_by,
            identity,
            ..
        } = *self.body(work.target)?;
        let FaceIds {
            tracks,
            wrapper,
            rounds,
        } = later;
        let &[group, group_times, group_companion] = group;

        let ids: Vec<u64> = members.iter().map(|m| m[0]).collect();
        let beside = Beside {
            times: group_times,
            companion: group_companion,
        };
        self.put(
            group,
            &item::GROUP,
            item::group(&work.shared, &ids, Role::Treated, *wrapper, beside)?,
        )?;
        self.beside(group, &ids, beside)?;
        self.put(*wrapper, &item::WRAPPER, item::wrapper())?;
        let needs: Vec<_> = ids.iter().map(|&id| (id, Need::Input)).collect();
        work.input(group, &needs);

        for (((edge, &[member, times, companion, recipe]), &track), &[face, copy]) in
            edges.iter().zip(members).zip(tracks).zip(rounds)
        {
            ensure!(
                edge.recipe.made_by == identity,
                "an edge is of another item"
            );
            let beside = Beside { times, companion };
            let draft = item::edge(&work.shared, recipe, track, node, beside)?;
            self.put(member, &item::EDGE, draft)?;
            self.beside(member, &[made_by], beside)?;
            self.put(recipe, &item::RECIPE, item::edge_recipe(&edge.recipe)?)?;
            self.put(
                track,
                &item::EDGE_TRACK,
                item::edge_track(edge.from, edge.along),
            )?;
            self.put(face, &item::ROUND, item::pointer(copy))?;
            self.put(copy, &item::RECIPE, item::edge_recipe(&edge.recipe)?)?;
            // items in between that leave an edge alone are not named by it
            work.input(member, &[(made_by, Need::Input)]);
        }
        Ok(rounds.iter().map(|ids| ids[0]).collect())
    }

    fn finish_item(
        &mut self,
        mut work: Work,
        kind: ItemKind,
        inputs: &[u64],
        made: u64,
        beside: Beside,
        scope: impl FnOnce(&Shared, u64, &[u64], &Tail) -> Result<Draft>,
    ) -> Result<Made> {
        let id = work.shared.scope;
        let state = self.last.1 + 1;
        let ordinal = self.lists.context.1.count(kind.counter).try_into()?;
        let tail = Tail {
            state,
            before: self.last.1,
            family: kind.family,
            ordinal,
            made,
        };
        work.refs.sort_unstable();
        work.refs.extend(work.set);
        let identity = self.lists.identities.1.add(id, kind.identities)?[0];
        let draft = scope(&work.shared, identity, &work.refs, &tail)?;
        self.put(id, kind.row, draft)?;
        let mut stamped = vec![self.origin, id];
        stamped.extend(inputs);
        self.beside(id, &stamped, beside)?;

        let mut needs = vec![(self.origin, Need::Origin), (self.last.0, Need::Later)];
        needs.extend(inputs.iter().map(|&input| (input, Need::Input)));
        work.needs.insert(id, needs);
        self.lists.timeline.1.items().push(id);
        self.lists
            .owned
            .1
            .records()
            .extend(work.refs.iter().copied().chain([id]));
        let ordered = in_order(&work.refs, id, &work.needs)?;
        self.lists.ordered.1.records().extend(ordered);
        for (user, needs) in work.needs {
            self.lists.needs.1.add(user, needs)?;
        }
        self.last = (id, state);
        self.bodies
            .get_mut(work.target.0)
            .ok_or_eyre("no such body")?
            .changed_by
            .push(id);
        Ok(Made {
            scope: id,
            identity,
            state,
        })
    }

    /// Writes the lists back. All bodies have as many faces and edges together as `parts` says
    pub fn close(mut self, parts: usize) -> Result<Segment> {
        let Lists {
            timeline,
            owned,
            ordered,
            needs,
            identities,
            mut context,
        } = self.lists;
        context.1.set_last_state(self.last.1.into())?;
        timeline.1.put(&mut self.segment, timeline.0)?;
        owned.1.put(&mut self.segment, owned.0)?;
        ordered.1.put(&mut self.segment, ordered.0)?;
        needs.1.put(&mut self.segment, needs.0)?;
        identities.1.put(&mut self.segment, identities.0)?;
        context.1.put(&mut self.segment, context.0)?;
        let snapshots = self.segment.all_of(SNAPSHOT).into_iter().map(|r| r.id);
        for id in snapshots.collect::<Vec<_>>() {
            let body = &mut self.segment.get_mut(id)?.body;
            if let Some(parts) = renumbered(body, parts)? {
                *body = parts;
            }
        }
        names::fill(&mut self.segment)?;
        Ok(self.segment)
    }
}

/// Which curves each curve of a loop meets at its start and end
fn neighbors(sketch: &Sketch, around: &[u64]) -> Result<Vec<Neighbors>> {
    let ends = around.iter().map(|id| {
        let mut curves = sketch.curves.iter();
        let found = curves.find(|curve| curve.id == *id);
        let found = found.ok_or_eyre(format!("curve {id} is not in the sketch"))?;
        Ok((*id, found.form.ends()))
    });
    let ends = ends.collect::<Result<Vec<_>>>()?;
    if let [(_, None)] = ends[..] {
        return Ok(vec![Neighbors::default()]);
    }
    let of = |&(id, own): &(u64, Option<[u64; 2]>)| {
        let own = own.ok_or_eyre("a circle is no part of a loop")?;
        let [before, after] = own.map(|point| {
            let others = ends.iter().filter(|(other, _)| *other != id);
            let meets = others.filter(|(_, ends)| ends.is_some_and(|ends| ends.contains(&point)));
            meets.map(|(other, _)| *other).collect::<Vec<_>>()
        });
        ensure!(
            before.len() == 1 && after.len() == 1,
            "curve {id} is in no loop"
        );
        Ok(Neighbors { before, after })
    };
    ends.iter().map(of).collect()
}

/// What makes the items of a kind differ in the lists
#[derive(Clone, Copy)]
struct ItemKind {
    row: &'static Kind,
    family: &'static str,
    counter: &'static str,
    /// How many lasting numbers an item has
    identities: u64,
}

/// The records of an item so that each stands after those that it needs, and otherwise by number
fn in_order(refs: &[u64], scope: u64, needs: &BTreeMap<u64, Vec<(u64, Need)>>) -> Result<Vec<u64>> {
    let mut left: BTreeSet<u64> = refs.iter().copied().chain([scope]).collect();
    let mut order = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let is_ready = |id: &&u64| {
            let own = needs.get(*id).into_iter().flatten();
            own.clone().all(|need| !left.contains(&need.0))
        };
        let next = *left
            .iter()
            .find(is_ready)
            .ok_or_eyre("the inputs of an item go in a circle")?;
        left.remove(&next);
        order.push(next);
    }
    Ok(order)
}

/// The list of the numbers of the faces and edges of a body, for another count of them. The list of
/// a design without a body stays as it is
fn renumbered(body: &[u8], parts: usize) -> Result<Option<Vec<u8>>> {
    let mut r = Reader::new(body);
    r.take(14)?;
    if r.u32()? == 0 {
        return Ok(None);
    }
    r.take(4)?;
    let owner = r.reference()?.ok_or_eyre("the numbers have no body")?;
    r.take(1)?;
    let count = r.count(8)?;
    let numbers = (0..count).map(|_| r.u64()).collect::<Result<Vec<_>>>()?;
    ensure!(r.left() == 0, "bytes follow the numbers of the faces");
    let first = numbers.into_iter().min().ok_or_eyre("a body has no face")?;
    let end = first + u64::try_from(parts)?;
    let mut out = Writer::default();
    out.zeros(14).u64(end).reference(owner).u8(0).count(parts)?;
    for number in first..end {
        out.u64(number);
    }
    Ok(Some(out.0))
}
