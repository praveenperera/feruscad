//! Designs with several components
//!
//! Each part comes as a design of its own. [`assemble`] moves the records of all of them into one
//! design under new numbers, and adds the steps that make the components, place their occurrences
//! and hold those with a place that sizes compute

mod base;
mod catalog;
mod graft;
mod joint;
pub mod layout;
pub mod records;
mod renumber;
mod sizes;
pub mod stored;
mod streams;
mod texts;

use std::collections::{BTreeMap, BTreeSet};

use eyre::{OptionExt, Result, bail, ensure};

use super::super::joint::Joint;
use super::bytes::{Reader, Writer};
use super::item::{self, Beside, Clock};
use super::names::{self, Collection, Taken};
use super::package::Package;
use super::parameter::{self, Formula, Parameter};
use super::segment::Segment;
use super::tables::{Context, Identities, Need, Needs, Ordered, Owned, Table, Timeline};
use base::Host;
use catalog::{Catalog, Component, Node};
use graft::Part;
use layout::Design;
use records::{Around, Occurrence, Placing, Use};
use renumber::Shift;

pub use records::{Pose, STILL};
pub(in super::super) use sizes::{Dimensions, dimension_links, with_names};

/// A part of an assembly as the design of its own that the single-part writer made
#[derive(Clone, Debug)]
pub struct Made<'a> {
    /// Its name
    pub name: &'a str,
    /// Its archive
    pub package: &'a Package,
}

/// Where an occurrence of a part stands
#[derive(Clone, Debug)]
pub struct Stand {
    /// The place of the part in the list
    pub part: usize,
    /// Where it stands now
    pub at: Pose,
    /// What keeps it there
    pub hold: Hold,
}

/// What keeps an occurrence at its place
#[derive(Clone, Debug)]
pub enum Hold {
    /// It is grounded, so that no joint moves it
    Grounded,
    /// Nothing but the step that put it there
    Put,
    /// A joint
    Joint(Box<Held>),
}

/// The other side of a joint
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum With {
    /// The design itself, whose frame is the second one
    Design,
    /// Another occurrence
    Occurrence {
        /// Its place in the list
        place: usize,
        /// Whether its frame is the first one
        is_first: bool,
    },
}

/// A joint: the first frame follows the second one
#[derive(Clone, Debug)]
pub struct Held {
    /// What it holds the occurrence to
    pub with: With,
    /// What it leaves free, and what computes its frames and places
    pub joint: Joint<Formula>,
    /// Where the frames of both sides are now, each in the space of its component
    pub frames: [Pose; 2],
    /// Where the free motions start now, in the space of each side
    pub rests: [Pose; 2],
}

/// Changes a table of a design
fn change<T: Table, R>(
    segment: &mut Segment,
    id: u64,
    by: impl FnOnce(&mut T) -> Result<R>,
) -> Result<R> {
    let mut table = T::read(segment.get(id)?)?;
    let given = by(&mut table)?;
    table.put(segment, id)?;
    Ok(given)
}

/// The design that takes all parts
struct Root {
    segment: Segment,
    /// The records of the design that others lead to
    host: Host,
    sizes: Collection,
    /// The sizes that all parts share. Parts can have sizes that only look the same
    shared: Vec<(u64, Parameter)>,
    taken: Taken,
    clock: Clock,
    asset: String,
    context: String,
    timeline: Vec<u64>,
    ordered: Vec<u64>,
    /// The records of the steps that the design itself holds
    owned: Vec<u64>,
    needs: Vec<(u64, Vec<(u64, Need)>)>,
    identities: Vec<(u64, Vec<u64>)>,
    histories: streams::Histories,
    /// The origins of all components, which are older than all steps
    origins: BTreeSet<u64>,
    /// The step that placed the component which is added now
    placed: u64,
    /// How many identities were made so far
    varied: u32,
    /// The steps of the joints so far
    joints: Vec<u64>,
    /// How many values of free motions the design shows
    values: u32,
}

/// A component in the design
struct Added {
    part: Part,
    by: Shift,
    /// The component in the table of components
    entry: u64,
    context: String,
    /// The identity that all its occurrences share, and the one of its first occurrence
    carrier: String,
    identity: String,
    /// Its occurrences so far
    count: u32,
}

