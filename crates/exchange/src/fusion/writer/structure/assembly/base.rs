//! The records that the format library writes for each design, whatever its steps are

use std::collections::BTreeSet;

use eyre::{OptionExt, Result, ensure};

use super::super::bytes::{Reader, Writer};
use super::super::names;
use super::super::package::Package;
use super::super::parameter::{self, Parameter};
use super::super::segment::{Record, Segment};
use super::super::tables::{Context, Identities, Needs, Ordered, Owned, Table, Timeline};
use super::renumber;

/// The component
pub const COMPONENT: u64 = 3;
/// The list of all components
pub const COMPONENTS: u64 = 4;
/// The occurrences in the component
pub const CHILDREN: u64 = 6;
/// The solids that the component shows
const SHOWN: u64 = 7;
/// Its sketches
const SKETCHES: u64 = 10;
/// The relations of joints in the component
pub const RELATIONS: u64 = 13;
/// The groups of these relations
pub const RELATION_GROUPS: u64 = 14;
/// Its sizes
const SIZES: u64 = 17;
const SKETCH_LIST: u64 = 22;
/// What it shows beside its solids
pub const PLANES: u64 = 23;
const SHOWN_ITEMS: u64 = 19;
/// Leads to the scene
pub const VIEW: u64 = 41;
/// The scene
pub const SCENE: u64 = 42;
/// The occurrence of the component in nothing
pub const OCCURRENCE: u64 = 43;
/// The list of all occurrences
pub const OCCURRENCES: u64 = 44;
/// The origin as a point
pub const POINT: u64 = 25;
/// How a design numbers its parts
pub const PART_NUMBERS: u64 = 162;
/// How a design arranges its parts
pub const ARRANGEMENTS: u64 = 178;
/// The list of all solids
pub const SOLIDS: u64 = 191;
const HISTORY: u64 = 193;
const STATES: u64 = 195;
const STATES_LEFT: u64 = 196;
const FINAL: u64 = 197;
/// The table of places and counters
pub const CONTEXT: u64 = 198;
/// The records of all steps
pub const OWNED: u64 = 199;
/// These records, each after those that it needs
pub const ORDERED: u64 = 200;
/// Which record needs which
pub const NEEDS: u64 = 201;
/// The lasting numbers of the steps
pub const IDENTITIES: u64 = 203;
/// The origin as a step
pub const ORIGIN: u64 = 205;
/// When the origin was made
pub const ORIGIN_TIME: u64 = 206;
/// The steps in their order
pub const TIMELINE: u64 = 207;
/// Where the component stood after each step
pub const PLACES: u64 = 208;

/// What each of these records is, by the first group of the name of its kind
const KINDS: [(u64, &str); 32] = [
    (COMPONENT, "E03784ED"),
    (COMPONENTS, "BC84911E"),
    (CHILDREN, "904F885E"),
    (SHOWN, "CD57BC48"),
    (SKETCHES, "5275CBA4"),
    (RELATIONS, "596C8B98"),
    (RELATION_GROUPS, "AC202226"),
    (SIZES, "B0556F58"),
    (SHOWN_ITEMS, "372234A0"),
    (SKETCH_LIST, "0C5DAB90"),
    (PLANES, "F670456D"),
    (VIEW, "7E84430B"),
    (SCENE, "074F9459"),
    (OCCURRENCE, "CE2913AA"),
    (OCCURRENCES, "D50DCC35"),
    (PART_NUMBERS, "B4CDE096"),
    (ARRANGEMENTS, "60F93DE2"),
    (SOLIDS, "A2EDAFD4"),
    (HISTORY, "CD57BC48"),
    (STATES, "40DCC3F4"),
    (STATES_LEFT, "E55D0457"),
    (FINAL, "74CA4562"),
    (CONTEXT, "C3423E04"),
    (OWNED, "3A6D1E62"),
    (ORDERED, "B65B5682"),
    (NEEDS, "B13113CC"),
    (IDENTITIES, "5D89B935"),
    (ORIGIN, "5D15E992"),
    (ORIGIN_TIME, "6CCF41D5"),
    (TIMELINE, "2F4C1849"),
    (POINT, "0E18EEF2"),
    (PLACES, "549FBB80"),
];

