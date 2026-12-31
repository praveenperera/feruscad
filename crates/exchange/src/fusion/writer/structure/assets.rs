//! Materials, appearances and lighting, which the format library names after items of vendor
//! libraries that no file of ours holds
//!
//! Only a part without a stated material changes. It gets the name that Fusion 2707.1.38 gives such
//! a part itself. With an unknown name, Fusion logs three alerts about an empty asset reference at
//! every save. The name is an identifier, and nothing of the library is in the file

use eyre::{OptionExt, Result, WrapErr, bail, ensure};

use super::bytes::{Reader, Writer};
use super::segment::{HEADER, Segment};

/// The component with its material
const COMPONENT: &str = "E03784ED-5E19-4E14-B9F2-3B07017018CD";

/// How a body looks in a component, with its material and its appearance at the end
const BODY: &str = "D3937028-C20C-4E65-B010-94AD418A5C20";

/// The lighting of the scene
const LIGHTING: &str = "d9554b4f-2333-42c2-9495-2148d96f7437";

/// Where a component states its material, counted from the header
const COMPONENT_MATERIAL: usize = 503;

/// Where the lighting states its name and its surroundings, counted from the header
const LIGHTING_TEXTS: [usize; 2] = [21, 148];

const MATERIAL_LIBRARY: &str = "C1EEA57C-3F56-45FC-B8CB-A9EC46A9994C";
const APPEARANCE_LIBRARY: &str = "BA5EE55E-9982-449B-9D66-9F036540E140";
const NO_LIBRARY: &str = "00000000-0000-0000-0000-000000000000";

/// A name of the format library and what stands for it in our files. Both have the same length, so
/// no later value of the record moves
struct Renamed {
    from: &'static str,
    to: &'static str,
}

/// What the format library writes when the design states no material
const UNSTATED_MATERIAL: Renamed = Renamed {
    from: "PrismMaterial-022",
    to: "PrismMaterial-018",
};

/// What the format library writes when the design states no appearance
const UNSTATED_APPEARANCE: Renamed = Renamed {
    from: "PrismOpaque",
    to: "FerusOpaque",
};

const LIGHTING_NAMES: [Renamed; 2] = [
    Renamed {
        from: "Sharp Highlights",
        to: "FerusCAD Neutral",
    },
    Renamed {
        from: "Studio1",
        to: "Default",
    },
];

/// Replaces a text at a place of a record
fn set_text(body: &mut [u8], at: usize, from: &str, to: &str) -> Result<()> {
    let [mut old, mut new] = [Writer::default(), Writer::default()];
    old.utf16(from)?;
    new.utf16(to)?;
    ensure!(old.0.len() == new.0.len(), "{to} is no longer than {from}");
    let own = body.get_mut(at..at + old.0.len());
    let own = own.ok_or_eyre("a text is out of bounds")?;
    ensure!(*own == old.0, "{from} is not at {at}");
    own.copy_from_slice(&new.0);
    Ok(())
}

/// A material or an appearance: an identity of its own, the library, 0 and the name there
#[derive(Debug, PartialEq, Eq)]
struct Asset {
    library: String,
    library_at: usize,
    name: String,
    name_at: usize,
}

impl Asset {
    fn read(r: &mut Reader) -> Result<Self> {
        ensure!(
            r.utf16()?.len() == NO_LIBRARY.len(),
            "an asset has no identity"
        );
        let library_at = r.position();
        let library = r.utf16()?;
        ensure!(r.u32()? == 0, "an asset has another form");
        let name_at = r.position();
        let name = r.utf16()?;
        Ok(Self {
            library,
            library_at,
            name,
            name_at,
        })
    }

    /// Names the asset of a design that states none after no library. One that a design states stays
    fn neutralize(&self, body: &mut [u8], library: &str, unstated: &Renamed) -> Result<()> {
        ensure!(
            self.library == library,
            "an asset is from the library {}",
            self.library
        );
        if self.name != unstated.from {
            return Ok(());
        }
        set_text(body, self.library_at, library, NO_LIBRARY)?;
        set_text(body, self.name_at, unstated.from, unstated.to)
    }
}