/// An occurrence in the design
struct Standing {
    component: usize,
    occurrence: u64,
    /// Its number in the design
    number: u32,
    identity: String,
    /// The step that placed it
    placed: u64,
    /// The table of its places
    poses: u64,
    /// The steps that moved it, with its places after them
    after: Vec<(u64, Pose)>,
    /// Its number in the last relation that names it
    run: u32,
}

/// The numbers of the records beside a step
#[derive(Clone, Copy)]
struct Ends {
    beside: Beside,
    made: u64,
}

impl Root {
    fn open(
        package: &Package,
        sizes: &BTreeSet<String>,
        taken: BTreeSet<String>,
    ) -> Result<(String, Self)> {
        let (path, mut segment) = Segment::of(package, "Design")?;
        let host = Host::of(&Design::of(&segment)?)?;
        let clock = clock(&segment, &host)?;
        let asset = asset(&segment)?;
        base::empty(&mut segment, &host, sizes)?;
        let mut lists = names::collections(&segment)?;
        ensure!(lists.len() == 1, "{} components", lists.len());
        let context = graft::context(&Design::of(&segment)?, host.component)?;
        Ok((
            path,
            Self {
                sizes: lists.remove(0),
                shared: parameter::all(&segment)?,
                taken: Taken::new(&segment, taken)?,
                segment,
                host,
                clock,
                asset,
                context,
                timeline: Vec::new(),
                ordered: vec![host.origin],
                owned: vec![host.origin],
                needs: Vec::new(),
                identities: Vec::new(),
                histories: streams::Histories::default(),
                origins: BTreeSet::from([host.origin]),
                placed: 0,
                varied: 0,
                joints: Vec::new(),
                values: 0,
            },
        ))
    }

    fn reserve<const N: usize>(&mut self) -> [u64; N] {
        std::array::from_fn(|_| self.segment.reserve())
    }

    /// What the records of a step of the design share
    fn around(&self) -> Around {
        Around {
            owned: self.host.tables.owned,
            clock: self.clock,
            asset: self.asset.clone(),
            context: self.context.clone(),
        }
    }

    /// A new identity that comes from another one
    fn varied(&mut self, identity: &str) -> Result<String> {
        self.varied += 1;
        texts::varied(identity, self.varied)
    }

    fn put(&mut self, id: u64, guid: &str, draft: records::Draft) -> Result<()> {
        records::put(&mut self.segment, id, guid, draft)
    }

    fn put_item(&mut self, id: u64, kind: &item::Kind, draft: item::Draft) -> Result<()> {
        let inner = kind.inner();
        let second = inner.as_ref().zip(draft.inner);
        ensure!(
            inner.is_some() == second.is_some(),
            "record {id} has no second header"
        );
        self.segment.add(id, &kind.row(), draft.values.0, second)
    }

    /// Gives a step its lasting number
    fn number(&mut self, scope: u64) {
        let next = self.next_identity();
        self.identities.push((scope, vec![next]));
    }

    fn next_identity(&self) -> u64 {
        let all = self.identities.iter().flat_map(|own| &own.1);
        all.max()
            .map_or(super::tables::FIRST_IDENTITY, |last| last + 1)
    }

    /// Counts a step of a kind in the component with a table
    fn count(&mut self, context: u64, kind: &str) -> Result<u32> {
        change(&mut self.segment, context, |table: &mut Context| {
            Ok(table.count(kind).try_into()?)
        })
    }

    fn reserve_ends(&mut self) -> Ends {
        let [times, companion, made] = self.reserve();
        Ends {
            beside: Beside { times, companion },
            made,
        }
    }

    /// The time of a record and the empty one beside it
    fn beside(&mut self, own: u64, of: &[u64], ids: Beside) -> Result<()> {
        let time = |id| {
            let is_origin = self.origins.contains(id);
            let Clock { origin, item, .. } = self.clock;
            (*id, if is_origin { origin } else { item })
        };
        let mut times: Vec<_> = of.iter().map(time).collect();
        times.sort_unstable();
        let times = item::times(&times, (own, self.clock.item))?;
        self.put_item(ids.times, &item::TIMES, times)?;
        self.put_item(ids.companion, &item::COMPANION, item::companion())
    }

    /// The same for a record that was made from nothing else
    fn beside_first(&mut self, own: u64, ids: Beside) -> Result<()> {
        let times = item::owner_time(own, self.clock);
        self.put_item(ids.times, &item::TIMES, times)?;
        self.put_item(ids.companion, &item::COMPANION, item::companion())
    }

