//! Writes every byte that came from a fixed block of the format library again, from rules that were
//! counted on the reference files
//!
//! Each fixed byte of the 25 held layouts is either empty in all references or belongs to a field
//! of this table. A field says why its value is known. A value without a known meaning is
//! [`Why::Unexplained`], and stays because no reference shows another one

use eyre::{Result, WrapErr, bail, ensure};

use super::bytes::Reader;
use super::held::Block;
use super::kernel::Head;
use super::segment::{HEADER, Record, Segment};

/// The program that kernel streams name as their writer
const PROGRAM: [&str; 2] = ["FerusCAD", env!("CARGO_PKG_VERSION")];

/// The layout of the three planes of the origin
const ORIGIN_PLANE: &str = "origin_plane";

/// How far the axes and planes of the origin are drawn, in cm. The references draw their own axes to
/// other places, so the numbers only say what a person sees
const REACH: f64 = 2.5;

/// Where a drawn axis starts, in cm, so that the three of them leave the origin free
const CLEAR: f64 = 0.25;

/// How a value is stored
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// One byte
    Byte(u8),
    /// A whole number of four bytes
    Whole(u32),
    /// A number of four bytes
    Single(f32),
    /// A number of eight bytes
    Double(f64),
    /// A text behind its length
    Text(&'static str),
    /// A length, a place in a list or how many entries follow, in four bytes that depend on the file
    Count,
    /// A number of eight bytes that depends on the file
    Running,
    /// The four bytes at another place of the record once more
    Same(usize),
    /// The eight bytes at another place of the record once more
    SameWide(usize),
}

impl Value {
    fn bytes(self) -> Option<Vec<u8>> {
        Some(match self {
            Self::Byte(v) => vec![v],
            Self::Whole(v) => v.to_le_bytes().to_vec(),
            Self::Single(v) => v.to_le_bytes().to_vec(),
            Self::Double(v) => v.to_le_bytes().to_vec(),
            Self::Text(text) => {
                let size = u32::try_from(text.len()).ok()?;
                [&size.to_le_bytes(), text.as_bytes()].concat()
            }
            Self::Count | Self::Running | Self::Same(_) | Self::SameWide(_) => return None,
        })
    }

    /// Where the record has the same bytes
    fn source(self) -> Option<usize> {
        match self {
            Self::Same(at) | Self::SameWide(at) => Some(at),
            _ => None,
        }
    }

    /// How many bytes it takes
    pub fn size(self) -> usize {
        match self {
            Self::Byte(_) => 1,
            Self::Whole(_) | Self::Single(_) | Self::Count | Self::Same(_) => 4,
            Self::Double(_) | Self::Running | Self::SameWide(_) => 8,
            Self::Text(text) => 4 + text.len(),
        }
    }
}