/// The material and the appearance of a body. They follow lists of any length and end the record
fn body_assets(body: &[u8]) -> Result<[Asset; 2]> {
    let mut found = (0..body.len()).filter_map(|start| assets_from(body, start).ok());
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one),
        (None, _) => bail!("a body ends without a material and an appearance"),
        _ => bail!("a body has its material twice"),
    }
}

/// A material and an appearance that go from a place to the end of a record
fn assets_from(body: &[u8], start: usize) -> Result<[Asset; 2]> {
    let mut r = Reader::at(body, start);
    let material = Asset::read(&mut r)?;
    let reference = |r: &mut Reader| r.reference()?.ok_or_eyre("a body leads to nothing");
    reference(&mut r)?;
    ensure!(r.u8()? == 0, "a body has another form");
    reference(&mut r)?;
    ensure!(r.u32()? == 0, "a body has another form");
    // the four parts of its color
    r.take(16)?;
    reference(&mut r)?;
    ensure!(r.u8()? == 1, "a body has no appearance");
    let appearance = Asset::read(&mut r)?;
    ensure!(
        r.u32()? == 0 && r.take(4)? == 1.0_f32.to_le_bytes() && r.u8()? == 1 && r.u32()? == 0,
        "a body has another form"
    );
    reference(&mut r)?;
    ensure!(r.left() == 0, "a body goes on after its appearance");
    Ok([material, appearance])
}

/// Takes the names of vendor libraries out of a segment that the format library wrote
///
/// Fails when a record has another form, or when a library is named anywhere else
pub fn neutralize(segment: &mut Segment) -> Result<()> {
    let ids = |segment: &Segment, guid: &str| -> Vec<u64> {
        let records = segment.records().iter();
        let own = records.filter(|own| segment.type_of(own).guid.eq_ignore_ascii_case(guid));
        own.map(|own| own.id).collect()
    };
    for id in ids(segment, COMPONENT) {
        let body = &mut segment.get_mut(id)?.body;
        let mut r = Reader::at(body, COMPONENT_MATERIAL - HEADER);
        let material = Asset::read(&mut r);
        material
            .and_then(|own| own.neutralize(body, MATERIAL_LIBRARY, &UNSTATED_MATERIAL))
            .wrap_err_with(|| format!("the material of component {id}"))?;
    }
    for id in ids(segment, BODY) {
        let body = &mut segment.get_mut(id)?.body;
        let [material, appearance] =
            body_assets(body).wrap_err_with(|| format!("the look of body {id}"))?;
        material.neutralize(body, MATERIAL_LIBRARY, &UNSTATED_MATERIAL)?;
        appearance.neutralize(body, APPEARANCE_LIBRARY, &UNSTATED_APPEARANCE)?;
    }
    for id in ids(segment, LIGHTING) {
        let body = &mut segment.get_mut(id)?.body;
        for (at, name) in LIGHTING_TEXTS.into_iter().zip(&LIGHTING_NAMES) {
            set_text(body, at - HEADER, name.from, name.to)
                .wrap_err_with(|| format!("lighting {id}"))?;
        }
    }
    check(segment)
}