    fn made_nothing(&mut self, id: u64) -> Result<()> {
        self.put_item(id, &item::MADE, item::made(&[], 1)?)
    }

    /// Adds a part as a component with its first occurrence
    fn create(
        &mut self,
        catalog: &mut Catalog,
        package: &mut Package,
        made: &Made,
        first: First,
    ) -> Result<(Added, Standing, ComponentSizes)> {
        self.varied += 1;
        let mut part = Part::open(self, made.name, made.package, self.varied)?;
        let [occurrence, created] = self.reserve();
        let creation = self.reserve_ends();
        let [occupied, occupied_time, placed] = self.reserve();
        let ends = self.reserve_ends();
        let [poses] = self.reserve();
        self.number(created);
        self.number(placed);
        let by = Shift {
            records: self.segment.next(),
            steps: self.next_identity() - super::tables::FIRST_IDENTITY,
        };
        let [aggregate, children, origin] =
            [part.host.component, part.host.children, part.host.origin].map(|id| by.record(id));

        let entry = catalog.reserve();
        let link = catalog.reserve_link();
        part.link(made.name, [entry.own, link])?;
        let component = Component {
            entry,
            link,
            aggregate,
            children,
            shift: by.records,
            name: made.name,
        };
        catalog.component(&part.act, component, &part.renamed)?;
        let instance = catalog.reserve();
        let refs = [entry.own, occurrence];
        let number = catalog.instance(&part.act, instance, refs, &part.renamed)?;

        let around = self.around();
        let order = self.count(self.host.tables.context, "DcCreateComponentMetaType")?;
        let draft = records::created(
            &around,
            origin,
            order,
            placed,
            creation.made,
            creation.beside,
        )?;
        self.put(created, records::CREATED, draft)?;
        self.beside_first(created, creation.beside)?;
        self.made_nothing(creation.made)?;
        self.occupy([occupied, occupied_time], occurrence, placed)?;
        let placing = Placing {
            own: placed,
            occupied,
            made: ends.made,
            scene: self.host.scene,
            number: self.count(self.host.tables.context, "DcPlaceComponentInstanceMetaType")?,
        };
        let draft = records::placed(&around, &first.at, placing, [created, origin], ends.beside)?;
        self.put(placed, records::PLACED, draft)?;
        self.origins.insert(origin);
        self.beside(placed, &[self.host.origin, origin, placed], ends.beside)?;
        self.made_nothing(ends.made)?;

        let (carrier, identity) = first_occurrence(&part.design, part.host.occurrence)?;
        let identity = self.varied(&identity)?;
        let carrier = part.renamed.of(&carrier)?;
        self.occurrence(
            occurrence,
            &Occurrence {
                aggregate,
                is_grounded: first.is_grounded,
                number: 1,
                copies: first.copies,
                first: first.at,
                now: first.at,
                carrier: &carrier,
                identity: &identity,
                instance: instance.own,
                space: self.host.children,
            },
        )?;
        self.owned.extend([created, occupied, placed]);
        self.ordered.extend([occupied, created, origin, placed]);
        self.needs.extend([
            (origin, vec![(created, Need::Input)]),
            (created, vec![(self.host.origin, Need::Origin)]),
            (
                placed,
                vec![(self.host.origin, Need::Origin), (origin, Need::Input)],
            ),
        ]);
        self.timeline.push(placed);
        self.placed = placed;
        let context = graft::context(&Design::of(&part.design)?, part.host.component)?;
        let context = part.renamed.of(&context)?;
        let (solids, sizes) = part.graft(self, package, by)?;
        self.show(&solids, aggregate, occurrence)?;
        Ok((
            Added {
                part,
                by,
                entry: entry.own,
                context,
                carrier,
                identity: identity.clone(),
                count: 1,
            },
            Standing {
                component: first.component,
                occurrence,
                number,
                identity,
                placed,
                poses,
                after: vec![(placed, first.at)],
                run: 0,
            },
            sizes,
        ))
    }

    fn occurrence(&mut self, id: u64, of: &Occurrence) -> Result<()> {
        self.put(id, records::OCCURRENCE, records::occurrence(of)?)
    }

