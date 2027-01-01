//! Adds a loft between the regions of two sketches to a design
//!
//! The layout is that of the lofts in two CC0 reference files. Neither they nor any other file show a
//! flag for straight walls between more than two regions, so a loft here has two of them, with ends
//! that nothing holds and no rail or center line

use eyre::{OptionExt, Result, ensure};

use super::super::bytes::{Reader, Writer};
use super::super::item::{self, Beside, Draft, Joining, Kind, Neighbors, Shared, Tail};
use super::super::segment::{Record, Segment};
use super::super::tables::Need;
use super::{BodyIndex, Design, ItemKind, Made, Sketch, Use};

/// The alignment of an end that states none
const NO_ALIGNMENT: u32 = u32::MAX;

/// How a loft names the region of a sketch
const REGION: u32 = 2;

/// Not closed, and something solid
const SOLID: [u8; 6] = [0, 1, 0, 0, 0, 0];

/// How many bytes a curve takes in the list around a region
const CURVE: usize = 40;

/// A region that a loft goes through
#[derive(Clone, Debug)]
pub struct Section<'a> {
    /// The sketch
    pub sketch: &'a Sketch,
    /// The lasting numbers of the curves around the region. The one at a place makes a wall together
    /// with that at the same place of the other region
    pub around: Vec<u64>,
}

/// The records of one region
#[derive(Clone, Copy)]
struct SectionIds {
    section: u64,
    profile: [u64; 7],
    wrappers: [u64; 2],
}

/// The records that a loft names
#[derive(Clone, Copy)]
struct Parts {
    op: Joining,
    start: u64,
    sections: [u64; 2],
    body: u64,
}

impl Design {
    /// Fills the space between two regions with straight walls, and uses that on a body. The curves at
    /// the first place make the wall `3`
    pub fn lofted(
        &mut self,
        target: BodyIndex,
        sections: [Section<'_>; 2],
        op: Joining,
    ) -> Result<Made> {
        let [low, high] = &sections;
        ensure!(
            low.around.len() == high.around.len(),
            "a loft goes from {} curves to {}",
            low.around.len(),
            high.around.len()
        );
        let kind = ItemKind {
            row: &item::LOFT,
            family: "Loft",
            counter: "DcLoftFeatureMetaType",
            identities: 1,
        };
        let [scope] = self.reserve();
        let mut work = self.work(scope, target, kind)?;
        let body: [u64; 7] = self.reserve();
        // readers find the group of a region by the number after that of its section
        let regions: [([u64; 1], [u64; 7]); 2] =
            std::array::from_fn(|_| (self.reserve(), self.reserve()));
        let [start, start_times, start_companion] = self.reserve();
        let [times, companion, made, body_wrapper] = self.reserve();
        let ids = regions.map(|([section], profile)| SectionIds {
            section,
            profile,
            wrappers: self.reserve(),
        });
        let [start_identity] = self.reserve();
        let walls: Vec<[u64; 5]> = low.around.iter().map(|_| self.reserve()).collect();

        self.body_group(&mut work, target, body, Use::Cut, body_wrapper)?;
        let mut groups = [0; 2];
        for ((group, ids), own) in groups.iter_mut().zip(ids).zip(&sections) {
            let SectionIds {
                section,
                profile,
                wrappers,
            } = ids;
            *group = self.profile(&mut work, own.sketch, &own.around, profile, wrappers)?;
            self.put(section, &item::LOFT_SECTION, section_of(scope, *group))?;
        }

        let beside = Beside {
            times: start_times,
            companion: start_companion,
        };
        let draft = item::start(&work.shared, start_identity, beside);
        self.put(start, &item::LOFT_START, draft)?;
        self.beside(start, &groups, beside)?;
        let number = self.number();
        let draft = item::identity(&work.shared, number, None)?;
        self.put(start_identity, &item::IDENTITY, draft)?;
        work.input(start, &groups.map(|id| (id, Need::Input)));

        let curves = low.around.iter().zip(&high.around);
        let mut faces = Vec::new();
        for ([wall, of_low, low, of_high, high], (&from, &to)) in walls.into_iter().zip(curves) {
            self.put(wall, &item::LOFT_WALL, wall_between([of_low, of_high]))?;
            for (own, named, by) in [(of_low, low, from), (of_high, high, to)] {
                self.put(own, &item::WALL, item::wall_of(named))?;
                let draft = item::wall_curve(by, &Neighbors::default())?;
                self.put(named, &item::WALL_CURVE, draft)?;
            }
            faces.push(wall);
        }
        self.put(made, &item::MADE, item::made(&faces, 3)?)?;

        let parts = Parts {
            op,
            start,
            sections: ids.map(|ids| ids.section),
            body: body[0],
        };
        let beside = Beside { times, companion };
        self.finish_item(
            work,
            kind,
            &[body[0], start],
            made,
            beside,
            |shared, _, refs, tail| scope_of(shared, parts, refs, tail, beside),
        )
    }
}

/// An end that nothing holds, without an angle or a weight
fn free_end(out: &mut Writer) {
    out.u32(NO_ALIGNMENT).u32(0).u32(0).null().u32(0).null();
}

/// The scope of a loft through two regions that changes a body
fn scope_of(
    shared: &Shared,
    of: Parts,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    // walls that go on smoothly become one, and there is no center line
    out.raw(&[1, 1, 1, 1]).u32(of.op.feature_word()).null();
    free_end(out);
    // no rails
    out.u32(0).raw(&SOLID).reference(of.start);
    out.count(of.sections.len())?;
    for section in of.sections {
        out.reference(section);
    }
    free_end(out);
    out.u32(0).u32(0).u32(0).u32(1).reference(of.body);
    item::scope_end(&mut draft, shared, refs, tail, beside)?;
    Ok(draft)
}

fn section_of(scope: u64, group: u64) -> Draft {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(18).reference(scope).reference(group).u32(REGION);
    draft
}

/// Says that a wall came from a curve of each region, by a wall of each
fn wall_between(walls: [u64; 2]) -> Draft {
    let mut draft = Draft::start();
    draft.values.u32(2);
    for wall in walls {
        draft.values.reference(wall);
    }
    draft.inner().zeros(9);
    draft
}

/// A region of a loft
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// The record with the curves and points of its sketch
    pub container: u64,
    /// The lasting numbers of the curves around it
    pub around: Vec<u64>,
}

