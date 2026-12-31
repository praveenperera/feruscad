//! The host records are found in what the writer of parts makes

use super::super::super::segment::HEADER;
use super::super::renumber::{Shift, moved};
use super::test_support::{design, recipe};
use super::*;
use eyre::OptionExt;

fn host(segment: &Segment) -> Result<Host> {
    Host::of(&Design::of(segment)?)
}

fn plate() -> Result<Segment> {
    design(&recipe("plate")?)
}

/// Adds a record like another one
fn twice(segment: &mut Segment, id: u64) -> Result<()> {
    let record = segment.get(id)?.clone();
    let kind = segment.type_of(&record).clone();
    let inner = segment.inner(&record)?.cloned();
    let mut body = record.body;
    if let Some(at) = record.paired {
        body.drain(at..at + HEADER);
    }
    let other = segment.reserve();
    segment.add(other, &kind, body, inner.as_ref().zip(record.paired))
}

#[test]
fn host_records_are_found_by_their_kinds() -> Result<()> {
    let own = host(&plate()?)?;
    // the numbers that the format library gives them today
    assert_eq!([own.component, own.components, own.children], [3, 4, 6]);
    assert_eq!([own.relations, own.relation_groups], [13, 14]);
    assert_eq!([own.planes, own.datums.point], [23, 25]);
    assert_eq!(own.datums.axes, [26, 27]);
    assert_eq!([own.view, own.scene], [41, 42]);
    assert_eq!([own.occurrence, own.occurrences], [43, 44]);
    assert_eq!([own.solids, own.origin, own.places], [191, 205, 208]);
    let Tables {
        context,
        owned,
        ordered,
        needs,
        identities,
        timeline,
    } = own.tables;
    assert_eq!([context, owned, ordered], [198, 199, 200]);
    assert_eq!([needs, identities, timeline], [201, 203, 207]);
    Ok(())
}

#[test]
fn a_design_without_a_host_record_or_with_two_is_refused() -> Result<()> {
    let whole = plate()?;
    let own = host(&whole)?;
    let design = Design::of(&whole)?;
    let numbers = design.only("part-numbers")?;
    for (id, name) in [
        (numbers, "part-numbers"),
        (own.components, "components"),
        (own.occurrences, "occurrences"),
        (own.scene, "scene"),
        (own.solids, "solids"),
    ] {
        let mut two = whole.clone();
        twice(&mut two, id)?;
        let error = host(&two).unwrap_err().to_string();
        assert_eq!(error, format!("2 records of kind {name} and not one"));
        let mut none = whole.clone();
        none.remove(&BTreeSet::from([id]));
        let error = format!("{:#}", host(&none).unwrap_err());
        let is_absent = error == format!("0 records of kind {name} and not one")
            || error.ends_with(&format!("there is no record {id}"));
        assert!(is_absent, "{error}");
    }
    for id in [own.tables.timeline, own.view, own.origin, own.datums.point] {
        let mut none = whole.clone();
        none.remove(&BTreeSet::from([id]));
        let error = format!("{:#}", host(&none).unwrap_err());
        assert!(
            error.ends_with(&format!("there is no record {id}")),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn a_design_has_at_most_one_list_of_sketches() -> Result<()> {
    let whole = plate()?;
    let list = host(&whole)?.sketches.ok_or_eyre("no list")?;
    let mut two = whole.clone();
    twice(&mut two, list)?;
    let error = host(&two).unwrap_err().to_string();
    assert_eq!(error, "2 records of kind sketches-root and not one");
    let mut none = whole;
    none.remove(&BTreeSet::from([list]));
    assert_eq!(host(&none)?.sketches, None);
    Ok(())
}

#[test]
fn a_design_with_several_components_has_no_host_records() -> Result<()> {
    let mut segment = plate()?;
    let own = host(&segment)?;
    lengthen(&mut segment, own.components, &[own.component])?;
    let design = Design::of(&segment)?;
    let list = design.read(own.components)?;
    assert_eq!(list.links("list")?, [own.component; 2]);
    assert_eq!(list.word("count")?, 1);
    let error = host(&segment).unwrap_err().to_string();
    assert_eq!(error, "the design has several components");
    Ok(())
}

#[test]
fn the_tables_of_an_added_component_are_found_too() -> Result<()> {
    let mut segment = plate()?;
    let own = host(&segment)?;
    let mut part = segment.clone();
    let none = New::Reference(None);
    let new = [
        ("part-numbers", none),
        ("arrangements", New::List(&[])),
        ("occurrence", none),
    ];
    set(&mut part, own.component, &new)?;
    let new = [("places", New::List(&[]))];
    set(&mut part, own.tables.context, &new)?;

    let by = Shift {
        records: part.next(),
        steps: 0,
    };
    let added = Design::of(&part)?;
    segment.skip_to(2 * part.next());
    for record in part.records() {
        if added.place(record.id)? == Place::Component {
            let new = moved(&added, record.id, by)?;
            let second = part.inner(record)?.zip(new.second);
            let kind = part.type_of(record);
            segment.add(by.record(record.id), kind, new.body, second)?;
        }
    }
    let design = Design::of(&segment)?;
    assert_eq!(root(&design)?, own.component);
    let tables = Tables::of(&design, by.record(own.component))?;
    assert_eq!(tables.timeline, by.record(own.tables.timeline));
    assert_eq!(tables.owned, by.record(own.tables.owned));
    assert_eq!(Tables::of(&design, own.component)?.needs, own.tables.needs);
    Ok(())
}

#[test]
fn an_empty_design_keeps_its_host_records_and_some_sizes() -> Result<()> {
    let mut segment = plate()?;
    let own = host(&segment)?;
    empty(&mut segment, &own, &BTreeSet::from(["wide".to_owned()]))?;
    let sizes = parameter::all(&segment)?;
    let names: Vec<_> = sizes.iter().map(|(_, size)| size.name.as_str()).collect();
    assert_eq!(names, ["wide"]);

    let design = Design::of(&segment)?;
    let mut counts = std::collections::BTreeMap::new();
    for id in design.ids() {
        *counts.entry(design.name(id)?).or_insert(0) += 1;
    }
    for (name, count) in [
        ("solid", 0),
        ("node", 0),
        ("sketch", 0),
        ("cut", 0),
        ("component", 1),
        ("origin", 1),
        ("axis", 3),
        ("parameter", 1),
        ("materials", 1),
    ] {
        assert_eq!(counts.get(name).copied().unwrap_or(0), count, "{name}");
    }
    let owned = design.read(own.tables.owned)?.links("list")?;
    assert_eq!(owned, [own.origin]);
    assert!(design.read(own.solids)?.links("list")?.is_empty());
    Ok(())
}