/// Checks that a design has the records under their numbers
pub fn check(segment: &Segment) -> Result<()> {
    for (id, kind) in KINDS {
        let found = renumber::group(&segment.type_of(segment.get(id)?).guid);
        ensure!(found == kind, "record {id} is a {found} and not a {kind}");
    }
    Ok(())
}

/// The last of the numbers that belong to the component and its lists
const LAST: u64 = PLACES;

/// The views of the solid that a design starts with
const VIEWS: [u64; 5] = [187, 188, 189, 190, 192];

/// Takes the only solid and all steps out of a design. Only the sizes with these names stay
pub fn empty(segment: &mut Segment, keep: &BTreeSet<String>) -> Result<()> {
    check(segment)?;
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
    let all = segment.records().iter().map(|record| record.id);
    let gone = all.filter(|id| VIEWS.contains(id) || (*id > LAST && !kept.contains(id)));
    let gone: BTreeSet<u64> = gone.collect();

    let (id, mut timeline): (_, Timeline) = Table::of(segment)?;
    timeline.items().clear();
    timeline.put(segment, id)?;
    let (id, mut owned): (_, Owned) = Table::of(segment)?;
    *owned.records() = vec![ORIGIN];
    owned.put(segment, id)?;
    let (id, mut ordered): (_, Ordered) = Table::of(segment)?;
    *ordered.records() = vec![ORIGIN];
    ordered.put(segment, id)?;
    let (id, mut needs): (_, Needs) = Table::of(segment)?;
    needs.take();
    needs.put(segment, id)?;
    let (id, mut identities): (_, Identities) = Table::of(segment)?;
    identities.take();
    identities.put(segment, id)?;
    let (id, mut context): (_, Context) = Table::of(segment)?;
    context.clear()?;
    context.put(segment, id)?;
    without_solids(segment)?;

    let sizes: Vec<_> = kept.iter().copied().collect();
    let last = u32::try_from(sizes.len())?;
    for (id, ordinal) in kept.into_iter().zip(1..) {
        let mut size = Parameter::read(segment, id)?;
        size.ordinal = ordinal;
        segment.get_mut(id)?.body = size.encode()?;
    }
    names::replace(segment, &sizes, last)?;
    names::fill(segment)?;
    segment.remove(&gone);
    ensure_none_named(segment, &gone)?;
    with_newer_occurrence(segment)
}

/// The occurrence of the design, and a type that it extends
const OCCURRENCE_BASE: &str = "D4CBC599-0FFB-4d32-BF14-A7F0AFA25013";
const NEWER_OCCURRENCE: u32 = 11;

/// Occurrences in a design are only known in a newer version than the format library writes. It
/// says whether there is a place, where the older one says nothing
fn with_newer_occurrence(segment: &mut Segment) -> Result<()> {
    segment.set_version(OCCURRENCE_BASE, NEWER_OCCURRENCE)?;
    let root = segment.get_mut(OCCURRENCE)?;
    let mut r = Reader::new(&root.body);
    r.take(4)?;
    ensure!(r.ascii()? == "rootInstance", "this is not the root");
    r.take(5)?;
    ensure!(r.reference()? == Some(COMPONENT), "the root is of nothing");
    r.take(4 + 5 + 6)?;
    let at = r.position();
    r.utf16()?;
    root.body.insert(at, 1);
    Ok(())
}

