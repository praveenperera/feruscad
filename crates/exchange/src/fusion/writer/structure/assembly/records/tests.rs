//! The records of joints against ones that Fusion wrote, so that a reader and a writer with the same
//! mistake cannot agree with each other

use std::collections::BTreeMap;

use super::super::super::super::joint::Freedom;
use super::motion::{Connector, Kept, Partner};
use super::*;

/// The bytes of all records by their names
fn native() -> Result<BTreeMap<&'static str, Vec<u8>>> {
    let lines = include_str!("native.txt").lines();
    let records = lines.filter(|line| !line.starts_with('#')).map(|line| {
        let (name, digits) = line.split_once(' ').ok_or_eyre("a record has no bytes")?;
        let (pairs, []) = digits.as_bytes().as_chunks::<2>() else {
            bail!("{name} ends within a byte");
        };
        let bytes = pairs.iter().map(|pair| {
            let text = std::str::from_utf8(pair)?;
            Ok(u8::from_str_radix(text, 16)?)
        });
        Ok((name, bytes.collect::<Result<_>>()?))
    });
    records.collect()
}

/// A place that only moves, in cm
fn moved(x: f64, y: f64) -> Pose {
    let mut at = STILL;
    at[0][3] = x;
    at[1][3] = y;
    at
}

/// The roots that both files have in the table of components and in the design
const LINKS: [u64; 2] = [2, 3];

#[test]
fn tables_of_places_are_those_of_fusion() -> Result<()> {
    let native = native()?;
    for (name, number, after, uses) in [
        ("design_poses", None, vec![], vec![502]),
        ("still_poses", Some(1), vec![(262, STILL)], vec![]),
        ("moved_poses", Some(2), vec![(405, moved(5.0, 0.0))], vec![]),
    ] {
        let body = &native[name];
        let read = read_poses(body)?;
        let way = Way {
            number,
            links: LINKS,
        };
        assert_eq!(
            (read.way, &read.after, &read.uses),
            (way, &after, &uses),
            "{name}"
        );
        assert_eq!(
            poses(number, &after, LINKS, &uses)?.values.0,
            *body,
            "{name}"
        );
    }
    let used = read_poses(&native["used_poses"])?;
    assert_eq!((used.way.number, used.uses.len()), (Some(1), 1));
    let [(step, at)] = used.after[..] else {
        bail!("an occurrence was placed {} times", used.after.len());
    };
    assert_eq!((step, at[0][3], at[1][3]), (260, 5.0, 2.0));
    Ok(())
}

#[test]
fn a_relation_and_its_group_are_those_of_fusion() -> Result<()> {
    let native = native()?;
    let body = &native["relation"];
    let read = motion::read(RELATION, body)?;
    assert_eq!((read.freedom, read.ordinal), (Freedom::Rigid, 1));
    assert_eq!(read.numbers, [Some(2), Some(1)]);
    assert_eq!(read.occurrences, [255, 398]);
    assert_eq!(read.rests, [moved(-5.0, 0.0), STILL]);

    let kept = Kept {
        freedom: read.freedom,
        ordinal: read.ordinal,
        links: LINKS,
    };
    let side = |occurrence, number: u32, rest| Connector {
        partner: Some(Partner {
            occurrence,
            number,
            run: 2,
        }),
        rest,
    };
    let sides = [side(398, 2, read.rests[0]), side(255, 1, read.rests[1])];
    let written = motion::relation(488, kept, &sides, 12)?;
    assert_eq!(written.values.0, *body);
    let written = motion::relation_group(488, kept, &[], 13)?;
    assert_eq!(written.values.0, native["relation_group"]);
    Ok(())
}

/// The frame of this joint has its z along x of its component
#[test]
fn the_joint_of_a_turned_part_reads_as_fusion_wrote_it() -> Result<()> {
    let native = native()?;
    let joint = read_joint(&native["tilted_joint"])?;
    let relation = motion::read(RELATION, &native["tilted_relation"])?;
    let sizes = Sizes {
        tilts: None,
        angle: 742,
        shift: [745, 748, 751],
    };
    assert_eq!(joint.sizes, sizes);
    assert_eq!(joint.relation, 690);
    assert_eq!((relation.freedom, relation.ordinal), (Freedom::Rigid, 1));
    assert_eq!(joint.frames, relation.rests);
    let [turned, still] = joint.frames;
    assert_eq!(still, STILL);
    let wanted = [
        [0.0, 0.0, 1.0, 1.0],
        [0.0, -1.0, 0.0, 0.5],
        [1.0, 0.0, 0.0, 0.5],
        [0.0, 0.0, 0.0, 1.0],
    ];
    for (own, wanted) in turned.iter().flatten().zip(wanted.iter().flatten()) {
        assert!((own - wanted).abs() < 1e-12, "{turned:?}");
    }
    Ok(())
}

/// The mistake that made Fusion 2707.1.38 fail with "Occurrence Path to joint is corrupted"
#[test]
fn a_byte_after_the_reference_of_a_way_is_refused() -> Result<()> {
    let native = native()?;
    let mut body = native["moved_poses"].clone();
    // the way starts after the blank bytes, no uses and a 0, and has a number and a reference
    let at = 14 + 4 + 4 + (1 + 4 + 4) + (1 + 8 + 2 + 4);
    assert_eq!(body[at - 6..=at], [0, 1, 1, 0, 0, 0, 1]);
    body.insert(at, 0);
    let error = read_poses(&body).unwrap_err().to_string();
    assert_eq!(error, "the way to an occurrence starts nowhere");
    Ok(())
}