/// What a loft states
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stated {
    /// The word for what happens to the material
    pub op: u32,
    /// Where it goes from and to
    pub regions: [Region; 2],
    /// The lasting numbers of the curves at both ends of each wall
    pub walls: Vec<[u64; 2]>,
}

impl Stated {
    /// Reads a loft back, with what follows its regions, which starts with the body that it changes.
    /// Fails for one that is not solid, is held at an end, follows a rail or goes through another number
    /// of regions
    pub fn of<'a>(segment: &'a Segment, scope: &'a Record) -> Result<(Self, Reader<'a>)> {
        let named = Named { segment, scope };
        let mut r = Reader::at(&scope.body, 14);
        let op = r.u32()?;
        ensure!(r.reference()?.is_none(), "a loft has a center line");
        ensure!(is_free(&mut r)?, "the last end of a loft is held");
        ensure!(r.u32()? == 0, "a loft follows rails");
        ensure!(r.take(6)? == SOLID, "a loft is closed or not solid");
        let start = named.record(link(&mut r)?, &item::LOFT_START)?;
        ensure!(
            link(&mut Reader::at(&start.body, 10))? == scope.id,
            "the start of a loft belongs to another one"
        );
        ensure!(r.u32()? == 2, "a loft goes through more than two regions");
        let sections = [link(&mut r)?, link(&mut r)?];
        ensure!(is_free(&mut r)?, "the first end of a loft is held");
        ensure!(
            r.take(12)? == [0; 12],
            "a loft states something that this check does not know"
        );
        let [low, high] = sections.map(|id| named.region(id));
        let stated = Self {
            op,
            regions: [low?, high?],
            walls: named.walls()?,
        };
        Ok((stated, r))
    }
}

/// The records that a loft names
struct Named<'a> {
    segment: &'a Segment,
    scope: &'a Record,
}

impl<'a> Named<'a> {
    fn record(&self, id: u64, kind: &Kind) -> Result<&'a Record> {
        let record = self.segment.get(id)?;
        ensure!(
            self.segment.type_of(record).guid == kind.guid(),
            "record {id} of a loft has another type"
        );
        Ok(record)
    }

    fn region(&self, id: u64) -> Result<Region> {
        let section = self.record(id, &item::LOFT_SECTION)?;
        let mut r = Reader::at(&section.body, 18);
        ensure!(
            link(&mut r)? == self.scope.id,
            "a section belongs to another loft"
        );
        let group = link(&mut r)?;
        ensure!(r.u32()? == REGION, "a section is no region of a sketch");
        ensure!(group == id + 1, "the region of a section is out of order");
        // a group starts with nine bytes, no number and the count of its members
        let mut r = Reader::at(&self.record(group, &item::GROUP)?.body, 10);
        ensure!(r.u32()? == 1, "a section has more than one region");
        let mut r = Reader::at(&self.record(link(&mut r)?, &item::REGION)?.body, 10);
        let curves = self.record(link(&mut r)?, &item::CURVES)?;
        r.u32()?;
        r.utf16()?;
        let container = r.utf16()?.parse()?;
        let mut r = Reader::at(&curves.body, 10);
        link(&mut r)?;
        r.take(8)?;
        let around = (0..r.count(CURVE)?).map(|_| {
            r.u32()?;
            let curve = r.u64()?;
            r.take(28)?;
            Ok(curve)
        });
        Ok(Region {
            container,
            around: around.collect::<Result<_>>()?,
        })
    }

    fn walls(&self) -> Result<Vec<[u64; 2]>> {
        let all = self.segment.all_of(item::MADE.guid()).into_iter();
        let mut own = all.filter(|record| self.scope.names(record.id));
        let made = own.next().ok_or_eyre("a loft made nothing")?;
        let mut r = Reader::at(&made.body, 10);
        let walls = (3..).zip(0..r.count(19)?).map(|(key, _)| {
            let wall = self.record(link(&mut r)?, &item::LOFT_WALL)?;
            ensure!(r.u64()? == key, "the walls of a loft are out of order");
            let mut r = Reader::at(&wall.body, 10);
            ensure!(r.u32()? == 2, "a wall of a loft has no two ends");
            Ok([self.curve(link(&mut r)?)?, self.curve(link(&mut r)?)?])
        });
        walls.collect()
    }

    /// The curve that made one end of a wall
    fn curve(&self, wall: u64) -> Result<u64> {
        let wall = self.record(wall, &item::WALL)?;
        let curve = link(&mut Reader::at(&wall.body, 10))?;
        let curve = self.record(curve, &item::WALL_CURVE)?;
        Reader::at(&curve.body, 10 + 16).u64()
    }
}

fn link(r: &mut Reader<'_>) -> Result<u64> {
    r.reference()?.ok_or_eyre("a loft names nothing")
}

/// Whether nothing holds an end
fn is_free(r: &mut Reader<'_>) -> Result<bool> {
    let words = [r.u32()?, r.u32()?, r.u32()?];
    let is_plain = r.reference()?.is_none() && r.u32()? == 0;
    Ok(words == [NO_ALIGNMENT, 0, 0] && is_plain && r.reference()?.is_none())
}
