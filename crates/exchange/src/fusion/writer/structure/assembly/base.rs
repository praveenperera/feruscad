//! The records that the format library writes for each design, whatever its steps are

use std::collections::BTreeSet;

use eyre::{Result, bail, ensure};

use super::super::names;
use super::super::package::Package;
use super::super::parameter::{self, Parameter};
use super::super::segment::Segment;
use super::super::tables::{Context, Identities, Needs, Ordered, Owned, Timeline};
use super::change;
use super::layout::{Design, New, Place, set};

/// The tables with the steps of a component
#[derive(Clone, Copy, Debug)]
pub struct Tables {
    /// The table of places and counters, which leads to the other ones
    pub context: u64,
    /// The records of all steps
    pub owned: u64,
    /// These records, each after those that it needs
    pub ordered: u64,
    /// Which record needs which
    pub needs: u64,
    /// The lasting numbers of the steps
    pub identities: u64,
    /// The steps in their order
    pub timeline: u64,
}

impl Tables {
    /// Finds the tables of a component
    pub fn of(design: &Design, component: u64) -> Result<Self> {
        let context = design.read(component)?.link("context")?;
        let own = design.read(context)?;
        Ok(Self {
            context,
            owned: own.link("owned")?,
            ordered: own.link("ordered")?,
            needs: own.link("needs")?,
            identities: own.link("identities")?,
            timeline: own.link("timeline")?,
        })
    }
}

/// The component of the whole design, which alone says how the design numbers its parts
pub fn root(design: &Design) -> Result<u64> {
    let numbers = design.only("part-numbers")?;
    design.read(numbers)?.link("component")
}

/// What frames of joints start from in a component
#[derive(Clone, Copy, Debug)]
pub struct Datums {
    /// The origin
    pub point: u64,
    /// The x axis and the y axis
    pub axes: [u64; 2],
    /// The list of all frames that people can see
    pub frames: u64,
}

impl Datums {
    /// Finds the origin, the axes and the list of a component
    pub fn of(design: &Design, component: u64) -> Result<Self> {
        let own = design.read(component)?;
        let geometry = design.read(own.link("origin-geometry")?)?.links("list")?;
        let axis = |name: &str| {
            for &id in &geometry {
                if design.name(id)? == "axis" && design.read(id)?.text("name")? == name {
                    return Ok(id);
                }
            }
            bail!("a component has no {name} axis")
        };
        Ok(Self {
            axes: [axis("X")?, axis("Y")?],
            point: design.only_of(geometry.iter().copied(), "origin-point")?,
            frames: own.link("frames")?,
        })
    }

    /// The same records under other numbers
    pub fn moved(self, by: impl Fn(u64) -> u64) -> Self {
        Self {
            point: by(self.point),
            axes: self.axes.map(&by),
            frames: by(self.frames),
        }
    }
}

/// The records of a design with one component that others lead to
#[derive(Clone, Copy, Debug)]
pub struct Host {
    /// The component
    pub component: u64,
    /// The list of all components
    pub components: u64,
    /// The occurrences in the component
    pub children: u64,
    /// The occurrence of the component in nothing
    pub occurrence: u64,
    /// The list of all occurrences
    pub occurrences: u64,
    /// The list of all solids
    pub solids: u64,
    /// The relations of joints in the component
    pub relations: u64,
    /// The groups of these relations
    pub relation_groups: u64,
    /// What it shows beside its solids
    pub planes: u64,
    /// Leads to the scene
    pub view: u64,
    /// The scene
    pub scene: u64,
    /// The list of all sketches, which a design has once for all components and only if there are any
    pub sketches: Option<u64>,
    /// What frames of the component start from
    pub datums: Datums,
    /// The origin as a step
    pub origin: u64,
    /// Where the component stood after each step
    pub places: u64,
    pub tables: Tables,
}

impl Host {
    /// Finds the records by their kinds and by the references between them
    pub fn of(design: &Design) -> Result<Self> {
        let component = root(design)?;
        let own = design.read(component)?;
        let tables = Tables::of(design, component)?;

        let [components, occurrences, scene] =
            ["components", "occurrences", "scene"].map(|name| design.only(name));
        let [components, occurrences, scene] = [components?, occurrences?, scene?];
        ensure!(
            design.read(components)?.links("list")? == [component],
            "the design has several components"
        );
        let [occurrence, children] = [own.link("occurrence")?, own.link("children")?];
        ensure!(
            design.read(occurrences)?.links("list")? == [occurrence]
                && design.read(children)?.links("list")?.is_empty(),
            "the design has several occurrences"
        );
        let view = own.link("view")?;
        ensure!(
            design.read(view)?.links("scene")? == [scene]
                && design.read(scene)?.link("view")? == view,
            "the design shows several scenes"
        );

        let places = design.read(tables.context)?.links("places")?;
        Ok(Self {
            component,
            components,
            children,
            occurrence,
            occurrences,
            solids: design.only("solids")?,
            relations: own.link("relations")?,
            relation_groups: own.link("groups")?,
            planes: own.link("planes")?,
            view,
            scene,
            sketches: design.only_if_any("sketches-root")?,
            datums: Datums::of(design, component)?,
            origin: design.only_of(design.read(tables.owned)?.links("list")?, "origin")?,
            places: design.only_of(places, "places")?,
            tables,
        })
    }
}

