//! Puts a design of one part into another one as a component

use eyre::{OptionExt, Result, bail, ensure};

use super::super::kernel::Stream;
use super::super::names;
use super::super::package::{Member, Package};
use super::super::parameter::Parameter;
use super::super::segment::{Segment, Type};
use super::super::tables::{FIRST_IDENTITY, Identities, Need, Needs, Ordered, Timeline};
use super::base::{Host, is_solid, lengthen};
use super::layout::{Design, New, Place, set};
use super::renumber::{Shift, moved};
use super::sizes::{self, Joined};
use super::texts::Renamed;
use super::{Root, change, streams};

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
    /// The records of this design that others lead to
    pub host: Host,
    /// Its table of components
    pub act: Segment,
    /// Its solids by their names in the archive
    solids: Vec<Member>,
    steps: Steps,
    sizes: Joined,
    /// Its new identities
    pub renamed: Renamed,
}

impl Part {
    /// Prepares the archive of a part as the component with a number
    pub fn open(root: &mut Root, name: &str, package: &Package, number: u32) -> Result<Self> {
        let mut design = Segment::of(package, "Design")?.1;
        let host = Host::of(&Design::of(&design)?)?;
        let act = Segment::of(package, "ACT")?.1;
        let renamed = Renamed::new(number, &design, &root.segment)?;
        let last = names::last_place(&root.segment, &root.sizes)?;
        let sizes = sizes::join(&root.shared, &mut root.taken, (name, &mut design), last)?;
        names::replace(&mut design, &[], 0)?;
        names::fill(&mut design)?;
        design.remove(&sizes.shared);
        design.remove(&design.unrecorded());

        let steps = Steps {
            timeline: change(&mut design, host.tables.timeline, |t: &mut Timeline| {
                Ok(std::mem::take(t.items()))
            })?,
            ordered: change(&mut design, host.tables.ordered, |t: &mut Ordered| {
                Ok(t.take())
            })?,
            needs: change(&mut design, host.tables.needs, |t: &mut Needs| Ok(t.take()))?,
            identities: change(&mut design, host.tables.identities, |t: &mut Identities| {
                Ok(t.take())
            })?,
        };
        set(
            &mut design,
            host.tables.context,
            &[("places", New::List(&[]))],
        )?;
        set(&mut design, host.view, &[("scene", New::List(&[]))])?;

        let solids = package.members.iter().filter(|own| is_solid(&own.name));
        Ok(Self {
            design,
            host,
            act,
            solids: solids.cloned().collect(),
            steps,
            sizes,
            renamed,
        })
    }

    /// Leads the component to its records in the table of components, and gives it its name
    pub fn link(&mut self, name: &str, [component, link]: [u64; 2]) -> Result<()> {
        let new = [
            // only a whole design has lists of its parts and an occurrence in nothing
            ("part-numbers", New::Reference(None)),
            ("arrangements", New::List(&[])),
            ("occurrence", New::Reference(None)),
            ("counter", New::Long(FIRST_IDENTITY)),
            ("link", New::Long(component)),
            ("name", New::Text(name)),
        ];
        set(&mut self.design, self.host.component, &new)?;
        let new = [("link", New::Long(link))];
        set(&mut self.design, self.host.children, &new)
    }

