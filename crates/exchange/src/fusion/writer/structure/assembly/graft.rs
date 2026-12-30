//! Puts a design of one part into another one as a component

use eyre::{OptionExt, Result, bail, ensure};

use super::super::bytes::{Reader, Writer};
use super::super::item;
use super::super::kernel::Stream;
use super::super::names;
use super::super::package::{Member, Package};
use super::super::parameter::Parameter;
use super::super::segment::Segment;
use super::super::tables::{Context, FIRST_IDENTITY, Identities, Need, Needs, Ordered, Timeline};
use super::base::{self, list_with};
use super::renumber::{Links, Shift, is_shared, moved};
use super::sizes::{self, Joined};
use super::texts::Renamed;
use super::{Root, change, streams};

/// Records of a design that a component does not have
const LEFT_OUT: [u64; 4] = [
    base::OCCURRENCE,
    base::PART_NUMBERS,
    base::ARRANGEMENTS,
    base::PLACES,
];

/// The steps of a part, which go into the tables of the design
#[derive(Clone, Debug)]
pub struct Steps {
    timeline: Vec<u64>,
    ordered: Vec<u64>,
    needs: Vec<(u64, Vec<(u64, Need)>)>,
    identities: Vec<(u64, Vec<u64>)>,
}

/// A part that is ready to go into a design
#[derive(Clone, Debug)]
pub struct Part {
    /// Its design without what the whole design has once
    pub design: Segment,
    /// Its table of components
    pub act: Segment,
    /// Its solids by their names in the archive
    solids: Vec<Member>,
    steps: Steps,
    pub sizes: Joined,
    /// Its new identities
    pub renamed: Renamed,
}

/// The place of the only reference to a record
fn place_of(body: &[u8], id: u64) -> Result<usize> {
    let mut wanted = Writer::default();
    wanted.reference(id);
    let mut places = body.windows(wanted.0.len());
    let first = places.position(|own| own == wanted.0);
    first.ok_or_eyre(format!("nothing refers to {id}"))
}

/// How long a reference is
const REFERENCE: usize = 11;

impl Part {
    /// Prepares the archive of a part as the component with a number
    pub fn open(root: &mut Root, name: &str, package: &Package, number: u32) -> Result<Self> {
        let mut design = Segment::of(package, "Design")?.1;
        base::check(&design)?;
        let act = Segment::of(package, "ACT")?.1;
        let renamed = Renamed::new(number, &design, &root.segment)?;
        let last = names::last_place(&root.segment, &root.sizes)?;
        let sizes = sizes::join(&root.shared, &mut root.taken, (name, &mut design), last)?;
        names::replace(&mut design, &[], 0)?;
        names::fill(&mut design)?;
        design.remove(&sizes.shared);
        let unrecorded = design.unrecorded();
        base::ensure_none_named(&design, &unrecorded)?;
        design.remove(&unrecorded);

        let steps = Steps {
            timeline: change(&mut design, base::TIMELINE, |t: &mut Timeline| {
                Ok(std::mem::take(t.items()))
            })?,
            ordered: change(&mut design, base::ORDERED, |t: &mut Ordered| Ok(t.take()))?,
            needs: change(&mut design, base::NEEDS, |t: &mut Needs| Ok(t.take()))?,
            identities: change(&mut design, base::IDENTITIES, |t: &mut Identities| {
                Ok(t.take())
            })?,
        };
        change(&mut design, base::CONTEXT, |t: &mut Context| {
            t.set_places(&[])
        })?;

        let view = design.get_mut(base::VIEW)?;
        let at = place_of(&view.body, base::SCENE)?;
        let mut body = view.body.clone();
        ensure!(
            body[at - 4..at] == [1, 0, 0, 0],
            "a view shows several scenes"
        );
        body.splice(at - 4..at + REFERENCE, [0; 4]);
        view.replace(body)?;

        let solids = package
            .members
            .iter()
            .filter(|own| base::is_solid(&own.name));
        Ok(Self {
            design,
            act,
            solids: solids.cloned().collect(),
            steps,
            sizes,
            renamed,
        })
    }

