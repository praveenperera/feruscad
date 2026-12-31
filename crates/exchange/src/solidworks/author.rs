//! One part as streams: a configuration, a feature tree on the same object map, a saved solid and the logs

use eyre::{OptionExt, Result};

use super::archive::Archive;
use super::equation;
use super::feature::{
    self, Copying, Corners, Course, Driven, Face, Head, Ids, Maker, Names, Profile, Saved, Seed,
    Stamp, Step, Target, VERSION, Wall, boss, chamfer, cut, fillet, head, material, pattern,
};
use super::graph::{Axis, FinishKind, Outline, Owner, Reach, Row, SizeId, Solved};
use super::ir::{CurveId, Measure, Millimetres, Sketch};
use super::kernel;
use super::property::{Format, Section, Value, stream};
use super::sketch::{self, FRONT, ORIGIN, Place};
use super::solid::{self, FaceId, Finish, Tool};
use super::units;

pub const EPOCH: u32 = 1_735_689_600;
const UPPER: u32 = 50;
const MIN_BODY: u32 = 201;
pub const FIRST_FEATURE: u32 = 64;
pub(super) const FIRST_SIZE: u32 = 1000;

/// The path of a stream and its bytes
pub type Stream = (&'static str, Vec<u8>);

/// The number and time of each feature. The tree, the logs, the solid and the search index all use these
pub(crate) struct Tree<'a> {
    pub(crate) solved: &'a Solved,
}

impl Tree<'_> {
    pub(super) fn base(&self) -> Maker {
        self.maker(if self.solved.part().order[0] == Owner::Imported {
            Owner::Imported
        } else {
            Owner::Boss
        })
    }
    /// The id of a size in the tree
    pub(crate) fn dimension(&self, size: SizeId) -> Option<u32> {
        let mut dimensions = self.solved.part().dimensions().into_iter();
        let at = dimensions.position(|own| own == size)?;
        Some(FIRST_SIZE + at as u32)
    }

    pub(crate) fn maker(&self, owner: Owner) -> Maker {
        let owners = self.solved.part().owners();
        let place = owners.iter().position(|other| *other == owner);
        let place = place.expect("only features of this part are asked for");
        let id = FIRST_FEATURE + place as u32;
        Maker {
            id,
            stamp: Stamp::new(EPOCH + id),
        }
    }

    fn sketch(&self, owner: Owner) -> Option<Sketch> {
        let part = self.solved.part();
        match owner {
            Owner::Outline => Some(Sketch::outline(&part.outline)),
            Owner::CutSketch(at) => part.cuts.get(at).map(|cut| Sketch::cut(&cut.shape)),
            _ => None,
        }
    }

    fn wall(&self, solid: Option<&solid::Solid>) -> Result<Wall> {
        let faces = solid.ok_or_eyre("missing body")?.left_wall()?;
        let [face, a, b, c, d] = faces.map(|id| self.surface(id));
        Ok(Wall {
            face,
            around: [a, b, c, d],
        })
    }

    pub(super) fn surface(&self, face: FaceId) -> Face {
        let maker = |owner| self.maker(owner);
        let hole = |tool, seed: &dyn Fn(usize) -> Seed| match tool {
            Tool::Cut(cut) => seed(cut).into(),
            Tool::Copy { repeat, steps } => {
                let cut = self.solved.part().repeats[repeat].cut;
                Face::Copied(maker(Owner::Repeat(repeat)), steps, seed(cut))
            }
        };
        match face {
            FaceId::Cap(end) => Face::End(self.base(), end),
            FaceId::Wall(solid::Profile::Boss, curve) => Face::Side(self.base(), CurveId(curve)),
            FaceId::Wall(solid::Profile::Hole(tool), curve) => hole(tool, &|cut| {
                Seed::Side(maker(Owner::Cut(cut)), CurveId(curve))
            }),
            FaceId::Floor(tool) => hole(tool, &|cut| Seed::Floor(maker(Owner::Cut(cut)))),
            FaceId::Finish(Finish::Round(place)) => Face::Blend(maker(Owner::Round), place),
            FaceId::Finish(Finish::Bevel(place)) => Face::Blend(maker(Owner::Bevel), place),
        }
    }
}

