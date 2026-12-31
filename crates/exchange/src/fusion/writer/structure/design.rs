//! Adds finished items to the timeline of a design
//!
//! The design has to start with extrusions and revolutions that each made a body. Each item then changes one of
//! those bodies, and may use another one up. It stands with its sizes, inputs and needs in every list of the file

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
use std::num::NonZeroU32;

use eyre::{OptionExt, Result, bail, ensure};

use super::bytes::{Reader, Writer};
use super::item::{
    self, Beside, BodyUse, Clock, Draft, EdgeRecipe, Joining, Kind, Neighbors, Role, Shared, Tail,
};
use super::names::{self, Collection};
use super::parameter::{Formula, Parameter, Unit};
use super::plane;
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
const SHOWN: &str = "CD57BC48-50EC-47DC-975A-FB6DEA72F4DA";
const SCENE: &str = "702b9cd2-537c-429e-8cc4-22beeeb98c37";

/// Where an extrusion says whether it starts away from its sketch, and the owner of how far
const IS_OFFSET: usize = 31;
const OFFSET: usize = 59;

/// Where the start of an extrusion names its times
const START_TIMES: usize = 66;

/// Where the owner of a size has its place among those of the item
const LOCAL: usize = 24;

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

impl Sketch {
    /// The record that holds its points and curves
    pub fn container(&self) -> u64 {
        self.container
    }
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

/// Where a cut or addition goes from the plane of its sketch
#[derive(Clone, Debug, PartialEq)]
pub struct Depth {
    /// How far from the sketch it starts, or nothing for one that starts on the sketch
    pub from: Option<Formula>,
    /// How far it goes from there along the normal, or against it for a number below 0
    pub along: Formula,
    /// The angle by which its walls lean outward on the way, or nothing for straight ones
    pub lean: Option<Formula>,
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

/// A line of a sketch that a region turns around
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    /// The lasting number of the line in its sketch
    pub line: u64,
    /// How far the sketch is above the ground, in cm
    pub level: f64,
}

/// A round wire that winds around an upright axis
#[derive(Clone, Debug, PartialEq)]
pub struct Wound {
    /// Where the axis is and where the wire starts beside it, as the rows of a matrix with lengths in
    /// cm in the frame of the plane that the wire starts on
    pub rows: [[f64; 4]; 3],
    /// How wide the turns are between the middles of the wire
    pub across: Formula,
    /// How thick the wire is
    pub wire: Formula,
    /// How many turns it has
    pub turns: Formula,
    /// How far its middle goes up
    pub height: Formula,
}

/// An upright circle around the axis of a pattern
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Around {
    /// The lasting number of the circle in its sketch
    pub circle: u64,
    /// Its middle in cm
    pub at: [f64; 3],
    /// Its radius in cm
    pub radius: f64,
}

/// How many items a pattern has with its seed, and how far apart
#[derive(Clone, Debug, PartialEq)]
pub struct Repeated {
    /// How many there are now
    pub count: NonZeroU32,
    /// How that number is computed
    pub equation: Formula,
    /// The angle over which they spread. A full turn has as many gaps as items
    pub turn: Formula,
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

/// A pattern that was added
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    /// The item itself
    pub made: Made,
    /// The lasting number of each copy, which the names of its faces have beside those of the seed
    pub copies: Vec<u64>,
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
    /// The items that it depends on beside the one that made it, in their order
    changed_by: Vec<u64>,
    /// The item that used it up
    used_by: Option<u64>,
}

/// What an item does with a body that it names
#[derive(Clone, Copy, Debug)]
enum Use {
    /// It cuts it
    Cut,
    /// It drills or moves it
    Changed,
    /// It drills through it
    Through,
    /// It joins the material of a tool with it in some way
    Combined {
        /// The tool
        with: BodyIndex,
    },
    /// It uses it up
    Tool,
}

/// The number of the path among the parts that a sweep makes
const PATH: u64 = 3;

/// The number of the wall among the parts that a coil makes, behind its two ends
const WIRE_WALL: u64 = 3;
/// What a coil calls the circle that its wall comes from
const WIRE_CURVE: u64 = 4;

/// How a combination names the item that made one of its bodies
const MADE_BODY_OF: Need = Need::Other(0x10);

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

/// A plane that a sketch lies on
struct Ground {
    /// The record of the plane
    entity: u64,
    /// The item that made it, or nothing for one through the origin
    made_by: Option<u64>,
    /// Its origin in cm and the directions of its axes
    at: [f64; 9],
}

/// The records of an item while they are collected
struct Work {
    /// The body that the item changes
    target: BodyIndex,
    shared: Shared,
    /// The first lasting number of the item
    identity: u64,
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

/// The points and curves of a sketch, by the scope that draws them
pub fn drawn_sketch(segment: &Segment, scope: &Record) -> Result<Sketch> {
    let containers = segment.all_of(CONTAINER).into_iter();
    let containers: Vec<_> = containers.filter(|c| scope.names(c.id)).collect();
    let [container] = containers.as_slice() else {
        bail!("sketch {} has {} containers", scope.id, containers.len());
    };
    let inside = |guid| {
        let all = segment.all_of(guid).into_iter();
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

/// The extrusion that made the body which a record names. The body stands there twice, which has to
/// agree
fn maker(segment: &Segment, identities: &Identities, body: &Record) -> Result<u64> {
    let mut r = Reader::new(&body.body);
    r.take(10 + 4)?;
    let identity = r.u64()?;
    r.take(4)?;
    let recipe = r.reference()?.ok_or_eyre("the body has no recipe")?;
    let mut r = Reader::new(&segment.get(recipe)?.body);
    r.take(10 + 4 * 4)?;
    let again = r.ascii()?;
    ensure!(
        again == identity.to_string(),
        "record {} names the bodies of {identity} and {again}",
        body.id
    );
    let made_by = identities.scope(identity);
    made_by.ok_or_eyre(format!("no item has the number {identity}"))
}

/// The extrusion that made the only body in a group of inputs
pub fn grouped_body(segment: &Segment, group: u64) -> Result<u64> {
    let group = segment.get(group)?;
    ensure!(
        segment.type_of(group).guid == item::GROUP.guid(),
        "record {} is no group",
        group.id
    );
    let identities: Identities = Table::of(segment)?.1;
    maker(
        segment,
        &identities,
        of_scope(segment, group, item::BODY.guid())?,
    )
}

/// The extrusion that made the body of an entry in the browser
pub fn entry_body(segment: &Segment, node: u64) -> Result<u64> {
    let node = segment.get(node)?;
    ensure!(
        segment.type_of(node).guid == NODE,
        "record {} is no entry of a body",
        node.id
    );
    let mut r = Reader::new(&node.body);
    r.take(10)?;
    r.utf16()?;
    r.take(2)?;
    r.reference()?.ok_or_eyre("the body has no record")?;
    r.reference()?.ok_or_eyre("no extrusion made the body")
}

/// The extrusions that made the bodies which an item names as its inputs
pub fn named_bodies(segment: &Segment, item: u64) -> Result<BTreeSet<u64>> {
    let scope = segment.get(item)?;
    if segment.type_of(scope).guid == item::PATTERN.guid() {
        let spread = Reader::at(&scope.body, 10).reference()?;
        let spread = segment.get(spread.ok_or_eyre("a pattern spreads nothing")?)?;
        let node = item::spread_names(spread)?.node;
        return Ok(BTreeSet::from([entry_body(segment, node)?]));
    }
    let identities: Identities = Table::of(segment)?.1;
    let bodies = segment.all_of(item::BODY.guid()).into_iter();
    let bodies = bodies.filter(|record| scope.names(record.id));
    bodies
        .map(|body| maker(segment, &identities, body))
        .collect()
}

impl Body {
    /// All items that it depends on
    fn lineage(&self) -> impl Iterator<Item = u64> {
        std::iter::once(self.made_by).chain(self.changed_by.iter().copied())
    }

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
            used_by: None,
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
    /// Takes a design of sketches with extrusions and revolutions that each made a body
    pub fn open(segment: Segment, parameters: BTreeSet<String>) -> Result<Self> {
        let mut timeline: Timeline = Table::of(&segment)?.1;
        let mut makers = Vec::new();
        for &id in timeline.items().iter() {
            let guid = &segment.type_of(segment.get(id)?).guid;
            if guid == item::CUT.guid() || guid == item::TURNED.guid() {
                makers.push(id);
            } else {
                ensure!(
                    guid == SKETCH || guid == plane::PLANE,
                    "item {id} is no sketch"
                );
            }
        }
        let taken = names::Taken::new(&segment, parameters)?;
        Self::with_bodies(segment, &makers, taken)
    }

    fn with_bodies(segment: Segment, makers: &[u64], taken: names::Taken) -> Result<Self> {
        let lists = Lists {
            timeline: Table::of(&segment)?,
            owned: Table::of(&segment)?,
            ordered: Table::of(&segment)?,
            needs: Table::of(&segment)?,
            identities: Table::of(&segment)?,
            context: Table::of(&segment)?,
        };
        let (Some(&first), Some(&last)) = (makers.first(), makers.last()) else {
            bail!("no step made a body");
        };
        let bodies = makers.iter().map(|&id| Body::made_by(&segment, &lists, id));
        let bodies = bodies.collect::<Result<Vec<_>>>()?;
        // the word of the timeline for a step that made a body, and the type of its start
        let form = |id| -> Result<(&str, &str)> {
            let is_turned = segment.type_of(segment.get(id)?).guid == item::TURNED.guid();
            Ok(if is_turned {
                ("Revolve", item::TURNED_START.guid())
            } else {
                ("Extrude", item::START.guid())
            })
        };
        let state = scope_state(segment.get(last)?, form(last)?.0)?;

        let start = of_scope(&segment, segment.get(first)?, form(first)?.1)?;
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
        for &id in makers {
            ensure!(time(id)? == clock.item, "the bodies have several times");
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
        drawn_sketch(&self.segment, scope)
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

    fn shared(&self, scope: u64) -> Shared {
        Shared {
            scope,
            owned: self.lists.owned.0,
            clock: self.clock,
            asset: self.asset.clone(),
            context: self.context.clone(),
        }
    }

    fn work(&mut self, scope: u64, target: BodyIndex, kind: ItemKind) -> Result<Work> {
        Ok(Work {
            target,
            shared: self.shared(scope),
            identity: self.lists.identities.1.add(scope, kind.identities)?[0],
            refs: Vec::new(),
            set: None,
            needs: BTreeMap::new(),
        })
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

    /// How many sizes an item has so far
    fn local(&self, work: &Work) -> Result<u32> {
        let is_owner = |id| {
            let record = self.segment.get(id);
            record.is_ok_and(|record| {
                let guid = self.segment.type_of(record).guid.as_str();
                guid == item::OWNER.guid() || guid == item::COUNT_OWNER.guid()
            })
        };
        let owners = work.refs.iter().filter(|&&id| is_owner(id));
        Ok(owners.count().try_into()?)
    }

    /// A size with its owner, as the next of the item
    fn size(&mut self, work: &mut Work, ids: [u64; 3], role: &str, size: &Formula) -> Result<()> {
        let local = self.local(work)?;
        self.owned_size(&work.shared, local, ids, role, size)?;
        work.input(ids[1], &[]);
        Ok(())
    }

    /// A count with its owner, as the next size of the item
    fn count(
        &mut self,
        work: &mut Work,
        [parameter, owner, time]: [u64; 3],
        role: &str,
        repeated: &Repeated,
    ) -> Result<()> {
        let local = self.local(work)?;
        let ordinal = self.parameter(parameter, owner, role, &repeated.equation)?;
        let (shared, count) = (&work.shared, repeated.count.get());
        let record = item::count_owner(shared, local, ordinal, count, parameter, time);
        self.put(owner, &item::COUNT_OWNER, record)?;
        self.put(time, &item::TIMES, item::owner_time(owner, self.clock))?;
        work.input(owner, &[]);
        Ok(())
    }

    fn owned_size(
        &mut self,
        shared: &Shared,
        local: u32,
        [parameter, owner, time]: [u64; 3],
        role: &str,
        size: &Formula,
    ) -> Result<()> {
        let ordinal = self.parameter(parameter, owner, role, size)?;
        let record = item::owner(shared, local, ordinal, size.value, parameter, time);
        self.put(owner, &item::OWNER, record)?;
        self.put(time, &item::TIMES, item::owner_time(owner, self.clock))
    }

    /// Adds the parameter of an owner behind all others, and says which place it has
    fn parameter(&mut self, parameter: u64, owner: u64, role: &str, size: &Formula) -> Result<u32> {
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
        Ok(ordinal)
    }

    /// Starts the extrusion that made a body away from its sketch. This has to come before all items
    pub fn raise(&mut self, index: BodyIndex, from: &Formula) -> Result<()> {
        let scope = self.body(index)?.made_by;
        let ids = self.reserve();
        let [_, offset, _] = ids;
        self.owned_size(&self.shared(scope), 0, ids, "ProfileOffset", from)?;

        let record = self.segment.get(scope)?;
        ensure!(
            record.body.get(IS_OFFSET) == Some(&0),
            "extrusion {scope} starts away from its sketch already"
        );
        let mut r = Reader::at(&record.body, OFFSET);
        ensure!(
            r.reference()?.is_none() && r.reference()?.is_none(),
            "extrusion {scope} has an offset already"
        );
        let mut next = || r.reference()?.ok_or_eyre("an extrusion lacks a size");
        let (along, start) = (next()?, next()?);
        r.take(1)?;
        let taper = r.reference()?.ok_or_eyre("an extrusion lacks a size")?;

        let mut body = record.body.clone();
        let mut wanted = Writer::default();
        wanted.utf16("00000000-0000-0000-0000-000000000000")?;
        let mut places = body.windows(wanted.0.len());
        let list = places.position(|w| w == wanted.0);
        let list = list.ok_or_eyre("the scope has no list")? + wanted.0.len() + 3;
        let mut r = Reader::at(&body, list);
        let refs = (0..r.count(11)?).map(|_| r.reference()?.ok_or_eyre("a list has a gap"));
        let mut refs = refs.collect::<Result<Vec<_>>>()?;
        let end = r.position();
        refs.push(offset);
        refs.sort_unstable();
        let mut listed = Writer::default();
        listed.count(refs.len())?;
        for id in refs {
            listed.reference(id);
        }
        body.splice(list..end, listed.0);
        let mut owner = Writer::default();
        owner.reference(offset);
        body.splice(OFFSET..=OFFSET, owner.0);
        body[IS_OFFSET] = 1;
        self.segment.get_mut(scope)?.replace(body)?;

        for (id, local) in [(along, 0_u32), (taper, 1)] {
            let body = &mut self.segment.get_mut(id)?.body;
            let place = body.get_mut(LOCAL..LOCAL + 4);
            let place = place.ok_or_eyre("the owner of a size is too short")?;
            ensure!(
                *place == local.to_le_bytes(),
                "the sizes of an extrusion have another order"
            );
            place.copy_from_slice(&(local + 1).to_le_bytes());
        }

        self.also_from(start, offset)?;
        self.lists.needs.1.extend(start, (offset, Need::Input))?;
        for (records, before) in [
            (self.lists.owned.1.records(), scope),
            (self.lists.ordered.1.records(), start),
        ] {
            let place = records.iter().position(|&id| id == before);
            let place = place.ok_or_eyre("a list lacks a record of an extrusion")?;
            records.insert(place, offset);
        }
        Ok(())
    }

    /// Lists one more input in the times of the start of an extrusion
    fn also_from(&mut self, start: u64, input: u64) -> Result<()> {
        let times = Reader::at(&self.segment.get(start)?.body, START_TIMES).reference()?;
        let times = times.ok_or_eyre("the start of an extrusion has no times")?;
        let record = self.segment.get(times)?;
        let mut r = Reader::at(&record.body, 10 + 4 + 2);
        let count = r.count(19)?;
        let of = (0..=count).map(|_| {
            let id = r.reference()?.ok_or_eyre("a time is of nothing")?;
            Ok((id, r.u64()?))
        });
        let mut of = of.collect::<Result<Vec<_>>>()?;
        let own = of.pop().ok_or_eyre("the times are empty")?;
        ensure!(
            item::times(&of, own)?.values.0 == record.body,
            "the times of the start of an extrusion have another form"
        );
        of.push((input, self.clock.item));
        of.sort_unstable();
        let body = item::times(&of, own)?.values.0;
        self.segment.get_mut(times)?.replace(body)
    }

    /// A body as the input of an item, in a group of its own
    fn body_group(
        &mut self,
        work: &mut Work,
        index: BodyIndex,
        ids: [u64; 7],
        as_what: Use,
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
            mut changed_by,
            ..
        } = self.body(index)?.clone();
        let itself = match as_what {
            Use::Cut | Use::Changed | Use::Combined { .. } => None,
            Use::Through | Use::Tool => {
                let [itself, pointer, whole] = self.reserve();
                let number = self.number();
                let draft = item::identity(&work.shared, number, Some(pointer))?;
                self.put(itself, &item::IDENTITY, draft)?;
                self.put(pointer, &item::POINTER, item::pointer(whole))?;
                self.put(whole, &item::WHOLE, item::whole(record))?;
                Some(itself)
            }
        };
        let (role, why) = match as_what {
            Use::Cut => (Role::Treated, Need::Input),
            Use::Changed => (Role::Drilled, Need::Input),
            Use::Through => (Role::Through, Need::Geometry),
            Use::Combined { .. } => (Role::Drilled, MADE_BODY_OF),
            Use::Tool => (Role::Through, MADE_BODY_OF),
        };
        if let Use::Combined { with } = as_what {
            changed_by.extend(self.body(with)?.lineage());
        }
        let used = match (as_what, itself) {
            (Use::Through, Some(itself)) => BodyUse::Through { itself },
            (Use::Tool, Some(itself)) => BodyUse::Tool { itself },
            _ => BodyUse::Changed,
        };
        let operation = matches!(as_what, Use::Tool).then_some(work.identity);
        let beside = Beside { times, companion };
        let draft = item::group(&work.shared, &[member], role, operation, wrapper, beside)?;
        self.put(group, &item::GROUP, draft)?;
        self.beside(group, &[member], beside)?;
        self.put(wrapper, &item::WRAPPER, item::wrapper())?;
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

    /// Moves a body by a matrix of rows with lengths in cm
    pub fn motion(&mut self, target: BodyIndex, rows: [[f64; 4]; 3]) -> Result<Made> {
        let kind = ItemKind {
            row: &item::MOVE,
            family: "Move",
            counter: "DcMoveFeatureMetaType",
            identities: 1,
        };
        let [scope] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
        let body: [u64; 7] = self.reserve();
        let [transform, transform_times, transform_companion] = self.reserve();
        let [times, companion, made, body_wrapper] = self.reserve();
        self.body_group(&mut work, target, body, Use::Changed, body_wrapper)?;
        let beside = Beside {
            times: transform_times,
            companion: transform_companion,
        };
        let draft = item::transform(&work.shared, rows, beside);
        self.put(transform, &item::TRANSFORM, draft)?;
        let draft = item::owner_time(transform, self.clock);
        self.put(transform_times, &item::TIMES, draft)?;
        self.put(transform_companion, &item::COMPANION, item::companion())?;
        work.input(transform, &[]);
        self.put(made, &item::MADE, item::made(&[], 1)?)?;
        let beside = Beside { times, companion };
        self.finish_item(
            work,
            kind,
            &[body[0], transform],
            made,
            beside,
            |shared, _, refs, tail| item::motion(shared, transform, body[0], refs, tail, beside),
        )
    }

    /// Uses a body up on another one
    pub fn combine(
        &mut self,
        target: BodyIndex,
        tool: BodyIndex,
        joining: Joining,
    ) -> Result<Made> {
        ensure!(target != tool, "a body cannot be its own tool");
        let kind = ItemKind {
            row: &item::COMBINE,
            family: "Combine",
            counter: "DcCombineFeatureMetaType",
            identities: 1,
        };
        let [scope] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
        let (used, kept): ([u64; 7], [u64; 7]) = (self.reserve(), self.reserve());
        let [times, companion, made, operation] = self.reserve();
        let [used_wrapper, kept_wrapper] = self.reserve();
        self.body_group(&mut work, tool, used, Use::Tool, used_wrapper)?;
        let combined = Use::Combined { with: tool };
        self.body_group(&mut work, target, kept, combined, kept_wrapper)?;
        self.put(operation, &item::OPERATION, item::operation(scope))?;
        self.put(made, &item::MADE, item::made(&[], 1)?)?;
        let beside = Beside { times, companion };
        let node = self.body(tool)?.node;
        let done = self.finish_item(
            work,
            kind,
            &[used[0], kept[0]],
            made,
            beside,
            |shared, identity, refs, tail| {
                let parts = item::CombineParts {
                    joining,
                    operation,
                    identity,
                    tool: used[0],
                    used: node,
                    body: kept[0],
                };
                item::combine(shared, parts, refs, tail, beside)
            },
        )?;
        let lineage: Vec<u64> = self.body(tool)?.lineage().collect();
        self.bodies[target.0].changed_by.extend(lineage);
        self.bodies[tool.0].used_by = Some(scope);
        self.hide(tool)?;
        Ok(done)
    }

    /// Takes a body that was used up out of everything that is drawn. The tables of the design keep
    /// it
    fn hide(&mut self, index: BodyIndex) -> Result<()> {
        let Body { node, record, .. } = *self.body(index)?;
        let entry = &mut self.segment.get_mut(node)?.body;
        let mut r = Reader::at(entry, 10);
        r.utf16()?;
        let place = r.position();
        ensure!(entry.get(place) == Some(&0), "the body is hidden already");
        entry[place] = 1;

        // whether the body is a part of the design stands before the numbers of its middle, which
        // are not known
        let mut unknown = Writer::default();
        for _ in 0..4 {
            unknown.f64(-1.0);
        }
        let shown = &mut self.segment.get_mut(record)?.body;
        let mut places = shown.windows(unknown.0.len()).enumerate();
        let mut found = places.by_ref().filter(|(_, w)| *w == unknown.0);
        let (Some((place @ 1.., _)), None) = (found.next(), found.next()) else {
            bail!("record {record} of a body has another form");
        };
        ensure!(shown[place - 1] == 1, "the body is no part of the design");
        shown[place - 1] = 0;

        let lists = self.segment.all_of(SHOWN).into_iter();
        let lists: Vec<u64> = lists.filter(|l| l.names(record)).map(|l| l.id).collect();
        ensure!(!lists.is_empty(), "no list shows the body");
        for id in lists {
            let list = without(&self.segment.get(id)?.body, record)?;
            self.segment.get_mut(id)?.replace(list)?;
        }
        Ok(())
    }

    /// Notes the box around a body that is drawn, from its lowest to its highest corner in cm
    pub fn fit(&mut self, index: BodyIndex, [low, high]: [[f64; 3]; 2]) -> Result<()> {
        let shown = self.segment.get(self.body(index)?.record)?;
        let scenes = self.segment.all_of(SCENE).into_iter();
        let scenes: Vec<_> = scenes.filter(|scene| shown.names(scene.id)).collect();
        let [scene] = scenes[..] else {
            bail!("a body has {} scenes", scenes.len());
        };
        let named = |at| {
            let id = Reader::at(&scene.body, at).reference()?;
            id.ok_or_eyre("a scene lacks a part")
        };
        let places = [(scene.id, 73), (named(22)?, 35), (named(37)?, 84)];
        let mut room = Writer::default();
        for value in high.into_iter().chain(low) {
            room.f64(value);
        }
        for (id, at) in places {
            let place = self.segment.get_mut(id)?.body.get_mut(at..at + 48);
            let place = place.ok_or_eyre("the box of a body is missing")?;
            place.copy_from_slice(&room.0);
        }
        Ok(())
    }

    /// Extrudes the region inside a loop of curves of a sketch, and uses that on a body. Each wall is
    /// named after its curve, so that the first curve makes the wall `3`
    pub fn raised(
        &mut self,
        target: BodyIndex,
        sketch: &Sketch,
        around: &[u64],
        depth: &Depth,
        op: Joining,
    ) -> Result<Made> {
        let walls = neighbors(sketch, around)?;
        let kind = ItemKind {
            row: &item::CUT,
            family: "Extrude",
            counter: "DcExtrudeFeatureMetaType",
            identities: 2,
        };
        let [scope] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
        let body: [u64; 7] = self.reserve();
        let profile: [u64; 7] = self.reserve();
        let offset = depth.from.as_ref().map(|from| (from, self.reserve()));
        let (along, taper) = (self.reserve(), self.reserve());
        let [start, start_times, start_companion] = self.reserve();
        let [times, companion, made] = self.reserve();
        let [body_wrapper, wrapper, region_identity] = self.reserve();
        let wall_ids: Vec<[u64; 2]> = walls.iter().map(|_| self.reserve()).collect();
        let [start_identity] = self.reserve();

        self.body_group(&mut work, target, body, Use::Cut, body_wrapper)?;

        let profile = self.profile(
            &mut work,
            sketch,
            around,
            profile,
            [wrapper, region_identity],
        )?;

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
        let lean = depth.lean.as_ref().unwrap_or(&straight);
        self.size(&mut work, taper, "TaperAngle", lean)?;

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

        let walls = wall_ids.into_iter().zip(around.iter().copied().zip(&walls));
        self.walls(made, walls)?;

        let parts = item::RaisedParts {
            op,
            offset,
            depth: along[1],
            taper: taper[1],
            start,
            profile,
            body: body[0],
        };
        let beside = Beside { times, companion };
        self.finish_item(
            work,
            kind,
            &[body[0], start],
            made,
            beside,
            |shared, _, refs, tail| item::upright(shared, parts, refs, tail, beside),
        )
    }

    /// The region inside a loop of curves as the input of an item, in a group of its own
    fn profile(
        &mut self,
        work: &mut Work,
        sketch: &Sketch,
        around: &[u64],
        [
            group,
            times,
            companion,
            region,
            region_times,
            region_companion,
            curves,
        ]: [u64; 7],
        [wrapper, identity]: [u64; 2],
    ) -> Result<u64> {
        self.group(
            work,
            [group, times, companion, wrapper],
            Role::Drawn,
            region,
        )?;
        let beside = Beside {
            times: region_times,
            companion: region_companion,
        };
        let draft = item::region(&work.shared, curves, sketch.container, identity, beside)?;
        self.put(region, &item::REGION, draft)?;
        self.beside(region, &[sketch.scope], beside)?;
        self.put(curves, &item::CURVES, item::curves(region, around)?)?;
        let number = self.number();
        self.put(
            identity,
            &item::IDENTITY,
            item::identity(&work.shared, number, None)?,
        )?;
        work.input(region, &[(sketch.scope, Need::Geometry)]);
        Ok(group)
    }

    /// A group with one input
    fn group(
        &mut self,
        work: &mut Work,
        [group, times, companion, wrapper]: [u64; 4],
        role: Role,
        member: u64,
    ) -> Result<()> {
        let beside = Beside { times, companion };
        let draft = item::group(&work.shared, &[member], role, None, wrapper, beside)?;
        self.put(group, &item::GROUP, draft)?;
        self.beside(group, &[member], beside)?;
        self.put(wrapper, &item::WRAPPER, item::wrapper())?;
        work.input(group, &[(member, Need::Input)]);
        Ok(())
    }

    /// The table of the walls that an item made from curves
    fn walls<'w>(
        &mut self,
        made: u64,
        walls: impl Iterator<Item = ([u64; 2], (u64, &'w Neighbors))>,
    ) -> Result<()> {
        let mut faces = Vec::new();
        for ([wall, wall_curve], (curve, beside)) in walls {
            self.put(wall, &item::WALL, item::wall_of(wall_curve))?;
            let draft = item::wall_curve(curve, beside)?;
            self.put(wall_curve, &item::WALL_CURVE, draft)?;
            faces.push(wall);
        }
        self.put(made, &item::MADE, item::made(&faces, 3)?)
    }

    /// Turns the region inside a loop of curves of a sketch all the way around one of them, and uses
    /// that on a body. Each wall is named after its curve, so that the first curve beside the axis
    /// makes the wall `3`
    pub fn turned(
        &mut self,
        target: BodyIndex,
        sketch: &Sketch,
        around: &[u64],
        axis: Axis,
        op: Joining,
    ) -> Result<Made> {
        let line = sketch.curves.iter().find(|curve| curve.id == axis.line);
        let Some(Form::Line(ends)) = line.map(|curve| curve.form) else {
            bail!("a region turns around a line of its sketch");
        };
        let beside = neighbors(sketch, around)?;
        let walls = around.iter().copied().zip(&beside);
        let walls: Vec<_> = walls.filter(|(curve, _)| *curve != axis.line).collect();
        let kind = ItemKind {
            row: &item::TURNED,
            family: "Revolve",
            counter: "DcRevolveFeatureMetaType",
            identities: 2,
        };
        let [scope] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
        let body: [u64; 7] = self.reserve();
        let profile: [u64; 7] = self.reserve();
        let [group, group_times, group_companion] = self.reserve();
        let picked: [u64; 4] = self.reserve();
        let angle = self.reserve();
        let [start, start_times, start_companion] = self.reserve();
        let [times, companion, made] = self.reserve();
        let wall_ids: Vec<[u64; 2]> = walls.iter().map(|_| self.reserve()).collect();
        let [body_wrapper, wrapper, axis_wrapper] = self.reserve();
        let [start_identity, region_identity] = self.reserve();
        let [track, curve, curve_name] = self.reserve();
        let points: [[u64; 2]; 2] = [self.reserve(), self.reserve()];

        self.body_group(&mut work, target, body, Use::Cut, body_wrapper)?;
        let profile = self.profile(
            &mut work,
            sketch,
            around,
            profile,
            [wrapper, region_identity],
        )?;

        let ids = [group, group_times, group_companion, axis_wrapper];
        self.group(&mut work, ids, Role::Axis, picked[0])?;
        let name = || item::sketch_curve(sketch.container, axis.line);
        let kind_of_name = &item::SKETCH_CURVE;
        self.picked(&mut work, picked, sketch, name(), kind_of_name, track)?;
        self.put(curve, &item::POINTER, item::pointer(curve_name))?;
        self.put(curve_name, &item::SKETCH_CURVE, name())?;
        for ([pointer, name], end) in points.into_iter().zip(ends) {
            self.put(pointer, &item::POINTER, item::pointer(name))?;
            let draft = item::sketch_point(sketch.container, end.tag);
            self.put(name, &item::SKETCH_POINT, draft)?;
        }
        let [from, to] = ends.map(|end| [end.at[0], end.at[1], axis.level]);
        let along = std::array::from_fn(|i| to[i] - from[i]);
        let names = item::LineNames {
            curve,
            ends: points.map(|ids| ids[0]),
        };
        let draft = item::line_track(from, along, names);
        self.put(track, &item::EDGE_TRACK, draft)?;

        let whole = Formula {
            name: None,
            equation: "360.0 deg".to_owned(),
            value: TAU,
            unit: Unit::Angle,
        };
        self.size(&mut work, angle, "AlongAngle", &whole)?;

        let inputs = [profile, group, angle[1]];
        let beside = Beside {
            times: start_times,
            companion: start_companion,
        };
        let draft = item::start(&work.shared, start_identity, beside);
        self.put(start, &item::TURNED_START, draft)?;
        self.beside(start, &inputs, beside)?;
        let number = self.number();
        self.put(
            start_identity,
            &item::IDENTITY,
            item::identity(&work.shared, number, None)?,
        )?;
        work.input(start, &inputs.map(|id| (id, Need::Input)));
        self.walls(made, wall_ids.into_iter().zip(walls))?;

        let parts = item::TurnedParts {
            op,
            angle: angle[1],
            axis: group,
            start,
            profile,
            body: body[0],
        };
        let beside = Beside { times, companion };
        self.finish_item(
            work,
            kind,
            &[body[0], start],
            made,
            beside,
            |shared, _, refs, tail| item::turned(shared, parts, refs, tail, beside),
        )
    }

    /// Sweeps the region inside a loop of curves of a sketch along an edge of a body while it turns, and
    /// joins it with the body. The path has the number 3, so that the first curve makes the wall `4`
    pub fn swept(
        &mut self,
        target: BodyIndex,
        sketch: &Sketch,
        around: &[u64],
        path: &Picked,
        twist: &Formula,
    ) -> Result<Made> {
        let kind = ItemKind {
            row: &item::SWEPT,
            family: "Sweep",
            counter: "DcSweepFeatureMetaType",
            identities: 2,
        };
        let [scope] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
        let body: [u64; 7] = self.reserve();
        let profile: [u64; 7] = self.reserve();
        let [group, group_times, group_companion] = self.reserve();
        // the reference leaves three numbers free after the edge, and readers find its end by them
        let [edge, times, companion, recipe, ..]: [u64; 7] = self.reserve();
        let edge = [edge, times, companion, recipe];
        let sizes: [[u64; 3]; 6] = std::array::from_fn(|_| self.reserve());
        let [start, start_times, start_companion] = self.reserve();
        let [times, companion, made] = self.reserve();
        let [body_wrapper, wrapper, path_wrapper] = self.reserve();
        let [region_identity, start_identity] = self.reserve();
        let picked: [u64; 3] = self.reserve();
        let walls: Vec<[u64; 5]> = around.iter().map(|_| self.reserve()).collect();

        self.body_group(&mut work, target, body, Use::Cut, body_wrapper)?;
        let profile = self.profile(
            &mut work,
            sketch,
            around,
            profile,
            [wrapper, region_identity],
        )?;
        let ids = [group, group_times, group_companion, path_wrapper];
        self.group(&mut work, ids, Role::Through, edge[0])?;
        self.path(&mut work, path, edge, picked)?;

        let share = |value: f64| Formula {
            name: None,
            equation: format!("{value}"),
            value,
            unit: Unit::Number,
        };
        let straight = Formula {
            name: None,
            equation: "0.0 deg".to_owned(),
            value: 0.0,
            unit: Unit::Angle,
        };
        // the whole way along the path, and as much of a rail as a sweep without one states
        for (ids, (role, size)) in sizes.into_iter().zip([
            ("AlongDistance", share(1.0)),
            ("AgainstDistance", share(0.0)),
            ("AlongRailDistance", share(1.0)),
            ("AgainstRailDistance", share(1.0)),
            ("TwistAngle", twist.clone()),
            ("TaperAngle", straight),
        ]) {
            self.size(&mut work, ids, role, &size)?;
        }
        let owners = sizes.map(|ids| ids[1]);

        let mut inputs = vec![profile, group];
        inputs.extend(owners);
        let beside = Beside {
            times: start_times,
            companion: start_companion,
        };
        let draft = item::swept_start(&work.shared, start_identity, beside);
        self.put(start, &item::SWEPT_START, draft)?;
        self.beside(start, &inputs, beside)?;
        let number = self.number();
        self.put(
            start_identity,
            &item::IDENTITY,
            item::identity(&work.shared, number, None)?,
        )?;
        let needs: Vec<_> = inputs.iter().map(|&id| (id, Need::Input)).collect();
        work.input(start, &needs);

        let mut faces = vec![picked[1]];
        for ([wall, of_path, path_curve, of_curve, curve], &id) in walls.into_iter().zip(around) {
            self.put(wall, &item::SWEPT_WALL, item::swept_wall(of_path, of_curve))?;
            for (own, named, by) in [(of_path, path_curve, PATH), (of_curve, curve, id)] {
                self.put(own, &item::WALL, item::wall_of(named))?;
                let draft = item::wall_curve(by, &Neighbors::default())?;
                self.put(named, &item::WALL_CURVE, draft)?;
            }
            faces.push(wall);
        }
        self.put(made, &item::MADE, item::made(&faces, PATH)?)?;

        let [along, against, along_rail, against_rail, twist, taper] = owners;
        let parts = item::SweptParts {
            op: Joining::Join,
            sizes: item::SweptSizes {
                along,
                against,
                along_rail,
                against_rail,
                twist,
                taper,
            },
            path: group,
            start,
            profile,
            body: body[0],
        };
        let beside = Beside { times, companion };
        self.finish_item(
            work,
            kind,
            &[body[0], start],
            made,
            beside,
            |shared, _, refs, tail| item::swept(shared, parts, refs, tail, beside),
        )
    }

    /// Keeps what a body has in common with a round wire that winds around an upright axis. The wire
    /// starts on the plane of a sketch, and has its ends at the numbers `1` and `2` and its wall at `3`
    pub fn coil(&mut self, target: BodyIndex, sketch: &Sketch, coil: &Wound) -> Result<Made> {
        let kind = ItemKind {
            row: &item::COIL,
            family: "CoilPrimitive",
            counter: "DcCoilPrimitiveMetaType",
            identities: 1,
        };
        let [scope] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
        let body: [u64; 7] = self.reserve();
        let place: [u64; 4] = self.reserve();
        let [frame, frame_times, frame_companion] = self.reserve();
        let sizes: [[u64; 3]; 5] = std::array::from_fn(|_| self.reserve());
        let [start, start_times, start_companion] = self.reserve();
        let [times, companion, made] = self.reserve();
        let [body_wrapper, track, pointer, whole, frame_wrapper] = self.reserve();
        let [wall, curve, identity] = self.reserve();

        self.body_group(&mut work, target, body, Use::Changed, body_wrapper)?;
        let ground = self.ground(sketch)?;
        self.on_plane(&mut work, &ground, place, [track, pointer, whole])?;
        let beside = Beside {
            times: frame_times,
            companion: frame_companion,
        };
        let level = ground.at[2];
        let draft = item::frame(&work.shared, level, place[0], frame_wrapper, beside);
        self.put(frame, &item::FRAME, draft)?;
        self.beside(frame, &[place[0]], beside)?;
        self.put(frame_wrapper, &item::WRAPPER, item::wrapper())?;
        work.input(frame, &[(place[0], Need::Input)]);

        let straight = Formula {
            name: None,
            equation: "0.0 deg".to_owned(),
            value: 0.0,
            unit: Unit::Angle,
        };
        for (ids, (role, size)) in sizes.into_iter().zip([
            ("Diameter", &coil.across),
            ("SectionSize", &coil.wire),
            ("TaperAngle", &straight),
            ("Revolutions", &coil.turns),
            ("Height", &coil.height),
        ]) {
            self.size(&mut work, ids, role, size)?;
        }
        let owners = sizes.map(|ids| ids[1]);

        let mut inputs = vec![frame];
        inputs.extend(owners);
        let beside = Beside {
            times: start_times,
            companion: start_companion,
        };
        let draft = item::start(&work.shared, identity, beside);
        self.put(start, &item::COIL_START, draft)?;
        self.beside(start, &inputs, beside)?;
        let number = self.number();
        self.put(
            identity,
            &item::IDENTITY,
            item::identity(&work.shared, number, None)?,
        )?;
        let needs: Vec<_> = inputs.iter().map(|&id| (id, Need::Input)).collect();
        work.input(start, &needs);

        self.put(wall, &item::WALL, item::wall_of(curve))?;
        let draft = item::wall_curve(WIRE_CURVE, &Neighbors::default())?;
        self.put(curve, &item::WALL_CURVE, draft)?;
        self.put(made, &item::MADE, item::made(&[wall], WIRE_WALL)?)?;

        let [across, wire, taper, turns, height] = owners;
        let parts = item::CoilParts {
            op: Joining::Intersect,
            across,
            wire,
            taper,
            turns,
            height,
            start,
            frame,
            body: body[0],
        };
        let beside = Beside { times, companion };
        self.finish_item(
            work,
            kind,
            &[body[0], start],
            made,
            beside,
            |shared, _, refs, tail| item::coil(shared, parts, coil.rows, refs, tail, beside),
        )
    }

    /// The plane that a sketch lies on
    fn ground(&self, sketch: &Sketch) -> Result<Ground> {
        let scope = self.segment.get(sketch.scope)?;
        let place = of_scope(&self.segment, scope, item::PLACE.guid())?;
        let track = of_scope(&self.segment, place, item::PLANE_TRACK.guid())?;
        let name = Reader::at(&place.body, 10).reference()?;
        let name = self.segment.get(name.ok_or_eyre("a plane has no name")?)?;
        let needs = self.lists.needs.1.of_record(place.id);
        let mut makers = needs.iter().filter(|need| need.1 == Need::Geometry);
        Ok(Ground {
            entity: Reader::at(&name.body, 10).u64()?,
            made_by: makers.next().map(|need| need.0),
            at: item::plane_place(track)?,
        })
    }

    /// A plane as an input, on the origin or from an item
    fn on_plane(
        &mut self,
        work: &mut Work,
        ground: &Ground,
        [place, times, companion, name]: [u64; 4],
        [track, pointer, whole]: [u64; 3],
    ) -> Result<()> {
        let beside = Beside { times, companion };
        let draft = item::place(&work.shared, name, track, beside)?;
        self.put(place, &item::PLACE, draft)?;
        // the record stands in its own list as well
        let mut inputs = vec![place];
        inputs.extend(ground.made_by);
        self.beside(place, &inputs, beside)?;
        self.put(name, &item::WHOLE, item::whole(ground.entity))?;
        self.put(
            track,
            &item::PLANE_TRACK,
            item::placed_plane(ground.at, pointer),
        )?;
        self.put(pointer, &item::POINTER, item::pointer(whole))?;
        self.put(whole, &item::WHOLE, item::whole(ground.entity))?;
        let needs: Vec<_> = ground
            .made_by
            .map(|id| (id, Need::Geometry))
            .into_iter()
            .collect();
        work.input(place, &needs);
        Ok(())
    }

    /// An edge of the body of an item as the path that it follows
    fn path(
        &mut self,
        work: &mut Work,
        path: &Picked,
        [edge, times, companion, recipe]: [u64; 4],
        [track, named, copy]: [u64; 3],
    ) -> Result<()> {
        let Body {
            node,
            made_by,
            identity,
            ..
        } = *self.body(work.target)?;
        ensure!(
            path.recipe.made_by() == identity,
            "a path is of another item"
        );
        let beside = Beside { times, companion };
        let draft = item::edge(&work.shared, Role::Through, recipe, track, node, beside)?;
        self.put(edge, &item::EDGE, draft)?;
        self.beside(edge, &[made_by], beside)?;
        self.put(recipe, &item::RECIPE, item::edge_recipe(&path.recipe)?)?;
        let number = self.number();
        let draft = item::identity(&work.shared, number, Some(named))?;
        self.put(track, &item::IDENTITY, draft)?;
        self.put(named, &item::ROUND, item::pointer(copy))?;
        self.put(copy, &item::RECIPE, item::edge_recipe(&path.recipe)?)?;
        work.input(edge, &[(made_by, Need::Input)]);
        Ok(())
    }

    /// Repeats an item around the middle of a circle of a sketch
    pub fn around(
        &mut self,
        target: BodyIndex,
        seed: Made,
        sketch: &Sketch,
        around: Around,
        repeated: &Repeated,
    ) -> Result<Pattern> {
        let kind = ItemKind {
            row: &item::PATTERN,
            family: "C-Pattern",
            counter: "DcCircularPatternMetaType",
            identities: 1,
        };
        let node = self.body(target)?.node;
        let [scope, times, companion, made] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
        let [inputs, inputs_times, inputs_companion, spread] = self.reserve();
        let [group, group_times, group_companion] = self.reserve();
        let [place, place_times, place_companion, place_name] = self.reserve();
        let (count, turn) = (self.reserve(), self.reserve());
        let [axis, axis_times, axis_companion] = self.reserve();
        let picked: [u64; 4] = self.reserve();
        let [own] = self.reserve();
        let copies = (1..repeated.count.get()).map(|_| {
            let record = self.segment.reserve();
            let identity = self.lists.identities.1.add(record, 1)?[0];
            Ok(item::Copied { record, identity })
        });
        let copies = copies.collect::<Result<Vec<_>>>()?;
        let [group_wrapper, track, pointer, circle_name, axis_wrapper] = self.reserve();
        let bodies: [[u64; 3]; 2] = [self.reserve(), self.reserve()];

        for [identity, pointer, whole] in bodies {
            let number = self.number();
            let draft = item::identity(&work.shared, number, Some(pointer))?;
            self.put(identity, &item::IDENTITY, draft)?;
            self.put(pointer, &item::POINTER, item::pointer(whole))?;
            self.put(whole, &item::WHOLE, item::whole(node))?;
        }

        let ids = [group, group_times, group_companion, group_wrapper];
        self.group(&mut work, ids, Role::Drilled, place)?;

        let beside = Beside {
            times: place_times,
            companion: place_companion,
        };
        let draft = item::seed(&work.shared, place_name, node, beside)?;
        self.put(place, &item::PLACE, draft)?;
        self.beside(place, &[seed.scope, place], beside)?;
        self.put(place_name, &item::WHOLE, item::whole(seed.scope))?;
        work.input(place, &[(seed.scope, Need::Input)]);

        self.count(&mut work, count, "countU", repeated)?;
        self.size(&mut work, turn, "TotalAngle", &repeated.turn)?;

        let beside = Beside {
            times: axis_times,
            companion: axis_companion,
        };
        let draft = item::pattern_axis(&work.shared, around.at, picked[0], axis_wrapper, beside);
        self.put(axis, &item::HOLE_CARRIER, draft)?;
        self.beside(axis, &[picked[0]], beside)?;
        self.put(axis_wrapper, &item::WRAPPER, item::wrapper())?;
        work.input(axis, &[(picked[0], Need::Input)]);
        let name = || item::sketch_curve(sketch.container, around.circle);
        let kind_of_name = &item::SKETCH_CURVE;
        self.picked(&mut work, picked, sketch, name(), kind_of_name, track)?;
        let draft = item::circle_track(around.at, around.radius, pointer);
        self.put(track, &item::CIRCLE_TRACK, draft)?;
        self.put(pointer, &item::POINTER, item::pointer(circle_name))?;
        self.put(circle_name, &item::SKETCH_CURVE, name())?;

        for (number, id) in (1..).zip([own].into_iter().chain(copies.iter().map(|c| c.record))) {
            self.put(id, &item::COPY, item::copy(number, spread))?;
        }
        let identities = copies.iter().map(|copy| copy.identity).collect();
        let parts = item::SpreadParts {
            angle: turn[1],
            axis,
            node,
            seed: own,
            copies,
            count: count[1],
            group,
        };
        self.put(spread, &item::SPREAD, item::spread(scope, &parts)?)?;

        let beside = Beside {
            times: inputs_times,
            companion: inputs_companion,
        };
        let bodies = bodies.map(|ids| ids[0]);
        let draft = item::pattern_inputs(&work.shared, place, bodies, beside);
        self.put(inputs, &item::PATTERN_INPUTS, draft)?;
        let of = [group, count[1], turn[1], axis];
        self.beside(inputs, &of, beside)?;
        work.input(inputs, &of.map(|id| (id, Need::Input)));

        self.put(made, &item::MADE, item::made(&[], 1)?)?;
        let beside = Beside { times, companion };
        let parts = item::PatternParts { spread, inputs };
        let made = self.finish_item(
            work,
            kind,
            &[inputs],
            made,
            beside,
            |shared, _, refs, tail| item::pattern(shared, parts, refs, tail, beside),
        )?;
        Ok(Pattern {
            made,
            copies: identities,
        })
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
        let kind = ItemKind {
            row: &item::HOLE,
            family: "Hole",
            counter: "DcHoleFeatureMetaType",
            identities: 1,
        };
        let [scope] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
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

        self.body_group(&mut work, target, body, Use::Changed, body_wrapper)?;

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
        self.body_group(&mut work, target, through, Use::Through, through_wrapper)?;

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
        let kind = ItemKind {
            row: &item::FILLET,
            family: "Fillet",
            counter: "DcFilletEdgeFeatureMetaType",
            identities: 1,
        };
        let [scope, set] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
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
        let kind = ItemKind {
            row: &item::CHAMFER,
            family: "Chamfer",
            counter: "DcChamferFeatureMetaType",
            identities: 1,
        };
        let [scope] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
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
        let known: BTreeSet<_> = edges.iter().map(|e| e.recipe.sides()).collect();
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
            item::group(&work.shared, &ids, Role::Treated, None, *wrapper, beside)?,
        )?;
        self.beside(group, &ids, beside)?;
        self.put(*wrapper, &item::WRAPPER, item::wrapper())?;
        let needs: Vec<_> = ids.iter().map(|&id| (id, Need::Input)).collect();
        work.input(group, &needs);

        for (((edge, &[member, times, companion, recipe]), &track), &[face, copy]) in
            edges.iter().zip(members).zip(tracks).zip(rounds)
        {
            ensure!(
                edge.recipe.made_by() == identity,
                "an edge is of another item"
            );
            let beside = Beside { times, companion };
            let draft = item::edge(&work.shared, Role::Treated, recipe, track, node, beside)?;
            self.put(member, &item::EDGE, draft)?;
            self.beside(member, &[made_by], beside)?;
            self.put(recipe, &item::RECIPE, item::edge_recipe(&edge.recipe)?)?;
            self.put(
                track,
                &item::EDGE_TRACK,
                item::edge_track(
                    item::Line {
                        at: edge.from,
                        along: edge.along,
                    },
                    None,
                ),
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
        ensure!(
            self.body(work.target)?.used_by.is_none(),
            "an item changes a body that is used up"
        );
        let id = work.shared.scope;
        let identity = work.identity;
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

    /// Writes the lists back. The bodies that are left have as many faces and edges together as
    /// `parts` says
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

/// A list of what is drawn without one body, whose place in the count stays
fn without(list: &[u8], body: u64) -> Result<Vec<u8>> {
    let mut r = Reader::new(list);
    let mut out = Writer::default();
    out.raw(r.take(11 + 4)?);
    let mut taken = 0;
    let mut shorten = |r: &mut Reader, out: &mut Writer| -> Result<()> {
        let all = (0..r.count(11)?).map(|_| r.reference()?.ok_or_eyre("a list has a gap"));
        let mut all = all.collect::<Result<Vec<_>>>()?;
        let count = all.len();
        all.retain(|&id| id != body);
        taken += count - all.len();
        out.count(all.len())?;
        for id in all {
            out.reference(id);
        }
        Ok(())
    };
    shorten(&mut r, &mut out)?;
    let from = r.position();
    ensure!(r.u8()? == 1, "the list has another form");
    r.reference()?;
    r.reference()?;
    ensure!(r.u8()? == 1, "the list has another form");
    r.reference()?;
    ensure!(r.u8()? == 0, "the list has another form");
    out.raw(&list[from..r.position()]);
    shorten(&mut r, &mut out)?;
    out.raw(r.rest());
    ensure!(taken == 2, "a list names the body {taken} times");
    Ok(out.0)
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