    /// Moves everything into the design. Returns the solids and the component's size bindings.
    pub fn graft(
        &mut self,
        root: &mut Root,
        package: &mut Package,
        by: Shift,
    ) -> Result<(Vec<u64>, super::ComponentSizes)> {
        for member in &self.solids {
            let name = with_identity(&member.name, &self.renamed)?;
            let mut stream = Stream::read(&member.bytes)?;
            streams::renumber(&mut stream, by.steps)?;
            if name.ends_with(".smbh") {
                root.histories.join(
                    &mut stream,
                    &mut self.design,
                    self.host.tables.context,
                    &self.steps.timeline,
                )?;
            }
            package.members.push(Member {
                name,
                bytes: stream.write()?,
            });
        }
        let part = Design::of(&self.design)?;
        root.segment.skip_to(self.design.next() + by.records);
        for (kind, ids) in self.design.types() {
            for &id in ids {
                match part.place(id)? {
                    Place::Component => {}
                    Place::Design | Place::Root => continue,
                    Place::Assembly => bail!("a part has the {} {id}", part.name(id)?),
                }
                self.put(root, (&part, id), kind, by)?;
            }
        }

        // the origin of a component names the step that placed it
        let origin = self.host.origin;
        ensure!(
            part.read(origin)?.optional("placed")?.is_none(),
            "an origin has a step already"
        );
        let placed = [("placed", New::Reference(Some(root.placed)))];
        set(&mut root.segment, by.record(origin), &placed)?;

        self.put_sizes(root, by)?;
        self.put_steps(root, by)?;

        self.put_sketches(root, &part, by)?;
        let solids = part.read(self.host.solids)?.links("list")?;
        let solids = solids.into_iter().map(|id| by.record(id)).collect();
        let sizes = std::mem::take(&mut self.sizes).shifted(by, &part, &self.steps.timeline)?;
        Ok((solids, sizes))
    }

    /// Puts a record of the part into the design
    fn put(
        &self,
        root: &mut Root,
        (part, id): (&Design, u64),
        kind: &Type,
        by: Shift,
    ) -> Result<()> {
        let mut new = moved(part, id, by)?;
        self.renamed.apply(&mut new.body)?;
        let inner = self.design.inner(part.record(id)?)?;
        let second = inner.zip(new.second);
        ensure!(
            inner.is_some() == new.second.is_some(),
            "record {id} lost its second header"
        );
        root.segment.add_last(by.record(id), kind, new.body, second)
    }

    /// Puts the sketches of the part into the list of the design. The first part with sketches
    /// brings the list along if the design has none
    fn put_sketches(&self, root: &mut Root, part: &Design, by: Shift) -> Result<()> {
        let Some(own) = self.host.sketches else {
            return Ok(());
        };
        let Some(all) = root.host.sketches else {
            let kind = self.design.type_of(part.record(own)?);
            self.put(root, (part, own), kind, by)?;
            root.host.sketches = Some(by.record(own));
            return Ok(());
        };
        let sketches = part.read(own)?.links("list")?;
        let sketches: Vec<u64> = sketches.into_iter().map(|id| by.record(id)).collect();
        lengthen(&mut root.segment, all, &sketches)
    }

    /// Puts the sizes of the part into the list of the design
    fn put_sizes(&self, root: &mut Root, by: Shift) -> Result<()> {
        let mut owners = Vec::new();
        for (&id, binding) in &self.sizes.own {
            let id = by.record(id);
            let mut size = Parameter::read(&root.segment, id)?;
            size.collection = root.sizes.id;
            root.segment.get_mut(id)?.body = size.encode()?;
            owners.extend(size.owner.map(|owner| (owner, id, binding.ordinal)));
        }
        let design = Design::of(&root.segment)?;
        let mut bodies = Vec::with_capacity(owners.len());
        for (owner, id, ordinal) in owners {
            let own = design.read(owner)?;
            ensure!(own.link("size")? == id, "size {id} has another owner");
            let (body, _) = own.with(&[("ordinal", New::Word(ordinal))])?;
            bodies.push((owner, body));
        }
        for (owner, body) in bodies {
            root.segment.get_mut(owner)?.body = body;
        }
        let ids: Vec<u64> = self.sizes.own.keys().map(|&id| by.record(id)).collect();
        let last = self.sizes.own.values().map(|size| size.ordinal).max();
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
        let own = self.steps.ordered.iter();
        let own = own.filter(|&&id| id != self.host.origin);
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

/// The identity of a component, which names of its records use
pub fn context(design: &Design, component: u64) -> Result<String> {
    Ok(design.read(component)?.text("identity")?.to_owned())
}

/// The name of a component
pub fn name(design: &Design, component: u64) -> Result<String> {
    Ok(design.read(component)?.text("name")?.to_owned())
}

/// Sets the name of a component and its next lasting number
pub fn close(design: &mut Segment, component: u64, name: &str, next: u64) -> Result<()> {
    let new = [("name", New::Text(name)), ("counter", New::Long(next))];
    set(design, component, &new)
}
