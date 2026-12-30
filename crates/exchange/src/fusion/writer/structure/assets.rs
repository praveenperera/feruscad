//! The material, the appearance and the lights that the format library names in every design
//!
//! `cadmpeg` 0.7.17 has no field for them. It writes the constants `MATERIAL` and `MATERIAL_LIBRARY`
//! (`design/roster/component.rs`), `APPEARANCE` and `APPEARANCE_LIBRARY` (`design/roster/bodies.rs`)
//! and the lights `Sharp Highlights` and `Studio1` (`design/roster/views.rs`). They would say that a
//! part is made of a material that nobody chose, so this module puts neutral names of the same length
//! in their places. It reads each record up to the place of the name, and fails when the library
//! writes anything else there. No other text of a file is looked at

use eyre::{Result, WrapErr, ensure};

use super::bytes::{Reader, Writer};
use super::segment::{HEADER, Record, Segment};

/// The record of the component, which gives the material of new bodies
const COMPONENT: &str = "E03784ED-5E19-4E14-B9F2-3B07017018CD";
/// The records that say how a body looks
const BODY: &str = "D3937028-C20C-4E65-B010-94AD418A5C20";
/// The record of the lights
const LIGHTS: &str = "d9554b4f-2333-42c2-9495-2148d96f7437";

/// Where the component states the number of its material, as a text
const MATERIAL: usize = 503 - HEADER;
/// Where the lights state their name and the picture around the part
const LIGHTS_NAME: usize = 21 - HEADER;
const SURROUNDINGS: usize = 148 - HEADER;

/// A name of the library and the one that replaces it
type Swap = [&'static str; 2];

const NOBODY: &str = "00000000-0000-0000-0000-000000000000";
const MATERIAL_LIBRARY: Swap = ["C1EEA57C-3F56-45FC-B8CB-A9EC46A9994C", NOBODY];
const MATERIAL_NAME: Swap = ["PrismMaterial-022", "FerusCAD-Unstated"];
const LOOK_LIBRARY: Swap = ["BA5EE55E-9982-449B-9D66-9F036540E140", NOBODY];
const LOOK_NAME: Swap = ["PrismOpaque", "FerusOpaque"];
const LIGHTS_TITLE: Swap = ["Sharp Highlights", "FerusCAD Neutral"];
const SURROUNDINGS_NAME: Swap = ["Studio1", "Default"];

/// A name that has to be replaced, by the place of its length in the record
type Place = (usize, Swap);

/// Replaces the names of the library in the component, in all bodies and in the lights. Each design
/// has one component, one set of lights and at least one body
pub fn neutralize(segment: &mut Segment) -> Result<()> {
    segment.only(COMPONENT)?;
    segment.only(LIGHTS)?;
    ensure!(
        !segment.all_of(BODY).is_empty(),
        "no body says how it looks"
    );
    for (kind, places) in [
        (COMPONENT, component as fn(&Record) -> Result<Vec<Place>>),
        (BODY, body),
        (LIGHTS, lights),
    ] {
        let found = segment.all_of(kind).into_iter();
        let found = found.map(|own| Ok((own.id, places(own)?)));
        for (id, places) in found.collect::<Result<Vec<_>>>()? {
            for (at, swap) in places {
                replace(&mut segment.get_mut(id)?.body, at, swap)
                    .wrap_err_with(|| format!("record {id} of the type {kind}"))?;
            }
        }
    }
    Ok(())
}

fn replace(body: &mut [u8], at: usize, [old, new]: Swap) -> Result<()> {
    let found = Reader::at(body, at).utf16()?;
    ensure!(
        found == old,
        "the format library names {found:?} and not {old:?}"
    );
    let mut own = Writer::default();
    own.utf16(new)?;
    let length = 4 + 2 * old.encode_utf16().count();
    ensure!(own.0.len() == length, "{new:?} is not as long as {old:?}");
    body[at..at + length].copy_from_slice(&own.0);
    Ok(())
}

/// A number, a library and a name follow each other wherever something is used
fn used(r: &mut Reader<'_>, library: Swap, name: Swap) -> Result<[Place; 2]> {
    r.utf16()?;
    let first = r.position();
    r.utf16()?;
    ensure!(
        r.u32()? == 0,
        "a value stands before the name of a material"
    );
    let second = r.position();
    r.utf16()?;
    Ok([(first, library), (second, name)])
}

fn component(record: &Record) -> Result<Vec<Place>> {
    let mut r = Reader::at(&record.body, MATERIAL);
    Ok(used(&mut r, MATERIAL_LIBRARY, MATERIAL_NAME)?.to_vec())
}

fn lights(_: &Record) -> Result<Vec<Place>> {
    Ok(vec![
        (LIGHTS_NAME, LIGHTS_TITLE),
        (SURROUNDINGS, SURROUNDINGS_NAME),
    ])
}

/// Everything in the record of a body, from its first value to its last one
fn body(record: &Record) -> Result<Vec<Place>> {
    const LINK: usize = 11;
    let mut r = Reader::new(&record.body);
    ensure!(r.take(9)? == [0; 9], "a body has another start");
    if r.u8()? == 1 {
        // the other record of the same body
        ensure!(r.u32()? == 1, "a body has more than one property");
        r.ascii()?;
        r.ascii()?;
        r.take(LINK)?;
    }
    r.utf16()?;
    // the kind of the body, then its mass and its middle
    r.take(4 + 12 * 8)?;
    r.utf16()?;
    r.take(2 * 8 + 4 + 1 + 4 + 4 + 2 + 4 * 8 + 4 + 10)?;
    r.utf16()?;
    r.take(LINK)?;
    let mut places = used(&mut r, MATERIAL_LIBRARY, MATERIAL_NAME)?.to_vec();
    // the owner, the part of the scene and a color
    r.take(LINK + 1 + LINK + 4 + 4 * 4 + LINK + 1)?;
    places.extend(used(&mut r, LOOK_LIBRARY, LOOK_NAME)?);
    r.take(4 + 4 + 1 + 4 + LINK)?;
    ensure!(r.left() == 0, "values follow the look of a body");
    Ok(places)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_expected_name_is_replaced() {
        let text = |own: &str| {
            let mut out = Writer::default();
            out.utf16("a user names a body PrismOpaque").unwrap();
            let at = out.0.len();
            out.utf16(own).unwrap();
            (out.0, at)
        };
        let (mut body, at) = text("PrismOpaque");
        let before = body[..at].to_vec();
        replace(&mut body, at, LOOK_NAME).unwrap();
        assert_eq!(body[..at], before, "the name of the user stays");
        assert_eq!(Reader::at(&body, at).utf16().unwrap(), "FerusOpaque");
        // a library that names another look, or a second pass over the same record
        for own in ["PrismGlossy", "FerusOpaque"] {
            let (mut body, at) = text(own);
            let before = body.clone();
            assert!(replace(&mut body, at, LOOK_NAME).is_err());
            assert_eq!(body, before);
        }
    }

    #[test]
    fn names_keep_their_lengths() {
        for [old, new] in [
            MATERIAL_LIBRARY,
            MATERIAL_NAME,
            LOOK_LIBRARY,
            LOOK_NAME,
            LIGHTS_TITLE,
            SURROUNDINGS_NAME,
        ] {
            assert_eq!(old.len(), new.len());
        }
    }
}
