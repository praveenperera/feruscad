//! One more parameter in a part gives all records after it other numbers. The writer of parts and
//! this module have to agree on them

use std::collections::BTreeSet;

use eyre::{OptionExt, Result, ensure};

use super::super::super::super::formula;
use super::super::super::super::recipe::Recipe;
use super::super::super::bytes::Reader;
use super::super::super::segment::{Record, Segment};
use super::super::base::test_support::{design, recipe};
use super::super::layout::test_support::segment;
use super::*;

/// How many parameters the second file has more
const MORE: u64 = 3;

/// A number that is too high to be anything else in a record
const FAR: u64 = 0x5a5a_0000;

/// The records from `first` on with numbers that grew by `by`. The numbers below `low` are 0, as they
/// do not follow the parameters. A size also has a place in the list of all sizes, which is 0 too
fn changed(of: &Segment, first: u64, by: u64, low: u64) -> Result<Vec<(&'static str, Vec<u8>)>> {
    let design = Design::of(of)?;
    let by = Shift {
        records: by,
        steps: 0,
    };
    let own = of.records().iter().filter(|own| own.id >= first);
    own.map(|own| {
        let mut body = moved(&design, own.id, by)?.body;
        for at in 0..body.len().saturating_sub(7) {
            let number = Reader::at(&body, at).u64()?;
            if (FAR..low).contains(&number) {
                body[at..at + 8].fill(0);
            }
        }
        let kind = design.name(own.id)?;
        if ["owner", "count-owner"].contains(&kind) {
            let at = design.read(own.id)?.start("ordinal")?;
            body[at..at + 4].fill(0);
        }
        Ok((kind, body))
    })
    .collect()
}

/// Compares the records of a part with those of the part with more parameters. Returns their kinds
fn compare(recipe: &Recipe) -> Result<BTreeSet<&'static str>> {
    let first = design(recipe)?;
    let mut larger = recipe.clone();
    for number in 0..MORE {
        let one = formula::Formula::amount(1.0, formula::Kind::Length)?;
        larger.add_size(&format!("further_{number}"), one)?;
    }
    let second = design(&larger)?;
    ensure!(first.next() + MORE == second.next());

    let kind = |of: &Segment, own: &Record| of.type_of(own).guid.clone();
    let pairs = first.records().iter().zip(second.records());
    let mut others = pairs.filter(|(a, b)| kind(&first, a) != kind(&second, b));
    let start = others.next().ok_or_eyre("no number changes")?.0.id;
    let low = FAR + start + MORE;
    let own = changed(&first, start, FAR + MORE, low)?;
    let wanted = changed(&second, start + MORE, FAR, low)?;
    ensure!(own.len() == wanted.len());
    for ((kind, own), (other, wanted)) in own.iter().zip(&wanted) {
        // the next module names the sizes of a part anew
        let is_size = *kind == "parameter";
        ensure!(kind == other && (is_size || own == wanted), "{kind}");
    }
    Ok(own.into_iter().map(|own| own.0).collect())
}

#[test]
fn numbers_change_as_the_writer_of_parts_changes_them() -> Result<()> {
    let mut seen = BTreeSet::new();
    for part in ["plate", "gear"] {
        seen.append(&mut compare(&recipe(part)?)?);
    }
    for kind in [
        "group",
        "region",
        "hole",
        "combine",
        "spread",
        "sketch-point",
    ] {
        ensure!(seen.contains(kind), "no record of kind {kind}");
    }
    Ok(())
}

/// Records whose numbers have the low bytes 0, 1, 2 and 3, which flags and counts have too
fn low_bytes() -> Result<Segment> {
    let mut pointer = Writer::default();
    pointer.zeros(9 + 1).reference(512).u8(0);
    let mut whole = Writer::default();
    whole.zeros(10).u64(769);
    let mut view = Writer::default();
    view.zeros(10).u8(1).zeros(4 + 9);
    view.u32(1).reference(2).reference(1027);
    let mut identities = Writer::default();
    identities
        .zeros(10)
        .u32(1)
        .u64(258)
        .u32(2)
        .u64(256)
        .u64(512);
    identities.u32(1).u64(769).u64(258).zeros(4).reference(513);
    segment(vec![
        (2, "scene", vec![], None),
        (256, "pointer", pointer.0, None),
        (258, "sketch", vec![], None),
        (512, "whole", whole.0, None),
        (513, "context", vec![], None),
        (769, "origin-point", vec![], None),
        (1024, "identities", identities.0, None),
        (1026, "view", view.0, Some(15)),
        (1027, "component", vec![], None),
    ])
}

const BY: Shift = Shift {
    records: 1000,
    steps: 7,
};

#[test]
fn a_number_with_the_bytes_of_flags_is_still_a_number() -> Result<()> {
    let segment = low_bytes()?;
    let design = Design::of(&segment)?;

    let mut pointer = Writer::default();
    pointer.zeros(9 + 1).reference(1512).u8(0);
    let mut whole = Writer::default();
    whole.zeros(10).u64(1769);
    let mut view = Writer::default();
    view.zeros(10).u8(1).zeros(4 + 9);
    // all designs have the scene under the same number
    view.u32(1).reference(2).reference(2027);
    let mut identities = Writer::default();
    identities
        .zeros(10)
        .u32(1)
        .u64(1258)
        .u32(2)
        .u64(263)
        .u64(519);
    identities
        .u32(1)
        .u64(776)
        .u64(1258)
        .zeros(4)
        .reference(1513);
    for (id, wanted, second) in [
        (256, pointer, None),
        (512, whole, None),
        (1024, identities, None),
        (1026, view, Some(15)),
    ] {
        let own = moved(&design, id, BY)?;
        ensure!((own.body, own.second) == (wanted.0, second), "record {id}");
    }
    Ok(())
}

#[test]
fn a_record_of_the_whole_design_alone_has_no_new_number() -> Result<()> {
    let mut children = Writer::default();
    children.zeros(10).u8(1).u64(5).raw(&[0, 1]).u32(1).u8(0);
    children.u32(1).reference(512).reference(256);
    let segment = segment(vec![
        (256, "component", vec![], None),
        (512, "occurrence", vec![], None),
        (769, "children", children.0, None),
    ])?;
    let error = moved(&Design::of(&segment)?, 769, BY).unwrap_err();
    assert_eq!(
        error.to_string(),
        "record 769 names the occurrence 512, which a component does not have"
    );
    Ok(())
}