    /// Leads the component to its records in the table of components, and gives it its name
    pub fn link(&mut self, name: &str, [component, link]: [u64; 2]) -> Result<()> {
        let aggregate = self.design.get_mut(base::COMPONENT)?;
        aggregate.replace(without_lists(&aggregate.body)?)?;
        aggregate.replace(as_component(&aggregate.body, name, component)?)?;
        let children = self.design.get_mut(base::CHILDREN)?;
        let mut r = Reader::at(&children.body, 10);
        ensure!(r.u8()? == 1, "a component has no link");
        let mut body = children.body.clone();
        body[11..19].copy_from_slice(&link.to_le_bytes());
        children.replace(body)
    }

    /// Moves everything into the design. Returns the solids as the design lists them
    pub fn graft(&self, root: &mut Root, package: &mut Package, by: Shift) -> Result<Vec<u64>> {
        let links = Links::read()?;
        let part = &self.design;
        let stays = |id: u64| !is_shared(id) && !LEFT_OUT.contains(&id);
        root.segment.skip_to(part.next() + by.records);
        for (kind, ids) in part.types() {
            for &id in ids.iter().filter(|&&id| stays(id)) {
                let record = part.get(id)?;
                let mut new = moved(&links, part, record, by)?;
                self.renamed.apply(&mut new.body)?;
                let inner = part.inner(record)?;
                let second = inner.zip(new.second);
                ensure!(
                    inner.is_some() == new.second.is_some(),
                    "record {id} lost its second header"
                );
                root.segment
                    .add_last(by.record(id), kind, new.body, second)?;
            }
        }

        let origin = root.segment.get_mut(by.record(base::ORIGIN))?;
        // the origin of a component names the step that placed it
        let at = place_of(&origin.body, by.record(base::ORIGIN_TIME))? + REFERENCE;
        let mut placed = Writer::default();
        placed.reference(root.placed);
        let mut body = origin.body.clone();
        ensure!(body[at..at + 2] == [0, 0], "an origin has a step already");
        body.splice(at..at + 1, placed.0);
        origin.replace(body)?;

        self.put_sizes(root, by)?;
        self.put_steps(root, by)?;
        for member in &self.solids {
            let name = with_identity(&member.name, &self.renamed)?;
            let mut stream = Stream::read(&member.bytes)?;
            streams::renumber(&mut stream, by.steps)?;
            package.members.push(Member {
                name,
                bytes: stream.write()?,
            });
        }

        let mut solids = Vec::new();
        list_with(&part.get(base::SOLIDS)?.body, base::SOLID_LIST, |ids| {
            solids.extend(ids.iter().map(|&id| by.record(id)));
        })?;
        Ok(solids)
    }

    /// Puts the sizes of the part into the list of the design
    fn put_sizes(&self, root: &mut Root, by: Shift) -> Result<()> {
        for (&id, &ordinal) in &self.sizes.own {
            let id = by.record(id);
            let mut size = Parameter::read(&root.segment, id)?;
            size.collection = root.sizes.id;
            root.segment.get_mut(id)?.body = size.encode()?;
            if let Some(owner) = size.owner {
                let owner = root.segment.get(owner)?;
                let at = match root.segment.type_of(owner).guid.as_str() {
                    guid if guid == item::OWNER.guid() => item::OWNED_SIZE,
                    guid if guid == item::COUNT_OWNER.guid() => item::COUNTED_SIZE,
                    other => bail!("a size belongs to a {other}"),
                };
                let mut r = Reader::at(&owner.body, at);
                ensure!(r.reference()? == Some(id), "size {id} has another owner");
                let (at, owner) = (r.position(), owner.id);
                let body = &mut root.segment.get_mut(owner)?.body;
                body[at..at + 4].copy_from_slice(&ordinal.to_le_bytes());
            }
        }
        let ids: Vec<u64> = self.sizes.own.keys().map(|&id| by.record(id)).collect();
        let last = self.sizes.own.values().copied().max();
        let Some(last) = last else {
            return Ok(());
        };
        names::append(&mut root.segment, &root.sizes, &ids, last)?;
        root.sizes.members.extend(ids);
        Ok(())
    }

    /// Puts the steps of the part into the tables of the design
    fn put_steps(&self, root: &mut Root, by: Shift) -> Result<()> {
        let of = |ids: &[u64]| ids.iter().map(|&id| by.record(id)).collect::<Vec<_>>();
        root.timeline.extend(of(&self.steps.timeline));
        let own = self.steps.ordered.iter().filter(|&&id| id != base::ORIGIN);
        root.ordered.extend(own.map(|&id| by.record(id)));
        for (user, needs) in &self.steps.needs {
            let needs = needs.iter().map(|&(id, need)| (by.record(id), need));
            root.needs.push((by.record(*user), needs.collect()));
        }
        for (scope, own) in &self.steps.identities {
            let own = own.iter().map(|&identity| by.step(identity)).collect();
            root.identities.push((by.record(*scope), own));
        }
        Ok(())
    }
}