    /// Ties an occurrence to the step that placed it
    fn occupy(&mut self, [id, time]: [u64; 2], occurrence: u64, placed: u64) -> Result<()> {
        let draft = records::occupied(self.host.tables.owned, occurrence, time, placed);
        self.put(id, records::OCCUPIED, draft)?;
        self.put_item(time, &item::TIMES, item::owner_time(id, self.clock))
    }

    /// Lists a new component and its first occurrence, with its solids
    fn show(&mut self, solids: &[u64], aggregate: u64, occurrence: u64) -> Result<()> {
        base::lengthen(&mut self.segment, self.host.solids, solids)?;
        base::lengthen(&mut self.segment, self.host.components, &[aggregate])?;
        self.stand(occurrence)
    }

    /// Lists a new occurrence
    fn stand(&mut self, occurrence: u64) -> Result<()> {
        base::lengthen(&mut self.segment, self.host.children, &[occurrence])?;
        base::lengthen(&mut self.segment, self.host.occurrences, &[occurrence])
    }

    /// Copies the first occurrence of a component to another place
    fn paste(
        &mut self,
        catalog: &mut Catalog,
        added: &mut Added,
        first: &Standing,
        (at, is_grounded): (Pose, bool),
    ) -> Result<Standing> {
        let [occurrence, occupied, time, pasted] = self.reserve();
        let source = self.reserve();
        let root = self.reserve();
        let ends = self.reserve_ends();
        let [poses] = self.reserve();
        let around = self.around();
        self.operand(
            source,
            (pasted, Use::Copy),
            Some((first, &added.context)),
            &STILL,
        )?;
        self.operand(root, (pasted, Use::Copy), None, &STILL)?;

        added.count += 1;
        let copy = added.count - 1;
        let instance = catalog.reserve();
        let identity = self.varied(&added.identity)?;
        let renamed = &added.part.renamed;
        let number = catalog.instance(
            &added.part.act,
            instance,
            [added.entry, occurrence],
            renamed,
        )?;
        self.occurrence(
            occurrence,
            &Occurrence {
                aggregate: added.by.record(added.part.host.component),
                is_grounded,
                number: added.count,
                copies: copy - 1,
                first: at,
                now: at,
                carrier: &added.carrier,
                identity: &identity,
                instance: instance.own,
                space: self.host.children,
            },
        )?;
        self.occupy([occupied, time], occurrence, pasted)?;
        let placing = Placing {
            own: pasted,
            occupied,
            made: ends.made,
            scene: self.host.scene,
            number: self.count(self.host.tables.context, "DcPasteInstanceMetaType")?,
        };
        let operands = [source[0], root[0]];
        let draft = records::pasted(&around, &at, placing, operands, ends.beside)?;
        self.put(pasted, records::PASTED, draft)?;
        let origin = added.by.record(added.part.host.origin);
        let of = [self.host.origin, origin, first.placed, pasted];
        self.beside(pasted, &of, ends.beside)?;
        self.made_nothing(ends.made)?;
        self.number(pasted);
        self.owned.extend([occupied, pasted]);
        self.ordered.extend([occupied, pasted]);
        self.needs.push((
            pasted,
            vec![
                (self.host.origin, Need::Origin),
                (origin, Need::Input),
                (first.placed, Need::Other(8)),
            ],
        ));
        self.timeline.push(pasted);
        self.stand(occurrence)?;
        Ok(Standing {
            component: first.component,
            occurrence,
            number,
            identity,
            placed: pasted,
            poses,
            after: vec![(pasted, at)],
            run: 0,
        })
    }

    /// Something that a step moves or copies: an occurrence with the identity of its component, or
    /// the design
    fn operand(
        &mut self,
        [id, name, path]: [u64; 3],
        (scope, by): (u64, Use),
        of: Option<(&Standing, &str)>,
        at: &Pose,
    ) -> Result<()> {
        let poses = of.map_or(self.host.places, |(own, _)| own.poses);
        self.put(
            id,
            records::OPERAND,
            records::operand(scope, path, Some(poses), at, by),
        )?;
        let draft = match of {
            Some((own, context)) => {
                records::occurrence_name(&own.identity, &self.asset, [context, &self.context])?
            }
            None => records::design_name(&self.asset, &self.context)?,
        };
        self.put(name, records::OPERAND_NAME, draft)?;
        self.put(path, records::OPERAND_PATH, records::operand_path(name, by))
    }