/// Takes the only solid and all steps out of a design. Only the sizes with these names stay
pub fn empty(segment: &mut Segment, host: &Host, keep: &BTreeSet<String>) -> Result<()> {
    let own = |p: &Parameter| p.owner.is_none() && keep.contains(&p.name.to_ascii_lowercase());
    let sizes = parameter::all(segment)?;
    let sizes: Vec<_> = sizes.into_iter().filter(|(_, p)| own(p)).collect();
    ensure!(
        sizes.len() == keep.len(),
        "the file has {} of {} sizes",
        sizes.len(),
        keep.len()
    );
    let kept: BTreeSet<u64> = sizes.iter().map(|size| size.0).collect();

    without_steps(segment, &host.tables, host.origin)?;
    without_solids(segment, host)?;

    let sizes: Vec<_> = kept.iter().copied().collect();
    let last = u32::try_from(sizes.len())?;
    for (id, ordinal) in kept.into_iter().zip(1..) {
        let mut size = Parameter::read(segment, id)?;
        size.ordinal = ordinal;
        segment.get_mut(id)?.body = size.encode()?;
    }
    names::replace(segment, &sizes, last)?;
    names::fill(segment)?;
    let gone = unused(&Design::of(segment)?, host.component)?;
    segment.remove(&gone);
    Design::of(segment)?.check()?;
    with_newer_occurrence(segment, host.occurrence)
}

/// Takes all steps out of the tables of a component. Its origin comes before all of them and stays
fn without_steps(segment: &mut Segment, tables: &Tables, origin: u64) -> Result<()> {
    change(segment, tables.timeline, |t: &mut Timeline| {
        t.items().clear();
        Ok(())
    })?;
    change(segment, tables.owned, |t: &mut Owned| {
        *t.records() = vec![origin];
        Ok(())
    })?;
    change(segment, tables.ordered, |t: &mut Ordered| {
        *t.records() = vec![origin];
        Ok(())
    })?;
    change(segment, tables.needs, |t: &mut Needs| {
        t.take();
        Ok(())
    })?;
    change(segment, tables.identities, |t: &mut Identities| {
        t.take();
        Ok(())
    })?;
    change(segment, tables.context, Context::clear)
}

/// Brings the lists of solids and sketches into the form of a component that has none
fn without_solids(segment: &mut Segment, host: &Host) -> Result<()> {
    let design = Design::of(segment)?;
    let own = design.read(host.component)?;
    let bodies = [own.link("shown")?, own.link("history")?];
    let sketches = own.link("sketches")?;
    let workplanes = design.read(own.link("workplanes")?)?;
    ensure!(
        workplanes.links("list")?.is_empty(),
        "a design without steps has workplanes"
    );
    let states = bodies.map(|id| design.read(id)?.link("states"));
    let none = New::List(&[]);
    for id in bodies {
        let new = [
            ("filled", New::Word(0)),
            ("solids", none),
            ("tags", New::Reference(None)),
            ("again", none),
        ];
        set(segment, id, &new)?;
    }
    for id in states {
        set(segment, id?, &[("solids", none), ("file", New::Text(""))])?;
    }
    let new = [("list", none), ("count", New::Word(0)), ("again", none)];
    set(segment, sketches, &new)?;
    set(segment, host.solids, &[("list", none)])?;
    match host.sketches {
        None => Ok(()),
        Some(all) => set(segment, all, &[("list", none)]),
    }
}

/// The records of a component that nothing leads to from it
fn unused(design: &Design, component: u64) -> Result<BTreeSet<u64>> {
    let mut used = BTreeSet::from([component]);
    let mut left = vec![component];
    while let Some(id) = left.pop() {
        for other in design.read(id)?.names() {
            if design.place(other)? != Place::Design && used.insert(other) {
                left.push(other);
            }
        }
    }
    let mut unused = BTreeSet::new();
    for id in design.ids() {
        if design.place(id)? != Place::Design && !used.contains(&id) {
            unused.insert(id);
        }
    }
    Ok(unused)
}

/// The occurrence of the design, and a type that it extends
const OCCURRENCE_BASE: &str = "D4CBC599-0FFB-4d32-BF14-A7F0AFA25013";
const NEWER_OCCURRENCE: u32 = 11;

/// Occurrences in a design are only known in a newer version than the format library writes. It
/// says whether there is a place, where the older one says nothing
fn with_newer_occurrence(segment: &mut Segment, occurrence: u64) -> Result<()> {
    let own = Design::of(segment)?.read(occurrence)?;
    let at = own.start("carrier")?;
    let (body, _) = own.changed(vec![(at..at, vec![1])])?;
    segment.get_mut(occurrence)?.body = body;
    segment.set_version(OCCURRENCE_BASE, NEWER_OCCURRENCE)
}

/// Adds records to the end of a list. Some lists also state how many they have beside the first
/// ones of the design
pub fn lengthen(segment: &mut Segment, id: u64, by: &[u64]) -> Result<()> {
    let own = Design::of(segment)?.read(id)?;
    let mut ids = own.links("list")?;
    ids.extend(by);
    let mut new = vec![("list", New::List(&ids))];
    if own.has("count") {
        let count = own.word("count")? + u32::try_from(by.len())?;
        new.push(("count", New::Word(count)));
    }
    set(segment, id, &new)
}

/// Takes the solids of the only component out of an archive
pub fn without_blobs(package: &mut Package) {
    package.members.retain(|member| !is_solid(&member.name));
}

/// Whether a member of an archive holds a solid
pub fn is_solid(name: &str) -> bool {
    name.contains("Breps.BlobParts/") && (name.ends_with(".smb") || name.ends_with(".smbh"))
}

#[cfg(test)]
pub mod test_support;
#[cfg(test)]
mod tests;