/// The name of a member with a new identity
fn with_identity(name: &str, renamed: &Renamed) -> Result<String> {
    let (path, file) = name
        .rsplit_once("/BREP.")
        .ok_or_eyre("a solid has another name")?;
    let (identity, ending) = file.split_once('.').ok_or_eyre("a solid has no ending")?;
    Ok(format!("{path}/BREP.{}.{ending}", renamed.of(identity)?))
}

/// Where the last parts of a component start
struct Tail {
    /// The record in the table of components
    link: usize,
    /// The name
    name: usize,
    /// What follows it
    end: usize,
}

fn tail(body: &[u8]) -> Result<Tail> {
    let mut r = Reader::at(body, place_of(body, CONTEXT_NAME)? + REFERENCE);
    r.utf16()?;
    ensure!(r.u8()? == 1, "a component has no link");
    let link = r.position();
    let mut r = Reader::at(body, place_of(body, base::CHILDREN)? + REFERENCE + 1);
    r.utf16()?;
    let name = r.position();
    r.utf16()?;
    Ok(Tail {
        link,
        name,
        end: r.position(),
    })
}

/// What stands before the identity of a component
const CONTEXT_NAME: u64 = 5;
/// What stands before the next lasting number
const COUNTER: u64 = 33;

/// The identity of a component, which names of its records use
pub fn context(design: &Segment) -> Result<String> {
    let body = &design.get(base::COMPONENT)?.body;
    Reader::at(body, place_of(body, CONTEXT_NAME)? + REFERENCE).utf16()
}

/// The name of the component with a record
pub fn name(design: &Segment, aggregate: u64) -> Result<String> {
    let children = aggregate + base::CHILDREN - base::COMPONENT;
    let body = &design.get(aggregate)?.body;
    let mut r = Reader::at(body, place_of(body, children)? + REFERENCE + 1);
    r.utf16()?;
    r.utf16()
}

/// Sets the name of the design and its next lasting number
pub fn close(design: &mut Segment, name: &str, next: u64) -> Result<()> {
    let aggregate = design.get_mut(base::COMPONENT)?;
    let at = tail(&aggregate.body)?;
    let mut text = Writer::default();
    text.utf16(name)?;
    let mut body = aggregate.body.clone();
    body.splice(at.name..at.end, text.0);
    aggregate.replace(body)?;
    aggregate.replace(with_counter(aggregate.body.clone(), next)?)
}

fn with_counter(mut body: Vec<u8>, next: u64) -> Result<Vec<u8>> {
    let at = place_of(&body, COUNTER)? + REFERENCE + 4;
    body[at..at + 8].copy_from_slice(&next.to_le_bytes());
    Ok(body)
}

/// The design of a part without the lists that only a whole design has
fn without_lists(body: &[u8]) -> Result<Vec<u8>> {
    let mut body = with_counter(body.to_vec(), FIRST_IDENTITY)?;
    let at = place_of(&body, base::ARRANGEMENTS)?;
    let mut arranged = Writer::default();
    arranged.u32(1).utf16("arrangementsContainer")?;
    let start = at.checked_sub(arranged.0.len());
    let start = start.ok_or_eyre("a design has no arrangements")?;
    ensure!(
        body[start..at] == arranged.0,
        "a design has other arrangements"
    );
    body.splice(start..at + REFERENCE, [0; 4]);
    let at = place_of(&body, base::PART_NUMBERS)?;
    body.splice(at..at + REFERENCE, [0]);
    Ok(body)
}

/// The design of a part with another name, as a component that no occurrence belongs to
fn as_component(body: &[u8], name: &str, component: u64) -> Result<Vec<u8>> {
    let at = tail(body)?;
    let mut out = Writer(body[..at.link].to_vec());
    out.u64(component).raw(&body[at.link + 8..at.name]);
    out.utf16(name)?;
    let mut r = Reader::at(body, at.end + 1);
    ensure!(
        r.reference()? == Some(base::OCCURRENCE) && r.left() == 0,
        "a design ends with something else"
    );
    out.zeros(2);
    Ok(out.0)
}