    /// Writes all tables
    fn close(mut self, name: &str, standing: &[Standing], uses: &[u64]) -> Result<Segment> {
        let host = self.host;
        let mut places = vec![host.places];
        let links = [catalog::ROOT, host.component];
        for own in standing {
            let draft = records::poses(Some(own.number), &own.after, links, &[])?;
            self.put(own.poses, records::POSES, draft)?;
            places.push(own.poses);
        }
        self.segment.remove(&BTreeSet::from([host.places]));
        let draft = records::poses(None, &[], links, uses)?;
        self.put(host.places, records::POSES, draft)?;

        let next = self.next_identity();
        let design = &mut self.segment;
        change(design, host.tables.context, |t: &mut Context| {
            t.set_places(&places)
        })?;
        change(design, host.tables.timeline, |t: &mut Timeline| {
            *t.items() = self.timeline;
            Ok(())
        })?;
        change(design, host.tables.owned, |t: &mut Owned| {
            *t.records() = self.owned;
            Ok(())
        })?;
        change(design, host.tables.ordered, |t: &mut Ordered| {
            *t.records() = self.ordered;
            Ok(())
        })?;
        let needs: BTreeMap<_, _> = self.needs.into_iter().collect();
        change(design, host.tables.needs, |t: &mut Needs| {
            needs
                .into_iter()
                .try_for_each(|(user, own)| t.add(user, own))
        })?;
        change(design, host.tables.identities, |t: &mut Identities| {
            let mut all = self.identities.into_iter();
            all.try_for_each(|(scope, own)| t.keep(scope, own))
        })?;
        graft::close(design, host.component, name, next)?;
        names::fill(design)?;
        Ok(self.segment)
    }
}

/// Where the first occurrence of a component stands
#[derive(Clone, Copy)]
struct First {
    component: usize,
    at: Pose,
    is_grounded: bool,
    copies: u32,
}

/// The identities of the only occurrence of a part
fn first_occurrence(design: &Segment, occurrence: u64) -> Result<(String, String)> {
    let own = Design::of(design)?.read(occurrence)?;
    let [carrier, identity] = [own.text("carrier")?, own.text("identity")?];
    Ok((carrier.to_owned(), identity.to_owned()))
}

/// When a design and its steps were made
fn clock(design: &Segment, host: &Host) -> Result<Clock> {
    let time = |of: u64| {
        let mut wanted = Writer::default();
        wanted.reference(of);
        let all = design.all_of(item::TIMES.guid()).into_iter();
        let mut times = all.filter_map(|record| {
            let mut places = record.body.windows(wanted.0.len());
            let at = places.position(|own| own == wanted.0)?;
            Reader::at(&record.body, at + wanted.0.len()).u64().ok()
        });
        times.next().ok_or_eyre(format!("record {of} has no time"))
    };
    let mut timeline = Timeline::read(design.get(host.tables.timeline)?)?;
    let &first = timeline
        .items()
        .first()
        .ok_or_eyre("a design has no step")?;
    let scope = design.get(first)?;
    let companions = design.all_of(item::COMPANION.guid()).into_iter();
    let mut places = companions.filter_map(|own| {
        let mut wanted = Writer::default();
        wanted.reference(own.id);
        let mut places = scope.body.windows(wanted.0.len());
        places.position(|own| own == wanted.0)?.checked_sub(16)
    });
    let mut r = Reader::at(&scope.body, places.next().ok_or_eyre("a step has no time")?);
    Ok(Clock {
        origin: time(host.origin)?,
        item: time(first)?,
        epoch: r.u32()?,
        seconds: r.f64()?,
    })
}

/// The identity of the file that names of its records use
fn asset(design: &Segment) -> Result<String> {
    let all = design.all_of(item::IDENTITY.guid());
    let first = all.first().ok_or_eyre("a design names nothing")?;
    let mut r = Reader::new(&first.body);
    r.take(18)?;
    r.utf16()
}

/// The occurrences in an order in which each joint comes after the one that holds its other side
fn joint_order(stands: &[Stand]) -> Result<Vec<usize>> {
    let depth = |place: usize| {
        let mut next = place;
        for depth in 0..stands.len() {
            let stand = stands.get(next).ok_or_eyre("no such occurrence")?;
            let Hold::Joint(held) = &stand.hold else {
                return Ok(depth);
            };
            match held.with {
                With::Design => return Ok(depth),
                With::Occurrence { place, .. } => next = place,
            }
        }
        bail!("the joints hold occurrences in a circle")
    };
    let mut order = (0..stands.len())
        .map(|place| Ok((depth(place)?, place)))
        .collect::<Result<Vec<_>>>()?;
    order.sort_unstable();
    Ok(order.into_iter().map(|(_, place)| place).collect())
}