/// How a value is known
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The form of the record needs it: a name, a length, a count, or the mark before something that
    /// may be missing
    Form,
    /// It follows from a rule of its own
    Rule(&'static str),
    /// The references differ here, and this is a choice of this crate
    Chosen(&'static str),
    /// All references have the same value and nothing says what it is for
    Unexplained,
}

/// A value at a place of a layout, counted from the header
#[derive(Clone, Copy, Debug)]
pub struct Field {
    /// Where it starts
    pub at: usize,
    /// What stands there
    pub value: Value,
    /// How it is known
    pub why: Why,
}

const fn form(at: usize, value: Value) -> Field {
    Field {
        at,
        value,
        why: Why::Form,
    }
}

const fn odd(at: usize, value: Value) -> Field {
    Field {
        at,
        value,
        why: Why::Unexplained,
    }
}

const fn ruled(at: usize, value: Value, why: &'static str) -> Field {
    Field {
        at,
        value,
        why: Why::Rule(why),
    }
}

const fn chosen(at: usize, value: Value, why: &'static str) -> Field {
    Field {
        at,
        value,
        why: Why::Chosen(why),
    }
}

const SQUARE: &str = "a square as wide as an axis is long, around the origin";
const DRAWN: &str = "the ends of the part of an axis that a person sees";

use Value::{Byte, Count, Double, Running, Same, SameWide, Single, Text, Whole};

/// A list of one number that counts the entities of a part
const GENESIS: [Field; 4] = [
    form(20, Byte(1)),
    form(21, Whole(1)),
    form(25, Text("EntityGenesis")),
    form(42, Text("IntrinsicMetaTypeuint64")),
];

/// The first pair of a browser entry. Every entry has the same parts in the same order: pairs of a
/// record and its place there, a list of more records behind a mark, a tag, children, the record
/// that the entry shows, three numbers, the parent, the root and the name of a kind
const ENTRY: [Field; 2] = [form(19, Byte(1)), form(20, Whole(1))];

/// The numbers behind the record that a browser entry shows, and the tag before its children
const fn entry_end(tag: usize, numbers: usize) -> [Field; 3] {
    [
        odd(tag, Byte(2)),
        odd(numbers, Whole(1)),
        form(numbers + 8, Whole(1)),
    ]
}

/// The fields of a layout. Every other fixed byte is 0
pub fn fields(layout: &str) -> Result<Vec<Field>> {
    let of = |fields: &[Field]| Ok(fields.to_vec());
    match layout {
        "component_aggregate_prefix" => of(&[
            odd(20, Whole(1)),
            odd(25, Byte(1)),
            odd(26, Single(1.0)),
            form(163, Whole(1)),
            form(167, Whole(21)),
            form(503, Whole(36)),
            form(579, Whole(36)),
            form(659, Whole(17)),
            form(697, Byte(1)),
            form(709, Whole(36)),
            form(812, Whole(36)),
        ]),
        "origin_axis" => of(&[
            &GENESIS[..],
            &[
                chosen(125, Double(CLEAR), DRAWN),
                chosen(133, Double(REACH), DRAWN),
                ruled(146, Whole(u32::MAX), "no number, where 0 is one"),
                form(150, Byte(1)),
                form(151, Whole(1)),
                odd(159, Byte(1)),
                odd(181, Single(1.0)),
                odd(185, Single(1.3)),
            ],
        ]
        .concat()),
        ORIGIN_PLANE => of(&[
            &GENESIS[..],
            &[
                chosen(81, Double(-REACH / 2.0), SQUARE),
                chosen(89, Double(-REACH / 2.0), SQUARE),
                chosen(170, Double(REACH / 2.0), SQUARE),
                chosen(178, Double(REACH / 2.0), SQUARE),
                ruled(191, Whole(u32::MAX), "no number, where 0 is one"),
                form(195, Byte(1)),
                form(196, Whole(2)),
                odd(206, Byte(1)),
                odd(228, Single(1.0)),
                odd(232, Single(1.0)),
            ],
        ]
        .concat()),
        "sketch_collection" => of(&[
            form(20, Byte(1)),
            form(21, Whole(1)),
            form(25, Text("crv_tag_id_idx")),
            form(43, Text("IntrinsicMetaTypeuint64")),
            form(70, Running),
            form(78, Count),
            // 0 in 84 of 91 sets without sketches, so something else is counted here
            form(82, Count),
            odd(86, Byte(1)),
            odd(87, Byte(1)),
            form(100, Same(78)),
        ]),
        // the planes that a user made
        "record_11" => of(&[
            form(21, Count),
            form(29, Same(21)),
            odd(41, Byte(1)),
            odd(42, Byte(1)),
            form(55, Same(21)),
        ]),
        "flagged_aggregate_link_42" => of(&[odd(25, Byte(1))]),
        "flagged_aggregate_link_46" => of(&[odd(29, Byte(1))]),
        "record_34" => of(&[odd(40, Byte(1)), odd(41, Byte(1)), odd(42, Single(1.0))]),
        "record_36" => of(&[odd(21, Byte(1)), odd(22, Single(1.0))]),
        "record_38" => of(&[odd(25, Byte(1)), odd(26, Byte(1))]),
        "record_40" => of(&[odd(21, Byte(1)), odd(22, Byte(1))]),
        "record_41" => of(&[odd(21, Byte(1)), form(46, Whole(1))]),
        "camera" => of(&[
            odd(21, Whole(1)),
            odd(26, Single(2.0)),
            odd(39, Single(12.0)),
            odd(59, Single(1.0)),
            ruled(
                69,
                Double(0.394_791_119_699_761_55),
                "the angle of a view that is as wide as two fifths of its distance",
            ),
            odd(101, Whole(1)),
        ]),
        "lighting_environment" => of(&[
            ruled(
                81,
                Single(1.0),
                "the fourth part of a color that hides all behind it",
            ),
            odd(89, Single(1000.0)),
            odd(93, Whole(2)),
            ruled(
                122,
                Single(-2.356_194_5),
                "three eighths of a turn, clockwise",
            ),
            odd(126, Single(9.5)),
            odd(130, Single(1.0)),
            odd(171, Single(1.697_395_6)),
            odd(240, Double(150.0)),
            odd(248, Single(0.1)),
        ]),
        "record_178" => of(&[odd(21, Byte(1))]),
        "scene_node" => of(&[
            form(25, Whole(2)),
            ruled(29, Whole(2), "the key of the part that a person sees"),
            ruled(44, Whole(3), "the key of the part beside it"),
            form(83, Byte(1)),
            form(132, Byte(1)),
        ]),
        "scene_box" => of(&[form(45, Byte(1)), form(94, Byte(1))]),
        "scene_auxiliary" => of(&[form(94, Byte(1)), form(143, Byte(1))]),
        "root_instance" => of(&[
            form(15, Text("rootInstance")),
            odd(31, Byte(1)),
            odd(32, Byte(1)),
            form(51, Byte(1)),
        ]),
        "protein_asset_manager" => of(&[
            form(15, Text("ProteinAssetManager")),
            form(40, Whole(1)),
            ruled(
                120,
                Same(40),
                "the materials are counted again before their uses",
            ),
            form(128, Whole(1)),
            form(208, Whole(1)),
            form(216, Whole(57)),
        ]),
        "asset_settings" => of(&[
            form(15, Text("AssetSettings")),
            form(49, Whole(2)),
            ruled(98, Whole(1), "a copy of the first view of the scene"),
            form(150, Whole(1)),
            ruled(194, Whole(1), "a copy of the first view of the scene"),
            odd(295, Byte(1)),
            ruled(
                296,
                SameWide(402),
                "the scale of the scene, which stands here four times",
            ),
            ruled(341, Double(1.0), "the way up is along z"),
            form(482, Byte(1)),
        ]),
        "browser_entry" => of(&[&ENTRY[..], &[form(44, Byte(1))], &entry_end(49, 73)[..]].concat()),
        // this kind of entry has one more record in its list, and its place is not the first one
        "browser_document_structure_entry" => of(&[
            &ENTRY[..],
            &[
                odd(39, Whole(2)),
                form(44, Byte(1)),
                form(45, Whole(1)),
                form(108, Text("Na::DocumentStructureTypeBrowserEntry")),
            ],
            &entry_end(64, 74)[..],
        ]
        .concat()),
        "browser_component_node" => of(&[
            form(19, Byte(1)),
            form(20, Whole(4)),
            odd(39, Whole(1)),
            form(117, Byte(1)),
            form(118, Whole(3)),
            odd(167, Whole(2)),
            form(172, Count),
        ]),
        "browser_root_prefix" => of(&[
            form(15, Text("PersistBrowserRootId")),
            form(56, Byte(1)),
            form(57, Count),
        ]),
        other => bail!("no layout is called {other}"),
    }
}

/// A field that is a copy of another place holds what stands there now
fn copies(block: &Block) -> Result<Vec<(usize, usize, usize)>> {
    let fields = fields(block.layout)?.into_iter();
    let copies = fields.filter_map(|f| Some((f.at, f.value.source()?, f.value.size())));
    Ok(copies.collect())
}

/// Places where a chosen number of ours has a byte of 0, though the number that it replaces does not
fn replaced(block: &Block) -> Result<Vec<usize>> {
    let fields = fields(block.layout)?.into_iter();
    let chosen = fields.filter(|field| matches!(field.why, Why::Chosen(_)));
    Ok(chosen.flat_map(|f| f.at..f.at + f.value.size()).collect())
}

/// The value of each fixed byte, or nothing where it depends on the file
pub fn bytes(block: &Block) -> Result<Vec<(usize, Option<u8>)>> {
    let mut all: Vec<_> = block.fixed().map(|at| (at, Some(0))).collect();
    for field in fields(block.layout)? {
        let value = field.value.bytes();
        for i in 0..field.value.size() {
            let place = all.iter_mut().find(|(at, _)| *at == field.at + i);
            let Some((_, byte)) = place else {
                bail!("{} has no fixed byte at {}", block.layout, field.at + i);
            };
            *byte = value.as_ref().map(|value| value[i]);
        }
    }
    Ok(all)
}

/// Fails unless a record has the form of a layout: the size that its counts give where the layout
/// states all of it, and every name, length, mark and copy of a count in its place
pub fn check_form(block: &Block, record: &Record) -> Result<()> {
    let size = record.body.len() + HEADER;
    let is_whole = !block.layout.ends_with("_prefix");
    ensure!(
        !is_whole || size == block.place(record, block.size),
        "it has {size} bytes"
    );
    for field in fields(block.layout)? {
        let found = |at: usize| {
            let from = block.place(record, at) - HEADER;
            record.body.get(from..)?.get(..field.value.size())
        };
        let is_known = match (field.why, field.value.bytes(), field.value.source()) {
            (Why::Form, Some(bytes), _) => found(field.at) == Some(&bytes),
            (Why::Form, None, Some(from)) => {
                found(field.at).is_some_and(|f| found(from) == Some(f))
            }
            _ => found(field.at).is_some(),
        };
        ensure!(is_known, "it has another value at {}", field.at);
    }
    Ok(())
}

/// Whether a record is a plane that a step of the timeline makes. It has the type of a plane of the
/// origin, and names its step and its place among the planes where those have none
fn is_made_plane(block: &Block, record: &Record) -> bool {
    /// Where a plane states its label, which one of the origin does not have
    const LABEL: usize = 186 - HEADER;
    let label = Reader::at(&record.body, LABEL).u32();
    block.layout == ORIGIN_PLANE && label.is_ok_and(|size| size > 0)
}

/// Fails unless a plane that a step made has the form in which the format library writes it, which
/// has no byte from a fixed block
fn check_made_plane(record: &Record) -> Result<()> {
    let mut r = Reader::new(&record.body);
    let number = record.id;
    ensure!(
        r.take(9)? == [0; 9] && r.u8()? == 1 && r.u32()? == 1,
        "it has another start"
    );
    ensure!(
        r.ascii()? == "EntityGenesis" && r.ascii()? == "IntrinsicMetaTypeuint64",
        "it names no origin"
    );
    r.u64()?;
    ensure!(r.u32()? == 1, "it is no plane");
    // two corners of what a person sees, around the place of the plane and its directions
    r.take(2 * 8)?;
    ensure!(r.u8()? == 0, "it has another mark before its place");
    r.take(9 * 8 + 2 * 8)?;
    ensure!(r.utf16()? == format!("0_{number}"), "it has another label");
    let owner = r.reference()?;
    ensure!(r.u32()? > 0 && r.take(5)? == [0; 5], "it has no place");
    ensure!(r.reference()?.is_some(), "no step made it");
    ensure!(
        r.take(1 + 1 + 4 + 4 + 1 + 12)? == [&[0, 1][..], &[0; 21]].concat(),
        "it has another state"
    );
    ensure!(
        r.take(8)? == [1.0_f32.to_le_bytes(); 2].concat() && r.take(5)? == [0; 5],
        "it is drawn in another way"
    );
    ensure!(
        owner.is_some() && r.reference()? == owner && r.left() == 0,
        "it belongs to another list"
    );
    Ok(())
}

/// Writes all fixed bytes of the records of a segment from the table, and says how many there are
pub fn rewrite(segment: &mut Segment, folder: &str) -> Result<usize> {
    let mut written = 0;
    for block in Block::all()?.iter().filter(|b| b.segment == folder) {
        let bytes = bytes(block)?;
        let copies = copies(block)?;
        let replaced = replaced(block)?;
        let ids: Vec<_> = block.records(segment).iter().map(|r| r.id).collect();
        for id in ids {
            let record = segment.get_mut(id)?;
            let what = || format!("record {id} is no {}", block.layout);
            if is_made_plane(block, record) {
                check_made_plane(record).wrap_err_with(what)?;
                continue;
            }
            check_form(block, record).wrap_err_with(what)?;
            for &(at, value) in &bytes {
                let place = block.place(record, at) - HEADER;
                let place = &mut record.body[place];
                ensure!(
                    value != Some(0) || *place == 0 || replaced.contains(&at),
                    "{} has {place} at {at} of record {id}, where all references are empty",
                    block.layout
                );
                *place = value.unwrap_or(*place);
            }
            for &(at, from, size) in &copies {
                let [at, from] = [at, from].map(|at| block.place(record, at) - HEADER);
                record.body.copy_within(from..from + size, at);
            }
            written += bytes.len();
        }
    }
    Ok(written)
}

/// Names this program as the writer of a kernel stream. The version of the kernel stays, because
/// Fusion restores the records by it, so a stream that names none is an error
pub fn sign(head: &mut Head) -> Result<()> {
    head.revision()?;
    head.texts[0] = format!("{} {}", PROGRAM[0], PROGRAM[1]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Block, Why, fields};

    #[test]
    fn count_unexplained_bytes_once_per_layout() {
        let mut layouts = 0;
        let mut bytes = 0;
        for block in Block::all().unwrap() {
            let count = fields(block.layout)
                .unwrap()
                .iter()
                .filter(|field| field.why == Why::Unexplained)
                .map(|field| field.value.size())
                .sum::<usize>();
            if count > 0 {
                layouts += 1;
                bytes += count;
            }
        }
        assert_eq!((layouts, bytes), (20, 127));
    }
}