/// Brings the lists of solids and sketches into the form of a component that has none
fn without_solids(segment: &mut Segment) -> Result<()> {
    let mut shown = |id: u64, solids: u64, items: Option<u64>| {
        let mut out = Writer::default();
        out.zeros(11 + 4 + 4).u8(1).null().reference(solids).u8(1);
        match items {
            Some(items) => out.reference(items).u8(0),
            None => out.zeros(2),
        };
        out.u32(0).reference(COMPONENT);
        segment.get_mut(id)?.replace(out.0)
    };
    shown(SHOWN, FINAL, Some(SHOWN_ITEMS))?;
    shown(HISTORY, STATES, None)?;

    let mut out = Writer::default();
    out.zeros(10).reference(STATES_LEFT).u32(0);
    out.reference(HISTORY).u8(0).u32(0);
    segment.get_mut(STATES)?.replace(out.0)?;
    let mut out = Writer::default();
    out.zeros(10).u32(0).reference(SHOWN).u8(0).u32(0);
    segment.get_mut(FINAL)?.replace(out.0)?;

    let sketches = segment.get_mut(SKETCHES)?;
    let mut r = Reader::new(&sketches.body);
    // the next free number of a curve stays
    r.take(10 + 4)?;
    r.ascii()?;
    r.ascii()?;
    r.u64()?;
    let mut out = Writer(sketches.body[..r.position()].to_vec());
    out.u32(0).u32(0).raw(&[1, 1]).reference(SKETCH_LIST);
    out.u8(0).u32(0).reference(COMPONENT);
    sketches.replace(out.0)?;

    let solids = segment.get_mut(SOLIDS)?;
    solids.replace(list_with(&solids.body, SOLID_LIST, |ids| ids.clear())?)
}

/// Where the list of all components states how many there are beside the design, and starts
pub const COMPONENT_COUNT: usize = 4 + 4 + 14 + 2;
pub const COMPONENT_LIST: usize = COMPONENT_COUNT + 8 + 4 + 14;
/// Where the list of the occurrences in a component starts
pub const CHILD_LIST: usize = 26;
/// Where the list of all occurrences starts
pub const OCCURRENCE_LIST: usize = 4 + 4 + 22 + 2 + 4 + 22;
/// Where the lists of relations and of their groups state how many they have, and start
pub const RELATION_LIST: [usize; 2] = [14, 20];
pub const GROUP_LIST: [usize; 2] = [10, 15];
/// Where the list of all solids starts
pub const SOLID_LIST: usize = 34;

/// Changes a list of references that starts at a place
pub fn list_with(body: &[u8], at: usize, change: impl FnOnce(&mut Vec<u64>)) -> Result<Vec<u8>> {
    let mut r = Reader::at(body, at);
    let ids = (0..r.count(11)?).map(|_| r.reference()?.ok_or_eyre("a list has a gap"));
    let mut ids = ids.collect::<Result<Vec<_>>>()?;
    change(&mut ids);
    let mut out = Writer(body[..at].to_vec());
    out.count(ids.len())?;
    for id in ids {
        out.reference(id);
    }
    out.raw(r.rest());
    Ok(out.0)
}

/// Takes the solids of the only component out of an archive
pub fn without_blobs(package: &mut Package) {
    package.members.retain(|member| !is_solid(&member.name));
}

/// Whether a member of an archive holds a solid
pub fn is_solid(name: &str) -> bool {
    name.contains("Breps.BlobParts/") && (name.ends_with(".smb") || name.ends_with(".smbh"))
}

/// Checks that nothing refers to records that are gone
pub fn ensure_none_named(segment: &Segment, gone: &BTreeSet<u64>) -> Result<()> {
    for record in segment.records() {
        if let Some(id) = named(record, gone) {
            // flags can look like a reference to one of the first records, which always stay
            eyre::bail!("record {} still names {id}", record.id);
        }
    }
    Ok(())
}

fn named(record: &Record, gone: &BTreeSet<u64>) -> Option<u64> {
    let ids = record.body.windows(11).filter_map(|bytes| {
        let mut r = Reader::new(bytes);
        r.reference().ok().flatten()
    });
    let mut ids = ids.filter(|id| gone.contains(id));
    ids.next()
}