/// Several parts in one design
#[derive(Clone, Debug)]
pub struct Assembled {
    /// The archive
    pub package: Package,
    /// The record of each occurrence, in the order that was asked for
    pub occurrences: Vec<u64>,
    /// The final names and dimension bindings by component name
    pub sizes: BTreeMap<String, ComponentSizes>,
}

/// How a checked part's sizes are bound in the assembly
#[derive(Clone, Debug)]
pub struct ComponentSizes {
    pub renamed: BTreeMap<String, String>,
    pub dimensions: Dimensions,
}

/// Puts parts into a design that has all sizes which they share
///
/// `sizes` are the names of these sizes, and `taken` further names that nothing may get
pub fn assemble(
    mut package: Package,
    (name, sizes, taken): (&str, &BTreeSet<String>, BTreeSet<String>),
    parts: &[Made],
    stands: &[Stand],
) -> Result<Assembled> {
    let (path, mut root) = Root::open(&package, sizes, taken)?;
    let mut catalog = Catalog::open(&package)?;
    base::without_blobs(&mut package);

    let is_grounded = |stand: &Stand| matches!(stand.hold, Hold::Grounded);
    let mut added: Vec<Added> = Vec::with_capacity(parts.len());
    let mut standing: BTreeMap<usize, Standing> = BTreeMap::new();
    let mut first_of = Vec::with_capacity(parts.len());
    let mut component_sizes = BTreeMap::new();
    for (component, made) in parts.iter().enumerate() {
        let mut own = stands
            .iter()
            .enumerate()
            .filter(|(_, own)| own.part == component);
        let (place, stand) = own.next().ok_or_eyre("a part stands nowhere")?;
        let first = First {
            component,
            at: stand.at,
            is_grounded: is_grounded(stand),
            copies: own.count().try_into()?,
        };
        let (own, stands, sizes) = root.create(&mut catalog, &mut package, made, first)?;
        let previous = component_sizes.insert(made.name.to_owned(), sizes);
        ensure!(previous.is_none(), "duplicate component {}", made.name);
        added.push(own);
        standing.insert(place, stands);
        first_of.push(place);
    }
    for (place, stand) in stands.iter().enumerate() {
        if standing.contains_key(&place) {
            continue;
        }
        let own = added.get_mut(stand.part).ok_or_eyre("no such part")?;
        let made = root.paste(
            &mut catalog,
            own,
            &standing[&first_of[stand.part]],
            (stand.at, is_grounded(stand)),
        )?;
        standing.insert(place, made);
    }
    let mut standing: Vec<Standing> = standing.into_values().collect();
    let mut uses = Vec::new();
    for place in joint_order(stands)? {
        let Hold::Joint(held) = &stands[place].hold else {
            continue;
        };
        uses.push(root.join(&added, &mut standing, place, held)?);
        let joint = root.joints.last().copied().ok_or_eyre("no step")?;
        standing[place].after.push((joint, stands[place].at));
    }

    let mut nodes = Vec::with_capacity(standing.len());
    let mut copies = vec![0; added.len()];
    let mut by_number: Vec<&Standing> = standing.iter().collect();
    by_number.sort_by_key(|own| own.number);
    for own in by_number {
        let Added { part, by, .. } = &added[own.component];
        let shown = [part.host.component, part.host.children, part.host.planes];
        nodes.push(Node {
            shown: shown.map(|id| by.record(id)),
            occurrence: own.occurrence,
            instance: catalog.instance_at(own.number)?,
            copy: copies[own.component],
        });
        copies[own.component] += 1;
    }
    let host = root.host;
    let segment = root.close(name, &standing, &uses)?;
    segment.put(&mut package, &path)?;
    catalog.close(name, &host, &mut package)?;
    catalog::show(&mut package, &nodes, &host)?;
    Ok(Assembled {
        package,
        occurrences: standing.iter().map(|own| own.occurrence).collect(),
        sizes: component_sizes,
    })
}