impl kernel::Names for Tree<'_> {
    fn face(&self, face: FaceId) -> Vec<u32> {
        self.surface(face).integers()
    }

    fn feature(&self, step: usize) -> u32 {
        self.maker(self.solved.part().steps()[step - 1]).id
    }
}

/// The configuration, up to where the feature tree goes on with its object map
///
/// Null pointers stand for the document settings and views that are left out
fn configuration(
    a: &mut Archive,
    name: &str,
    names: &mut Names,
    history: Option<(&Tree<'_>, Wall)>,
) -> Vec<Step> {
    let tree = history.map(|(tree, _)| tree);
    let first_body = tree.map_or(MIN_BODY, |tree| {
        MIN_BODY.max(FIRST_FEATURE + tree.solved.part().order.len() as u32)
    });
    let bodies = tree.map_or(1, |tree| {
        let part = tree.solved.part();
        (1 + part.cuts.len() + part.repeats.len()) as u32
    });
    let next = first_body + bodies;
    a.open("moPart_c");
    a.section(|a| {
        a.words(&[0, VERSION.number]);
        a.named(name, 0x4000_0000, 0, 0x100);
        a.u32(0);
        settings(a, next);
        // no hatch for sections
        a.u16(0);
        if let Some((_, wall)) = history {
            material(
                a,
                names,
                &Saved {
                    body: next - 1,
                    wall,
                },
            );
        } else {
            a.u16(0)
        }
        a.zeros(20);
    });
    a.section(|a| {
        a.u32(0);
        a.u16(0);
        a.words(&[next, bodies]);
        let steps = (0..bodies)
            .map(|index| {
                let object = a.open("moAtom_c");
                a.u16(0);
                a.words(&[1, 0x4000_0000, u32::MAX, 0]);
                a.text("");
                a.zeros(64);
                Step {
                    object,
                    body: first_body + index,
                    mark: index + 1,
                }
            })
            .collect();
        a.words(&[VERSION.number, 10_000, 0]);
        if let Some(tree) = tree {
            equation::manager(a, tree.solved.relations(), &|a, size, metres| {
                let id = tree.dimension(size);
                let id = id.expect("`Relations::solve` checks every name");
                feature::link(a, size, metres, id);
            })
        } else {
            a.u16(0)
        }
        if tree.is_some_and(|tree| !tree.solved.equations().is_empty()) {
            lights(a)
        } else {
            a.u16(0)
        }
        views(a);
        a.u16(0);
        a.u16(0);
        a.zeros(51);
        a.u32(first_body);
        a.zeros(8);
        steps
    })
}

/// The fields that a part and an assembly have in common. `next` is the first free number of an object
pub fn settings(a: &mut Archive, next: u32) {
    // the colours, and after the units three objects for the look of the document
    a.u16(0);
    units::table(a);
    for _ in 0..3 {
        a.u16(0);
    }
    a.zeros(16);
    a.f64s([feature::DENSITY, kernel::PRECISION]);
    a.u32(2);
    a.u16(0);
    a.words(&[0xaaaa_aaaa, 0xbbbb_bbbb, 0]);
    a.zeros(82);
    a.u32(next);
    a.u16(0);
}

/// No units of its own and no views. Two numbers of the format follow
pub fn views(a: &mut Archive) {
    a.u16(0);
    a.open("suObList");
    a.u16(0);
    a.zeros(4);
    a.byte(0);
    a.words(&[50, 108]);
}

/// The lights folder with an ambient light. Readers find the end of the relation manager by it
///
/// A directional light is left out, because the notes leave its last bytes open
pub fn lights(a: &mut Archive) {
    const LIGHTS: u32 = 6;
    const AMBIENT: u32 = 12;
    let named = |id, name| Head {
        name,
        family: Head::SKETCH,
        id,
        parents: &[],
        stamp: Stamp::new(EPOCH),
    };
    a.open("moEnvFolder_c");
    let folder = named(LIGHTS, "Lights, Cameras and Scene");
    feature::head_over(a, &folder, 1, |a| {
        a.open("moAmbientLight_c");
        head(a, &named(AMBIENT, "Ambient"));
        // the meaning of the numbers is unknown
        a.zeros(44);
        a.text("Ambient");
        a.zeros(36);
    });
    // a folder ends with one more word than a feature
    a.u32(0);
}

/// The full width and height of an outline
fn outline_extent(outline: &Outline<Millimetres>) -> [Millimetres; 2] {
    match *outline {
        Outline::Rectangle { width, height } => [width, height],
    }
}

/// Every stream of the part, by its path in the file
pub fn streams(solved: &Solved) -> Result<Vec<Stream>> {
    let tree = Tree { solved };
    let part = solved.part();
    let owners = part.owners();
    let mut a = Archive::new();
    let mut names = Names::new(&part.name, Stamp::new(EPOCH));
    let operations = part.steps();
    let solids: Vec<_> = (0..=operations.len())
        .map(|step| solid::after(solved, step))
        .collect();
    let final_wall = tree.wall(solids[operations.len()].as_ref())?;
    let steps = configuration(&mut a, &part.name, &mut names, Some((&tree, final_wall)));
    // the front plane, the origin and the plane's own data object come with the features. The count starts below two
    let upper = part
        .cuts
        .iter()
        .any(|c| matches!(c.reach, Reach::FromTop(_) | Reach::ThroughFromTop));
    let config = a.next_stream(owners.len() as u16 + 1 + u16::from(upper));
    let mut ids = Ids::new(FIRST_SIZE);
    let planes = Stamp::new(EPOCH);
    let reference = steps[0].body + steps.len() as u32;
    sketch::reference_geometry(&mut a, planes, reference);

    let outline = Sketch::outline(&part.outline);
    let base = tree.base();
    if part.order[0] == Owner::Imported {
        feature::imported(&mut a, base, steps[0]);
    } else {
        let place = Place {
            name: &Owner::Outline.name(),
            maker: tree.maker(Owner::Outline),
            planes,
            reference: reference + 1,
            support: FRONT.0,
        };
        let drawn = sketch::write(&mut a, &mut ids, &outline, place)?;
        let profile = Profile {
            sketch: &outline,
            drawn,
        };
        let owner = Owner::Boss.name();
        let owner = feature::Owner {
            name: &owner,
            maker: base,
        };
        let thickness = Driven {
            size: part.thickness,
            id: ids.take(),
        };
        boss(&mut a, &mut names, profile, thickness, &owner, steps[0])?;
    }
    if upper {
        sketch::reference_plane(
            &mut a,
            &Head {
                name: "Upper",
                id: UPPER,
                family: Head::SKETCH,
                parents: &[],
                stamp: planes,
            },
            sketch::Datum::Face([0., 0., part.thickness.metres()]),
        );
        names.upper(&mut a, base);
    }
    let mut cuts = Vec::with_capacity(part.cuts.len());
    let sides = outline.curves.len();
    let extent = outline_extent(&part.outline);
    let mut last = steps[0];
    let mut bodies = steps.iter().copied().skip(1);
    for (index, owner) in operations.into_iter().enumerate().skip(1) {
        let before = last;
        if matches!(owner, Owner::Repeat(_) | Owner::Cut(_)) {
            last = bodies.next().expect("each cut or pattern makes a body");
        }
        last.mark = before.mark + 1;
        match owner {
            Owner::Cut(at) => {
                let made = &part.cuts[at];
                let sketch = Sketch::cut(&made.shape);
                let owner = Owner::CutSketch(at);
                let place = Place {
                    name: &owner.name(),
                    maker: tree.maker(owner),
                    planes,
                    reference: reference + 2 + at as u32,
                    support: if matches!(made.reach, Reach::FromTop(_) | Reach::ThroughFromTop) {
                        UPPER
                    } else {
                        FRONT.0
                    },
                };
                let drawn = sketch::write(&mut a, &mut ids, &sketch, place)?;
                let reach = match made.reach {
                    Reach::Blind(size) => Reach::Blind(Driven {
                        size,
                        id: ids.take(),
                    }),
                    Reach::FromTop(size) => Reach::FromTop(Driven {
                        size,
                        id: ids.take(),
                    }),
                    Reach::Through => Reach::Through,
                    Reach::ThroughFromTop => Reach::ThroughFromTop,
                };
                let owner = Owner::Cut(at);
                let name = owner.name();
                let written = cut(
                    &mut a,
                    &mut names,
                    Profile {
                        sketch: &sketch,
                        drawn,
                    },
                    reach,
                    &feature::Owner {
                        name: &name,
                        maker: tree.maker(owner),
                    },
                    Target {
                        before,
                        after: last,
                        wall: tree.wall(solids[index].as_ref())?,
                        thickness: part.thickness,
                    },
                )?;
                cuts.push(written);
            }
            Owner::Repeat(at) => {
                let repeat = &part.repeats[at];
                let mut course = |axis: Axis, row: &Row<Millimetres>| Course {
                    axis,
                    length: extent[axis as usize],
                    count: (row.count.get(), ids.take()),
                    spacing: Driven {
                        size: row.spacing,
                        id: ids.take(),
                    },
                };
                let mut courses = vec![course(repeat.along, &repeat.first)];
                courses.extend(
                    repeat
                        .second
                        .as_ref()
                        .map(|row| course(repeat.along.across(), row)),
                );
                let owner = Owner::Repeat(at);
                let copying = Copying {
                    seed: cuts[repeat.cut],
                    wall: tree.wall(solids[index].as_ref())?,
                    sides,
                    before,
                    after: last,
                };
                let owner = feature::Owner {
                    name: &owner.name(),
                    maker: tree.maker(owner),
                };
                pattern(&mut a, &mut names, &courses, copying, &owner);
            }
            Owner::Round | Owner::Bevel => {
                let finish = part.finish.as_ref().ok_or_eyre("missing edge finish")?;
                let edges: Vec<_> = finish
                    .corners
                    .iter()
                    .map(|at| [CurveId(*at), CurveId((at + 1) % sides)])
                    .collect();
                let corners = Corners {
                    edges: &edges,
                    boss: base,
                    step: last,
                };
                let size = Driven {
                    size: finish.size,
                    id: ids.take(),
                };
                let owner = feature::Owner {
                    name: &owner.name(),
                    maker: tree.maker(owner),
                };
                match finish.kind {
                    FinishKind::Round => fillet(&mut a, &mut names, corners, size, &owner)?,
                    FinishKind::Bevel => chamfer(&mut a, &mut names, corners, size, &owner)?,
                }
            }
            _ => unreachable!("base or sketch in subsequent solid steps"),
        }
    }
    let header = log(&tree, ids.free())?;
    document(
        &part.name,
        Some(solved),
        header,
        config,
        a,
        kernel::partition(&solids, &tree)?,
        keywords(&tree),
    )
}

fn features(part: &str, needs_update: bool) -> Vec<u8> {
    let version = VERSION.number;
    let update = if needs_update { "YES" } else { "NO" };
    // a history file asks for a rebuild; a fixed body has no feature that can recreate it
    format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<swSolidWorks xmlns="http://www.solidworks.com/sw2003/schema" swVersion="{version}" swObjCount="3">
<swHeader swObjCount="1"><swFile id="3" swDocType="PART" swCreationTime="{EPOCH}" swPath="{part}.SLDPRT"/></swHeader>
<swModelList swObjCount="1"><swModel id="2" swName="{part}.SLDPRT" swConfigurationName="Default" swConfigurationId="0" swLastModifiedStamp="1" swConfigurationFlags="0" swFileRef="3"/></swModelList>
<swConfigurationList swObjCount="1"><swConfiguration id="1" swName="Default" swID="0" swReference="{part}" swMostRecentConfiguration="YES" swConfigurationNeedsUpdate="{update}" swModelRef="2"/></swConfigurationList>
<swExtFeatureList swObjCount="0"/></swSolidWorks>"#).into_bytes()
}

/// The property sets that MS-OLEPS and the format notes describe
fn properties(name: &str, solved: Option<&Solved>) -> Result<Vec<Stream>> {
    let text = |value: &str| Value::Text(value.to_owned());
    let time = Value::Time(Stamp::new(EPOCH).ticks());
    let summary = Section::Standard(
        Format::Summary,
        vec![
            (2, text(name)),
            (6, text("unverified in native SOLIDWORKS")),
            (12, time.clone()),
            (13, time),
            (18, text("FerusCAD")),
        ],
    );
    let document = Section::Standard(Format::Document, Vec::new());
    let equations = solved.into_iter().flat_map(Solved::equations);
    let equations = equations.map(|(id, formula)| format!("{id} = {}", formula.text()));
    let numbered = |what: &str, lines: Vec<String>| -> Vec<(String, Value)> {
        let lines = (1..).zip(lines);
        lines
            .map(|(at, line)| (format!("{what} {at}"), Value::Text(line)))
            .collect()
    };
    let configuration = vec![("Checks".into(), text("None recorded for these sizes"))];
    let mut custom = numbered("Equation", equations.collect());
    custom.push(("Native check".into(), text("Not done")));
    Ok(vec![
        ("\u{5}SummaryInformation", stream(&[summary])?),
        (
            "\u{5}DocumentSummaryInformation",
            stream(&[document.clone(), Section::Named(custom)])?,
        ),
        (
            "ISolidWorksInformation",
            stream(&[document.clone(), Section::Named(Vec::new())])?,
        ),
        (
            "Config-0-Properties",
            stream(&[document, Section::Named(configuration)])?,
        ),
    ])
}

/// Streams whose short empty form is documented
fn fixed() -> Vec<Stream> {
    vec![
        ("Contents/OleItems", vec![0; 4]),
        ("Contents/eModelLic", vec![0; 4]),
        ("Contents/MBLinkData", vec![0; 6]),
        ("Contents/User Units Table", Vec::new()),
        ("Contents/View Orientation Data", Vec::new()),
        ("Contents/CnfgObjs", vec![0, 0, 0, 0, 0xff, 0xfe, 0xff, 0]),
        ("_MO_VERSION_14000/AssyVisualData", vec![0; 4]),
    ]
}

/// The planes and features with their ids, for the log and the search index
struct Entry {
    owner: Option<Owner>,
    name: String,
    maker: Maker,
    tag: &'static str,
    attributes: String,
}

fn rows(tree: &Tree<'_>) -> Vec<Entry> {
    let fixed = |(id, name): (u32, &str), tag, kind| Entry {
        owner: None,
        name: name.to_owned(),
        maker: Maker {
            id,
            stamp: Stamp::new(EPOCH),
        },
        tag,
        attributes: format!(r#"Type="{kind}""#),
    };
    let mut rows = vec![
        fixed(FRONT, "Feature", "Plane"),
        fixed(ORIGIN, "Sketch", "Origin"),
    ];
    if tree
        .solved
        .part()
        .cuts
        .iter()
        .any(|c| matches!(c.reach, Reach::FromTop(_) | Reach::ThroughFromTop))
    {
        rows.push(fixed((UPPER, "Upper"), "Feature", "Plane"));
    }
    rows.extend(tree.solved.part().owners().into_iter().map(|owner| {
        let (tag, attributes) = match owner {
            Owner::Outline | Owner::CutSketch(_) => ("Sketch", r#"Dissectable="true""#.to_owned()),
            Owner::Imported => ("Feature", r#"Type="Imported""#.to_owned()),
            Owner::Boss => ("Extrusion", r#"Type="Boss-Extrude""#.to_owned()),
            Owner::Cut(at) => (
                "Extrusion",
                format!(
                    r#"Type="Cut-Extrude" Dissectable="true" DissectableChildren="{}" DissectableRoot="true""#,
                    tree.maker(Owner::CutSketch(at)).id
                ),
            ),
            Owner::Repeat(_) => ("Feature", r#"Type="LinearPattern""#.to_owned()),
            Owner::Round => ("Feature", r#"Type="Fillet""#.to_owned()),
            Owner::Bevel => ("Feature", r#"Type="Chamfer""#.to_owned()),
        };
        Entry {
            owner: Some(owner),
            name: owner.name(),
            maker: tree.maker(owner),
            tag,
            attributes,
        }
    }));
    rows
}

// only the documented creation log and next identifier are known for these headers
fn log(tree: &Tree<'_>, next: u32) -> Result<Vec<u8>> {
    creation_log(&tree.solved.part().name, &rows(tree), next)
}
fn creation_log(name: &str, rows: &[Entry], next: u32) -> Result<Vec<u8>> {
    let mut a = Archive::new();
    a.open("moHeader_c");
    a.open("suObList");
    a.u16(rows.len() as u16 + 1);
    let mut created = |id, stamp, name: &str| {
        a.open("moLogs_c");
        a.u16(1);
        a.open("moStamp_c");
        a.u16(0);
        a.words(&[0, stamp]);
        a.text("Created");
        a.u32(id);
        a.text(name);
    };
    created(0, EPOCH, name);
    for Entry { name, maker, .. } in rows {
        created(maker.id, maker.stamp.unix(), name);
    }
    a.words(&[EPOCH, next]);
    a.into_bytes()
}

fn keywords(tree: &Tree<'_>) -> Vec<u8> {
    let mut index = String::new();
    let mut rows = rows(tree);
    rows.sort_by_key(|row| (row.tag, row.maker.id.to_string()));
    for Entry {
        owner,
        name,
        maker,
        tag,
        attributes,
    } in rows
    {
        index += &format!(r#"<{tag} id="{}" Name="{name}" {attributes}>"#, maker.id);
        let drawn = owner.and_then(|owner| tree.sketch(owner));
        let round = |at: usize| {
            let dimension = drawn.as_ref().and_then(|sketch| sketch.dimensions.get(at));
            dimension.is_some_and(|found| matches!(found.measure, Measure::Diameter(_)))
        };
        let sizes = tree.solved.part().sizes().into_iter();
        let sizes = sizes.filter(|(id, _)| Some(id.owner()) == owner);
        let mut dimensions: Vec<(SizeId, String)> = sizes
            .enumerate()
            .map(|(at, (id, size))| {
                let sign = if round(at) { "&lt;MOD-DIAM&gt;" } else { "" };
                (id, format!("{sign}{}mm", size.value()))
            })
            .collect();
        let counts = tree.solved.part().counts().into_iter();
        let counts = counts.filter(|(id, _)| Some(id.owner()) == owner);
        dimensions.extend(counts.map(|(id, count)| (id, count.get().to_string())));
        dimensions.sort_by_key(|(id, _)| *id);
        for (id, text) in dimensions {
            let label = id.label();
            index += &format!(r#"<Dimension Name="{label}">{text}</Dimension>"#);
        }
        index += &format!("</{tag}>");
    }
    keyword_index(&tree.solved.part().name, &index)
}

/// The index of a document: its configuration, and then `entries` by their tags
pub fn keyword_index(name: &str, entries: &str) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Keywords id="{EPOCH}" Name="{name}"><Configuration id="0" Name="Default" Type="ConfigurationManager"/>{entries}</Keywords>"#
    );
    let mut bytes = vec![0x86];
    bytes.extend(xml.bytes());
    bytes
}

/// A fixed body has no sketches, dimensions, equations or feature marks
pub(super) fn imported(name: &str, xb: &[u8]) -> Result<Vec<Stream>> {
    let mut a = Archive::new();
    configuration(&mut a, name, &mut Names::new(name, Stamp::new(EPOCH)), None);
    let config = a.next_stream(1);
    sketch::reference_geometry(&mut a, Stamp::new(EPOCH), MIN_BODY + 1);
    document(
        name,
        None,
        creation_log(name, &[], FIRST_SIZE)?,
        config,
        a,
        kernel::fixed(xb)?,
        keyword_index(name, ""),
    )
}

fn document(
    name: &str,
    solved: Option<&Solved>,
    header: Vec<u8>,
    config: Vec<u8>,
    a: Archive,
    partition: Vec<u8>,
    index: Vec<u8>,
) -> Result<Vec<Stream>> {
    let mut streams = vec![
        ("Header2", header.clone()),
        ("Contents/Config-0-ModelHeader", header),
        ("Contents/Config-0", config),
        ("Contents/Config-0-ResolvedFeatures", a.into_bytes()?),
        ("Contents/Config-0-Partition", partition),
        ("swXmlContents/Features", features(name, solved.is_some())),
        ("swXmlContents/KeyWords", index),
    ];
    streams.extend(fixed());
    streams.extend(properties(name, solved)?);
    Ok(streams)
}
