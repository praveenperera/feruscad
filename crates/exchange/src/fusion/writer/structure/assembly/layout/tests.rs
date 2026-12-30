//! A record that does not fit its layout in any way is an error

use super::super::super::segment::Type;
use super::test_support::{kind, segment};
use super::*;

/// The error of reading record 256 of a design
fn error(segment: &Segment) -> Result<String> {
    let design = Design::of(segment)?;
    let error = design.read(256).err();
    Ok(format!("{:#}", error.ok_or_eyre("the record fits")?))
}

fn whole(of: u64) -> Vec<u8> {
    let mut out = Writer::default();
    out.zeros(10).u64(of);
    out.0
}

#[test]
fn a_record_is_read_to_its_last_byte() -> Result<()> {
    let mut long = whole(512);
    long.push(0);
    let mut short = whole(512);
    short.pop();
    let mut filled = whole(512);
    filled[9] = 1;
    for (body, wanted) in [
        (long, "at byte 18: 1 bytes are left"),
        (short, "at byte 10: the bytes end too early"),
        (filled, "blank bytes hold [0, 0, 0, 0, 0, 0, 0, 0, 0, 1]"),
    ] {
        let segment = segment(vec![
            (256, "whole", body, None),
            (512, "origin-point", vec![], None),
        ])?;
        let error = error(&segment)?;
        assert!(error.contains("the whole 256 has another form"), "{error}");
        assert!(error.contains(wanted), "{error}");
    }
    Ok(())
}

#[test]
fn a_record_only_names_kinds_that_its_layout_lists() -> Result<()> {
    let listed = segment(vec![
        (256, "whole", whole(512), None),
        (512, "origin-point", vec![], None),
    ])?;
    let names: Vec<u64> = Design::of(&listed)?.read(256)?.names().collect();
    assert_eq!(names, [512]);

    let unlisted = segment(vec![
        (256, "whole", whole(512), None),
        (512, "wrapper", vec![], None),
    ])?;
    let wanted = "at byte 18: no layout lets it name the wrapper 512";
    assert!(error(&unlisted)?.ends_with(wanted));

    let missing = segment(vec![(256, "whole", whole(512), None)])?;
    assert!(error(&missing)?.ends_with("there is no record 512"));
    Ok(())
}

#[test]
fn a_kind_without_layout_is_refused() -> Result<()> {
    let known = kind("whole")?;
    let newer = Type {
        version: known.version + 1,
        ..known.clone()
    };
    let other = Type {
        guid: "11111111-2222-3333-4444-555555555555".to_owned(),
        ..known
    };
    for own in [newer, other] {
        let mut segment = segment(vec![(512, "origin-point", vec![], None)])?;
        segment.add(256, &own, whole(512), None)?;
        let (guid, version) = (&own.guid, own.version);
        let wanted = format!("record 256 is a {guid} in version {version}, which has no layout");
        assert_eq!(error(&segment)?, wanted);
        // a reference to such a record is no better
        let mut pointer = Writer::default();
        pointer.zeros(9 + 1).reference(256).u8(0);
        segment.add(769, &kind("pointer")?, pointer.0, None)?;
        let error = Design::of(&segment)?.read(769).err();
        let error = format!("{:#}", error.ok_or_eyre("the record fits")?);
        assert!(error.ends_with(&wanted), "{error}");
    }
    // a kind that parts do not have is known by its name alone
    let segment = segment(vec![(256, "joint", vec![], None)])?;
    assert_eq!(error(&segment)?, "no layout tells what the joint 256 holds");
    Ok(())
}

fn planes() -> Vec<u8> {
    let mut out = Writer::default();
    out.zeros(10).u8(1).zeros(3 + 12).reference(512);
    out.0
}

#[test]
fn a_second_header_stands_where_the_layout_says() -> Result<()> {
    let with = |second| {
        segment(vec![
            (256, "planes", planes(), second),
            (512, "component", vec![], None),
        ])
    };
    let good = with(Some(14))?;
    let names: Vec<u64> = Design::of(&good)?.read(256)?.names().collect();
    assert_eq!(names, [512]);
    let wanted = "at byte 14: the second header is at another place";
    assert!(error(&with(Some(15))?)?.ends_with(wanted));
    assert!(error(&with(None)?)?.ends_with(wanted));

    let extra = segment(vec![
        (256, "whole", whole(512), Some(18)),
        (512, "origin-point", vec![], None),
    ])?;
    assert!(error(&extra)?.ends_with("11 bytes are left"));
    Ok(())
}

fn components(count: u32, list: &[u64]) -> Result<Vec<u8>> {
    let mut out = Writer::default();
    out.zeros(4).ascii("own")?.zeros(2).u32(count);
    out.zeros(4).ascii("all")?.count(list.len())?;
    for &id in list {
        out.reference(id);
    }
    out.u8(0);
    Ok(out.0)
}

#[test]
fn fields_change_by_their_names() -> Result<()> {
    let mut segment = segment(vec![
        (256, "components", components(0, &[512])?, None),
        (512, "component", vec![], None),
        (769, "component", vec![], None),
        (770, "wrapper", vec![], None),
    ])?;
    let new = [("list", New::List(&[512, 769])), ("count", New::Word(1))];
    set(&mut segment, 256, &new)?;
    assert_eq!(segment.get(256)?.body, components(1, &[512, 769])?);

    let before = segment.get(256)?.clone();
    for (new, wanted) in [
        (("other", New::Word(1)), "record 256 has no other"),
        (
            ("count", New::Text("1")),
            "count is Word(1) and cannot be Text(\"1\")",
        ),
        (
            ("list", New::List(&[770])),
            "no layout lets it name the wrapper 770",
        ),
    ] {
        let error = set(&mut segment, 256, &[new]).err();
        let error = format!("{:#}", error.ok_or_eyre("the change fits")?);
        assert!(error.ends_with(wanted), "{error}");
        assert_eq!(*segment.get(256)?, before);
    }
    Ok(())
}

#[test]
fn a_second_header_moves_with_the_values_before_it() -> Result<()> {
    let segment = segment(vec![(512, "planes", planes(), Some(14))])?;
    let mut own = segment.get(512)?.clone();
    own.body.splice(25..25, [7, 7]);
    let read = Read {
        record: &own,
        found: vec![],
    };
    let (body, second) = read.changed(vec![(0..2, vec![1, 2, 3]), (25..27, vec![])])?;
    assert_eq!(second, Some(15));
    assert_eq!(body.len(), own.body.len() + 1 - 2);
    assert_eq!(body[15..26], own.body[14..25]);
    let met = read.changed(vec![(0..4, vec![]), (2..5, vec![])]);
    assert_eq!(met.unwrap_err().to_string(), "two changes of a record meet");
    Ok(())
}
