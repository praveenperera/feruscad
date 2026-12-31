//! Writes every byte that came from a fixed block of the format library again, from rules that were
//! counted on the reference files
//!
//! Each fixed byte of the 25 held layouts is either empty in all references or belongs to a field
//! of this table. A field says why its value is known. A value without a known meaning is
//! [`Why::Unexplained`], and stays because no reference shows another one

use eyre::{Result, bail, ensure};

use super::held::Block;
use super::kernel::Head;
use super::plane;
use super::segment::{HEADER, Record, Segment};

/// The program that kernel streams name as their writer
const PROGRAM: [&str; 2] = ["FerusCAD", env!("CARGO_PKG_VERSION")];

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
        "origin_plane" => of(&[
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
        "record_11" => of(&[
            form(21, Count),
            // 0 in all lists without planes
            form(29, Count),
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

/// Whether a record has the form of a layout: the same size where the layout states all of it, and
/// every name, length and mark in its place. A record with more or fewer entries has another form,
/// and its values stand elsewhere
pub fn has_form(block: &Block, record: &Record) -> Result<bool> {
    let (size, least) = (record.body.len() + HEADER, block.place(record, block.size));
    let is_whole = !block.layout.ends_with("_prefix");
    if size < least || is_whole && size != least {
        return Ok(false);
    }
    let fields = fields(block.layout)?;
    let mut form = fields.iter().filter(|field| field.why == Why::Form);
    let found = |at: usize, size: usize| {
        let start = block.place(record, at) - HEADER;
        record.body.get(start..start.checked_add(size)?)
    };
    Ok(form.all(|field| {
        let size = field.value.size();
        let own = found(field.at, size);
        let wanted = field.value.bytes();
        let other = field.value.source().and_then(|at| found(at, size));
        own.is_some()
            && wanted.is_none_or(|bytes| own == Some(&bytes))
            && (field.value.source().is_none() || own == other)
    }))
}

/// Writes all fixed bytes of the records of a segment from the table, and says how many there are
pub fn rewrite(segment: &mut Segment, folder: &str) -> Result<usize> {
    let mut written = 0;
    plane::check_steps(segment)?;
    for block in Block::all()?.iter().filter(|b| b.segment == folder) {
        let bytes = bytes(block)?;
        let copies = copies(block)?;
        let replaced = replaced(block)?;
        let ids: Vec<_> = block.records(segment).iter().map(|r| r.id).collect();
        for id in ids {
            let record = segment.get(id)?;
            ensure!(
                has_form(block, record)?,
                "record {id} of type {} has {} bytes and another form than {}",
                segment.type_of(record).guid,
                record.body.len() + HEADER,
                block.layout
            );
            let record = segment.get_mut(id)?;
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

/// The version of the kernel that a stream was saved for, such as `ASM 231.6.3.65535 OSX`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KernelVersion {
    major: u32,
    minor: u32,
}

impl KernelVersion {
    /// Reads the text of a stream. Fusion takes the version from it before it reads the records
    fn parse(text: &str) -> Option<Self> {
        let (version, system) = text.strip_prefix("ASM ")?.split_once(' ')?;
        let mut numbers = version.split('.').map(str::parse::<u32>);
        let [major, minor] = [numbers.next()?.ok()?, numbers.next()?.ok()?];
        let rest = [numbers.next()?, numbers.next()?];
        let is_whole = rest.iter().all(Result::is_ok) && numbers.next().is_none();
        (is_whole && !system.is_empty()).then_some(Self { major, minor })
    }

    /// Whether a stream of a save format is of this version, where 23100 is 231.0
    fn saves_as(self, format: u32) -> bool {
        self.major == format / 100
    }
}

/// Names this program as the writer of a kernel stream, and leaves the version of the kernel, which
/// has to fit the save format
pub fn sign(head: &mut Head) -> Result<()> {
    let text = &head.texts[1];
    let Some(version) = KernelVersion::parse(text) else {
        bail!("{text:?} names no version of the kernel");
    };
    ensure!(
        version.saves_as(head.version),
        "a stream of {}.{} has the save format {}",
        version.major,
        version.minor,
        head.version
    );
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