/// Fails when an unstated asset still names a vendor library
fn check(segment: &Segment) -> Result<()> {
    for (library, unstated) in [
        (MATERIAL_LIBRARY, UNSTATED_MATERIAL),
        (APPEARANCE_LIBRARY, UNSTATED_APPEARANCE),
    ] {
        let mut wanted = Writer::default();
        wanted.utf16(library)?.u32(0).utf16(unstated.from)?;
        let mut records = segment.records().iter();
        let left = records.find(|own| own.body.windows(wanted.0.len()).any(|w| w == wanted.0));
        if let Some(record) = left {
            bail!(
                "record {} of type {} names {} of a vendor library",
                record.id,
                segment.type_of(record).guid,
                unstated.from
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fusion::writer::structure::package::Package;
    use crate::fusion::writer::write_fusion_fixed;
    use feruscad_kernel::{BoxPosition, Placement, block, v3};

    /// The design of a written block
    fn design() -> Result<Segment> {
        let solid = block(v3(4., 3., 2.), BoxPosition::Corner(v3(0., 0., 0.)))?;
        let out = write_fusion_fixed("toy", &solid, Placement::STILL)?;
        Ok(Segment::of(&Package::read(&out.bytes)?, "Design")?.1)
    }

    fn wide(text: &str) -> Result<Vec<u8>> {
        let mut out = Writer::default();
        out.utf16(text)?;
        Ok(out.0)
    }

    /// Puts back all names that the format library writes
    fn named_after_libraries(segment: &mut Segment) -> Result<usize> {
        let assets = [
            (MATERIAL_LIBRARY, UNSTATED_MATERIAL),
            (APPEARANCE_LIBRARY, UNSTATED_APPEARANCE),
        ];
        let mut changes = Vec::new();
        for (library, name) in &assets {
            let text = |library, name| -> Result<_> {
                Ok([wide(library)?, vec![0; 4], wide(name)?].concat())
            };
            changes.push((text(NO_LIBRARY, name.to)?, text(library, name.from)?));
        }
        for name in &LIGHTING_NAMES {
            changes.push((wide(name.to)?, wide(name.from)?));
        }
        let mut count = 0;
        let ids: Vec<_> = segment.records().iter().map(|own| own.id).collect();
        for id in ids {
            let body = &mut segment.get_mut(id)?.body;
            for (now, before) in &changes {
                while let Some(at) = body.windows(now.len()).position(|own| own == now) {
                    body[at..at + now.len()].copy_from_slice(before);
                    count += 1;
                }
            }
        }
        Ok(count)
    }

    #[test]
    fn names_of_vendor_libraries_are_replaced_in_their_places() -> Result<()> {
        let written = design()?;
        let mut segment = written.clone();
        // a component with a material, two bodies with a material and an appearance, two of the lighting
        let kinds = [COMPONENT, BODY, LIGHTING].map(|kind| segment.all_of(kind).len());
        assert_eq!(kinds, [1, 2, 1]);
        assert_eq!(named_after_libraries(&mut segment)?, 7);
        assert_ne!(segment, written);
        neutralize(&mut segment)?;
        assert_eq!(segment, written);
        Ok(())
    }

    #[test]
    fn a_record_with_another_form_is_refused() -> Result<()> {
        let mut vendor = design()?;
        named_after_libraries(&mut vendor)?;
        for (kind, words) in [
            (BODY, "a body ends without a material"),
            (LIGHTING, "lighting"),
            (COMPONENT, "the material of component"),
        ] {
            let mut segment = vendor.clone();
            let id = segment.all_of(kind)[0].id;
            // all later values stand one byte further on
            segment.get_mut(id)?.body.insert(8, 0);
            if kind == BODY {
                segment.get_mut(id)?.body.push(0);
            }
            let error = format!("{:#}", neutralize(&mut segment).unwrap_err());
            assert!(error.contains(words), "{error}");
        }

        let mut elsewhere = vendor.clone();
        let [record] = elsewhere.all_of(LIGHTING)[..] else {
            bail!("the design has not one light");
        };
        let id = record.id;
        let name = [
            wide(MATERIAL_LIBRARY)?,
            vec![0; 4],
            wide(UNSTATED_MATERIAL.from)?,
        ]
        .concat();
        elsewhere.get_mut(id)?.body.extend(name);
        let error = neutralize(&mut elsewhere).unwrap_err().to_string();
        assert!(error.contains("of a vendor library"), "{error}");
        Ok(())
    }
}
