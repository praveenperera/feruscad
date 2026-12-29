//! Import finished Inventor models through the portable session API
#![cfg(feature = "inventor")]

#[path = "shared/inventor.rs"]
mod inventor;

use cfb::CompoundFile;
use feruscad_exchange::{
    Exchange, ExchangeError, FileUnit, Format, Input, Inputs, Limits, Policy, Refusal, Selection,
    Session, Target, export_inventor,
};
use feruscad_files::{
    RoundFaces, StepChild, StepGroup, StepPart, StepSchema,
    parametric::{
        FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Parameters,
        ParametricModel, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint, PlannedRule,
        PlannedSketch,
    },
    read_stl, write_step,
};
use feruscad_kernel::{BoxPosition, Budget, ORIGIN, Placement, PlaneName, block, v2, v3};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use inventor::{IDENTITY, Matrix, assembly};
use ruzstd::encoding::{CompressionLevel, compress_to_vec};
use std::{
    io::{Cursor, Read, Write},
    sync::{Arc, atomic::AtomicBool},
};

fn convert(session: &Session, selection: Selection, target: Target) -> Vec<u8> {
    let selected = session.select(selection).unwrap();
    let plan = session.plan(selected, target, Policy::Standard).unwrap();
    let mut output = vec![];
    let artifact = plan
        .execute(&mut output, |_| {})
        .unwrap_or_else(|e| panic!("{target:?}: {e}"));
    assert_eq!(
        serde_json::to_value(artifact.report()).unwrap()["checks"]["output_readback"],
        "passed"
    );
    assert!(!output.is_empty());
    output
}

fn fixed(offset: f64) -> Vec<u8> {
    let shape = block(v3(20., 20., 10.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    let group = StepGroup {
        name: "assembly".parse().unwrap(),
        children: vec![StepChild::Part(StepPart {
            name: "plate".parse().unwrap(),
            shape: &shape,
            places: vec![Placement::shift(v3(offset, 0., 0.)).unwrap()],
        })],
    };
    let step = write_step(&group, RoundFaces::Exact, StepSchema::Ap242)
        .unwrap()
        .into_text();
    let session = Exchange::open(
        Inputs::new("plate.step", step.as_bytes()),
        Limits::default(),
    )
    .unwrap();
    convert(&session, Selection::Whole, Target::Ipt)
}

fn editable(model_name: &str, height: f64) -> Vec<u8> {
    let key = |s: &str| s.parse::<Key>().unwrap();
    let corners = [
        ("a", 0., 0.),
        ("b", 20., 0.),
        ("c", 20., 20.),
        ("d", 0., 20.),
    ];
    let sketch = PlannedSketch::new(
        corners
            .iter()
            .map(|&(n, x, y)| PlannedPoint {
                name: key(n),
                near: v2(x, y),
            })
            .collect(),
        corners
            .iter()
            .map(|&(n, x, y)| PlannedRule::Coordinates {
                point: key(n),
                x: Formula::mm(x),
                y: Formula::mm(y),
            })
            .collect(),
        PlannedLoop::Polygon(corners.map(|(n, _, _)| key(n)).into()),
        vec![],
    )
    .unwrap();
    let part = PlannedPart::single(
        key("plate"),
        FirstFeature {
            name: key("base"),
            work: FirstWork::Pad {
                on: PlannedPlane::canonical(PlaneName::Xy),
                sketch,
                height: Formula::parameter(key("height")),
                origin: Default::default(),
            },
        },
        vec![],
    );
    let model = ParametricModel::new(
        key(model_name),
        ModelParts {
            parameters: Parameters::new(vec![(key("height"), Formula::mm(height))]).unwrap(),
            parts: vec![part],
            ..Default::default()
        },
    )
    .unwrap();
    export_inventor(
        &model.rebuild().unwrap(),
        &key("plate"),
        HistoryMode::Strict,
    )
    .unwrap()
    .bytes
}

fn open<'a>(
    name: &'a str,
    bytes: &'a [u8],
    deps: &[(&'a str, &'a [u8])],
    limits: Limits,
) -> Result<Session, ExchangeError> {
    let mut inputs = Inputs::new(name, bytes);
    inputs.dependencies = deps
        .iter()
        .map(|&(name, bytes)| Input { name, bytes })
        .collect();
    Exchange::open(inputs, limits)
}

fn sample(name: &str, bytes: &[u8]) {
    if let Some(path) = std::env::var_os("FERUSCAD_IPT_SAMPLES") {
        std::fs::write(std::path::Path::new(&path).join(name), bytes).unwrap();
    }
}

const TARGETS: [Target; 9] = [
    Target::Step,
    Target::Iges,
    Target::Xt,
    Target::Xb,
    Target::Fcstd,
    Target::Glb,
    Target::Threemf,
    Target::StlBinary,
    Target::Obj,
];

fn all(session: &Session, volume: f64) {
    for target in TARGETS {
        let bytes = convert(session, Selection::Whole, target);
        if matches!(target, Target::StlBinary) {
            let mesh = read_stl(&bytes, FileUnit::Millimeter).unwrap();
            assert!((mesh.volume() - volume).abs() < 0.01);
        }
    }
}

#[test]
fn fixed_and_editable_exports_open_as_fixed_solids() {
    let bytes = editable("model", 10.);
    sample("editable.ipt", &bytes);
    let session = open("plate.ipt", &bytes, &[], Limits::default()).unwrap();
    let inventory = session.inspect();
    assert_eq!(inventory.format, Format::Ipt);
    let history = &inventory.inventor_history[0];
    assert_eq!((history.sketches.len(), history.features.len()), (1, 1));
    assert!(history.sketches.values().next().unwrap().len() >= 8);
    assert!(!history.features.values().next().unwrap().is_empty());
    assert!(
        history
            .parameters
            .iter()
            .any(|p| p.name == "height" && p.stored_values == [1., 1.])
    );
    assert!(
        inventory
            .transfers
            .iter()
            .any(|t| t.reason == "fixed_imported_brep")
    );
    assert!(
        inventory
            .transfers
            .iter()
            .any(|t| t.reason == "inventor_read_only_history")
    );
    all(&session, 4000.);
    let saved = convert(&session, Selection::Whole, Target::Ipt);
    let restored = open("saved.ipt", &saved, &[], Limits::default()).unwrap();
    assert_eq!(restored.inspect().definitions.known, 1);
    assert!(restored.inspect().inventor_history[0].features.is_empty());
}

type File = CompoundFile<Cursor<Vec<u8>>>;
fn stream(file: &mut File, path: &str) -> Vec<u8> {
    let mut data = vec![];
    file.open_stream(path)
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    data
}
fn replace(bytes: Vec<u8>, path: &str, edit: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut file = CompoundFile::open(Cursor::new(bytes)).unwrap();
    let mut data = stream(&mut file, path);
    edit(&mut data);
    file.create_stream(path).unwrap().write_all(&data).unwrap();
    file.into_inner().into_inner()
}
const BREP: &str = "/RSeStorage/Bbrep";

fn metadata_offset(data: &[u8]) -> usize {
    let count = |offset| u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap()) as usize;
    let mut offset = 51 + 2 * count(47) + 28;
    for _ in 0..2 {
        offset += 4 + count(offset);
    }
    offset
}

fn zstd_metadata(data: &mut Vec<u8>) {
    let offset = metadata_offset(data);
    assert_eq!(data[offset], 1);
    let mut raw = vec![];
    ZlibDecoder::new(&data[offset + 1..])
        .read_to_end(&mut raw)
        .unwrap();
    data.truncate(offset);
    data.push(2);
    data.extend(compress_to_vec(raw.as_slice(), CompressionLevel::Fastest));
}

fn repack(data: &mut Vec<u8>, zstd: bool, edit: impl FnOnce(&mut Vec<u8>)) {
    let mut raw = vec![];
    ZlibDecoder::new(&data[18..]).read_to_end(&mut raw).unwrap();
    edit(&mut raw);
    data.truncate(17);
    if zstd {
        data.push(2);
        data.extend(compress_to_vec(raw.as_slice(), CompressionLevel::Fastest));
    } else {
        let mut zlib = ZlibEncoder::new(vec![1], Compression::fast());
        zlib.write_all(&raw).unwrap();
        data.extend(zlib.finish().unwrap());
    }
}
const OBLIQUE: Matrix = [
    [1. / 3., 2. / 3., -2. / 3., 6.],
    [2. / 3., 1. / 3., 2. / 3., 3.],
    [2. / 3., -2. / 3., -1. / 3., 2.],
];

#[test]
fn zstd_oblique_repeats_share_one_definition_and_select_in_world_coordinates() {
    let part = replace(fixed(0.), BREP, |data| repack(data, true, |_| {}));
    let part = replace(part, "/RSeStorage/Mbrep", zstd_metadata);
    let root = assembly(&[
        ("plate.ipt", "base", IDENTITY),
        (r"D:\parts\Plate.IPT", "tilted", OBLIQUE),
    ]);
    let root = replace(root, "/RSeStorage/B0", |data| repack(data, true, |_| {}));
    let root = replace(root, "/RSeStorage/M0", zstd_metadata);
    sample("plate.ipt", &part);
    sample("oblique.iam", &root);
    let session = open(
        "oblique.iam",
        &root,
        &[("plate.ipt", &part)],
        Limits::default(),
    )
    .unwrap();
    let inv = session.inspect();
    assert_eq!((inv.definitions.known, inv.occurrences.known), (1, 2));
    all(&session, 8000.);
    let id = inv.items[0].occurrences[1].clone();
    let bytes = convert(
        &session,
        Selection::Subset(vec![id.clone()]),
        Target::StlBinary,
    );
    let mesh = read_stl(&bytes, FileUnit::Millimeter).unwrap();
    assert!(
        mesh.bounds()
            .unwrap()
            .high
            .distance_to(v3(80., 170. / 3., 100. / 3.))
            < 1e-4
    );
    assert!((mesh.volume() - 4000.).abs() < 0.01);
    let single = convert(&session, Selection::Subset(vec![id]), Target::Ipt);
    let round = open("single.ipt", &single, &[], Limits::default()).unwrap();
    let placed = convert(&round, Selection::Whole, Target::StlBinary);
    let restored = read_stl(&placed, FileUnit::Millimeter).unwrap();
    assert_eq!(restored.bounds().unwrap(), mesh.bounds().unwrap());
    assert!((restored.volume() - 4000.).abs() < 0.01);
}

#[test]
fn nested_rotation_moves_the_child_origin_and_multi_body_parts_keep_both_solids() {
    let mut file = CompoundFile::open(Cursor::new(fixed(0.))).unwrap();
    let mut other = CompoundFile::open(Cursor::new(fixed(30.))).unwrap();
    for stream_name in ["Mbrep", "Bbrep"] {
        let path = format!("/RSeStorage/{stream_name}");
        file.create_stream(format!("{path}2"))
            .unwrap()
            .write_all(&stream(&mut other, &path))
            .unwrap();
    }
    file.remove_stream("/RSeStorage/RSeSegInfo").unwrap();
    let pair = file.into_inner().into_inner();
    let inside = assembly(&[(
        "pair.ipt",
        "pair",
        [[1., 0., 0., 3.], [0., 0., -1., 0.], [0., 1., 0., 0.]],
    )]);
    let root = assembly(&[(
        "inside.IAM",
        "frame",
        [[0., -1., 0., 6.], [1., 0., 0., 0.], IDENTITY[2]],
    )]);
    sample("pair.ipt", &pair);
    sample("inside.iam", &inside);
    sample("nested.iam", &root);
    let session = open(
        "nested.iam",
        &root,
        &[("inside.iam", &inside), ("pair.ipt", &pair)],
        Limits::default(),
    )
    .unwrap();
    assert_eq!(session.inspect().definitions.known, 2);
    let bytes = convert(&session, Selection::Whole, Target::StlBinary);
    let mesh = read_stl(&bytes, FileUnit::Millimeter).unwrap();
    assert_eq!(mesh.bounds().unwrap().low, v3(60., 30., 0.));
    assert_eq!(mesh.bounds().unwrap().high, v3(70., 80., 20.));
    assert!((mesh.volume() - 8000.).abs() < 0.001);
}

#[test]
fn missing_ambiguous_cyclic_and_non_rigid_members_are_refused() {
    let part = fixed(0.);
    let root = assembly(&[("/outside/plate.ipt", "left", IDENTITY)]);
    let invalid = |root: &[u8], deps: &[(&str, &[u8])], why: &str| {
        let err = open("root.iam", root, deps, Limits::default()).unwrap_err();
        assert!(
            matches!(
                err,
                ExchangeError::InvalidSource {
                    reason: Refusal::InvalidInput { .. },
                    ..
                }
            ) && err.to_string().contains(why),
            "{err}"
        );
    };
    let err = open("root.iam", &root, &[], Limits::default()).unwrap_err();
    assert!(
        matches!(
            &err,
            ExchangeError::InvalidSource {
                reason: Refusal::MissingMembers { members, skipped },
                ..
            } if members == &["plate.ipt"] && skipped.is_empty()
        ) && err
            .to_string()
            .contains("missing supplied member plate.ipt"),
        "{err}"
    );
    invalid(
        &root,
        &[("a/plate.ipt", &part), ("b/PLATE.ipt", &part)],
        "ambiguous",
    );
    let cycle = assembly(&[("sub.iam", "sub", IDENTITY)]);
    let child = assembly(&[("root.iam", "parent", IDENTITY)]);
    invalid(&cycle, &[("sub.iam", &child)], "cyclic assembly");
    for matrix in [
        [[-1., 0., 0., 0.], IDENTITY[1], IDENTITY[2]],
        [[1., 0.1, 0., 0.], IDENTITY[1], IDENTITY[2]],
    ] {
        let bad = assembly(&[("plate.ipt", "bad", matrix)]);
        invalid(&bad, &[("plate.ipt", &part)], "placement");
    }
    let empty = assembly(&[]);
    invalid(&empty, &[], "no component occurrences");
    let suppressed = replace(root, "/RSeStorage/B0", |data| {
        repack(data, false, |raw| raw.fill(0));
    });
    invalid(
        &suppressed,
        &[("plate.ipt", &part)],
        "missing or suppressed placement",
    );
}

#[test]
fn truncated_and_damaged_streams_fail_before_selection() {
    let part = fixed(0.);
    let malformed = |bytes: &[u8], why: &str| {
        let error = open("plate.ipt", bytes, &[], Limits::default()).unwrap_err();
        assert!(
            matches!(
                error,
                ExchangeError::InvalidSource {
                    reason: Refusal::InvalidInput { .. },
                    ..
                }
            ) && error.to_string().contains(why),
            "{error}"
        );
    };
    malformed(&part[..150], "reading plate.ipt");
    for zstd in [false, true] {
        let damaged = replace(part.clone(), BREP, |data| {
            repack(data, zstd, |_| {});
            data.truncate(data.len() - 2);
        });
        malformed(&damaged, "PmBRepSegment bulk");
    }
    for (find, why) in [
        ("ASM BinaryFile4", "signature"),
        ("body", "no active SAB body"),
        ("data", "SAB"),
    ] {
        let bad = replace(part.clone(), BREP, |data| {
            repack(data, false, |raw| {
                let offset = raw
                    .windows(find.len())
                    .rposition(|w| w == find.as_bytes())
                    .unwrap();
                raw[offset] ^= 1;
            })
        });
        malformed(&bad, why);
    }
}

#[test]
fn admission_expansion_placed_encoded_and_stop_limits_are_independent() {
    let part = fixed(0.);
    let pair = assembly(&[("plate.ipt", "a", IDENTITY), ("plate.ipt", "b", OBLIQUE)]);
    let run = |limits| open("pair.iam", &pair, &[("plate.ipt", &part)], limits);
    assert!(matches!(
        run(Limits {
            input_bytes: part.len() + pair.len() - 1,
            ..Default::default()
        }),
        Err(ExchangeError::Refused(Refusal::LimitExceeded))
    ));
    for zstd in [true, false] {
        let bomb = replace(part.clone(), BREP, |data| {
            repack(data, zstd, |raw| raw.resize(2 << 20, 0))
        });
        let limits = Limits {
            expanded_bytes: 128 << 10,
            ..Default::default()
        };
        assert!(bomb.len() < limits.expanded_bytes);
        assert!(matches!(
            open("bomb.ipt", &bomb, &[], limits),
            Err(ExchangeError::InvalidSource {
                reason: Refusal::LimitExceeded,
                ..
            })
        ));
    }
    let session = run(Limits {
        triangles: 12,
        ..Default::default()
    })
    .unwrap();
    let plan = |session: &Session, target| {
        session
            .plan(
                session.select(Selection::Whole).unwrap(),
                target,
                Policy::Standard,
            )
            .map(|_| ())
    };
    assert_eq!(plan(&session, Target::Glb), Err(Refusal::LimitExceeded));
    let session = run(Limits {
        encoded_triangles: 12,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(plan(&session, Target::Glb), Ok(()));
    assert_eq!(
        plan(&session, Target::StlBinary),
        Err(Refusal::LimitExceeded)
    );
    let budget = Budget {
        stop: Some(Arc::new(AtomicBool::new(true))),
        ..Default::default()
    };
    assert!(matches!(
        run(Limits {
            budget,
            ..Default::default()
        }),
        Err(ExchangeError::Budget(feruscad_kernel::Limit::Stopped))
    ));
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn registry_identifies_unnamed_documents_despite_renamed_segments() {
    let part = fixed(0.);
    let stack = assembly(&[
        ("plate.ipt", "lower", IDENTITY),
        (
            "plate.ipt",
            "upper",
            [IDENTITY[0], IDENTITY[1], [0., 0., 1., 1.2]],
        ),
    ]);
    let part = replace(part, "/RSeStorage/Mbrep", |bytes| {
        bytes[51..55].copy_from_slice(&utf16("XX"));
    });
    let part_session = open("noext", &part, &[], Limits::default()).unwrap();
    assert_eq!(part_session.inspect().format, Format::Ipt);
    let stack = replace(stack, "/RSeStorage/M0", |bytes| {
        bytes[51..55].copy_from_slice(&utf16("XX"));
    });
    let deps = [("plate.ipt", part.as_slice())];
    for name in ["noext", "stack.unknown"] {
        let session = open(name, &stack, &deps, Limits::default()).unwrap();
        let inv = session.inspect();
        assert_eq!(inv.format, Format::Iam);
        assert_eq!(
            inv.items[0].occurrences,
            ["body1@lower[1]", "body1@upper[2]"]
        );
        assert!(
            inv.transfers
                .iter()
                .any(|t| t.reason == "inventor_assembly_design_omitted")
        );
        let stl = convert(&session, Selection::Whole, Target::StlBinary);
        let mesh = read_stl(&stl, FileUnit::Millimeter).unwrap();
        assert_eq!(mesh.bounds().unwrap().high, v3(20., 20., 22.));
    }
}

fn with_records(
    bytes: Vec<u8>,
    token: &str,
    major: u8,
    records: &[([u8; 16], Vec<u8>)],
) -> Vec<u8> {
    let mut table = vec![0; 14];
    let mut bulk = vec![];
    let count = records.len() as u32;
    table.extend(count.to_le_bytes());
    for (index, (_, payload)) in records.iter().enumerate() {
        let len = payload.len() as u32;
        table.extend((0x8000_0000 | len).to_le_bytes());
        bulk.extend((256 + index as u32).to_le_bytes());
        bulk.extend(payload);
        bulk.extend(len.to_le_bytes());
        if major > 18 {
            bulk.push(0);
        }
    }
    bulk.extend([255; 4]);
    for n in [4 + 4 * count, 0, 4, 0, 4, count] {
        table.extend(n.to_le_bytes());
    }
    for (id, _) in records {
        table.extend(id);
        table.extend([0; 12]);
    }
    let bytes = replace(bytes, &format!("/RSeStorage/M{token}"), |data| {
        data[41] = major;
        data.truncate(metadata_offset(data));
        let mut encoder = ZlibEncoder::new(vec![1], Compression::fast());
        encoder.write_all(&table).unwrap();
        data.extend(encoder.finish().unwrap());
    });
    replace(bytes, &format!("/RSeStorage/B{token}"), |data| {
        repack(data, major == 30, |raw| *raw = bulk);
    })
}

fn part_carriers(part: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut file = CompoundFile::open(Cursor::new(part.to_vec())).unwrap();
    let mut bulk = vec![];
    let mut meta = vec![];
    let raw = stream(&mut file, BREP);
    ZlibDecoder::new(&raw[18..]).read_to_end(&mut bulk).unwrap();
    let raw = stream(&mut file, "/RSeStorage/Mbrep");
    ZlibDecoder::new(&raw[metadata_offset(&raw) + 1..])
        .read_to_end(&mut meta)
        .unwrap();
    let size = u32::from_le_bytes(meta[18..22].try_into().unwrap()) & 0x7fff_ffff;
    let carrier = bulk[4..4 + size as usize].to_vec();
    assert!(carrier[14..].starts_with(b"ASM BinaryFile4"));
    let mut empty = carrier.clone();
    let body = empty.windows(6).position(|s| s == b"\x0d\x04body").unwrap();
    let end = empty.windows(5).rposition(|s| s == b"\x0e\x03End").unwrap();
    empty.drain(body..end);
    (carrier, empty)
}

#[test]
fn assembly_bookkeeping_is_allowed_but_named_or_embedded_bodies_are_refused() {
    const LINK: [u8; 16] = 0x21750fccd1112780e38619962259017au128.to_be_bytes();
    const KERNEL: [u8; 16] = 0x5c5945f6d5113313100060a6bba647b5u128.to_be_bytes();
    let stack = assembly(&[("plate.ipt", "lower", IDENTITY)]);
    let stack = replace(stack, "/RSeStorage/RSeSegInfo", |registry| {
        let old = utf16("AmDcSegmentType");
        let pos = registry.windows(old.len()).position(|s| s == old).unwrap();
        registry.splice(
            pos - 4..pos + old.len(),
            17u32
                .to_le_bytes()
                .into_iter()
                .chain(utf16("AmBREPSegmentType")),
        );
    });
    let part = fixed(0.);
    let (carrier, empty) = part_carriers(&part);
    let run = |bytes: &[u8]| {
        open(
            "stack.iam",
            bytes,
            &[("plate.ipt", &part)],
            Limits::default(),
        )
    };
    let mut records = vec![
        (KERNEL, vec![]),
        (LINK, vec![0; 23]),
        ([3; 16], vec![0; 24]),
        ([4; 16], vec![0; 24]),
        ([5; 16], vec![0; 24]),
        ([6; 16], vec![0; 24]),
    ];
    for major in [22, 25] {
        let mut blank = empty.clone();
        if major == 22 {
            blank.remove(blank.len() - 9);
        }
        for stream in [blank, vec![0; if major == 22 { 31 } else { 32 }]] {
            records[0].1 = stream;
            let bytes = with_records(stack.clone(), "1", major, &records);
            let session = run(&bytes).unwrap();
            assert_eq!(session.inspect().occurrences.known, 1);
        }
    }
    let empty_table = with_records(stack.clone(), "1", 25, &[]);
    assert_eq!(run(&empty_table).unwrap().inspect().occurrences.known, 1);
    records[1].1[11..15].copy_from_slice(&0x8000_0001u32.to_le_bytes());
    let named = with_records(stack.clone(), "1", 25, &records);
    let error = run(&named).unwrap_err();
    assert!(
        error.to_string().contains("descriptor names body 0"),
        "{error}"
    );
    records[1].1[10] = 4;
    let cosmetic = with_records(stack.clone(), "1", 25, &records);
    assert_eq!(run(&cosmetic).unwrap().inspect().occurrences.known, 1);
    records[1].1.fill(0);
    records[0].1 = carrier;
    let solid = with_records(stack.clone(), "1", 25, &records);
    let error = run(&solid).unwrap_err();
    assert!(
        error.to_string().contains("kernel contains a body"),
        "{error}"
    );
    records[0].1[14] ^= 1;
    let bad = with_records(stack, "1", 25, &records);
    let error = run(&bad).unwrap_err();
    assert!(error.to_string().contains("invalid SAB stream"), "{error}");
}

#[test]
fn assembly_refusal_names_the_link_schema() {
    for schema in [11u16, 15] {
        let root = replace(
            assembly(&[("plate.ipt", "lower", IDENTITY)]),
            "/UFRxDoc",
            |links| {
                links[..2].copy_from_slice(&schema.to_le_bytes());
            },
        );
        let error = open("stack.iam", &root, &[], Limits::default()).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains(&format!("unsupported UFRxDoc schema {schema}")),
            "{message}"
        );
        assert!(
            message.contains("Inventor 2022") && message.contains("schema 15"),
            "{message}"
        );
    }
}

const SKETCH: u32 = 0x3000_0008;
const FEATURE: u32 = 0x3000_0002;

fn design(major: u8, header: usize, sketch_marker: u32, feature_marker: u32) -> Vec<u8> {
    let mut parameter = vec![0; header];
    parameter.extend(6u32.to_le_bytes());
    parameter.extend(utf16("height"));
    parameter.extend([0; 12]);
    parameter.extend(1.25f64.to_le_bytes().repeat(2));
    let prefix = if major >= 28 { 34 } else { 30 };
    let mut sketch = vec![0; prefix];
    let mut feature = vec![0; prefix];
    for word in [sketch_marker, 1, 0, 0x8000_0002] {
        sketch.extend(word.to_le_bytes());
    }
    for word in [feature_marker, 2, 2, 0, 1, 0] {
        feature.extend(word.to_le_bytes());
    }
    let id = |first| {
        [
            first, 0x4d, 0x87, 0x90, 0xd0, 0x11, 0xf8, 0xd1, 0, 8, 0xca, 0xbc, 6, 0x63, 0xdc, 9,
        ]
    };
    with_records(
        fixed(0.),
        "design",
        major,
        &[
            (id(0x11), sketch),
            (id(0x26), parameter),
            (id(0x91), feature),
        ],
    )
}

#[test]
fn parameters_sketches_and_features_follow_the_segment_version() {
    for (major, header) in [
        (15, 22),
        (22, 22),
        (23, 26),
        (24, 26),
        (25, 30),
        (27, 30),
        (28, 34),
        (29, 34),
        (30, 34),
    ] {
        let bytes = design(major, header, SKETCH, FEATURE);
        let session = open("plate.ipt", &bytes, &[], Limits::default()).unwrap();
        let inv = session.inspect();
        assert!(
            inv.transfers
                .iter()
                .any(|t| t.reason == "inventor_inventory"),
            "version {major}"
        );
        let history = &inv.inventor_history[0];
        assert_eq!(history.parameters[0].name, "height");
        assert_eq!(history.parameters[0].stored_values, [1.25; 2]);
        assert_eq!(history.sketches[&1], [2]);
        assert_eq!(history.features[&3], [1, 0]);
    }
}

#[test]
fn unreadable_records_leave_the_other_inventory_entries_intact() {
    for (sketch, feature) in [(SKETCH ^ 1, FEATURE), (SKETCH, FEATURE ^ 1)] {
        let bytes = design(30, 34, sketch, feature);
        let session = open("partial.ipt", &bytes, &[], Limits::default()).unwrap();
        let inv = session.inspect();
        assert!(
            inv.transfers
                .iter()
                .any(|t| t.reason == "inventor_inventory_incomplete")
        );
        assert!(
            !inv.transfers
                .iter()
                .any(|t| t.reason == "inventor_inventory")
        );
        let history = &inv.inventor_history[0];
        assert_eq!(history.parameters[0].name, "height");
        assert_eq!(history.parameters[0].stored_values, [1.25; 2]);
        assert_eq!(history.sketches.contains_key(&1), sketch == SKETCH);
        assert_eq!(history.features.contains_key(&3), feature == FEATURE);
    }
    for bytes in [
        design(31, 38, SKETCH, FEATURE),
        design(30, 38, SKETCH ^ 1, FEATURE ^ 1),
    ] {
        let session = open("future.ipt", &bytes, &[], Limits::default()).unwrap();
        let inv = session.inspect();
        assert!(inv.inventor_history.is_empty());
        assert!(
            inv.transfers
                .iter()
                .any(|t| t.reason == "inventor_inventory_unavailable")
        );
        let stl = convert(&session, Selection::Whole, Target::StlBinary);
        assert!((read_stl(&stl, FileUnit::Millimeter).unwrap().volume() - 4000.).abs() < 0.01);
    }
}

#[test]
fn shared_compound_sector_chains_consume_the_allowance_on_every_read() {
    let root = assembly(&[("plate.ipt", "lower", IDENTITY)]);
    let root = replace(root, "/RSeStorage/M1", |meta| {
        let time = 51 + 2 * "AmDcSegment".len() + 28;
        meta.splice(
            time..time + 4,
            32768u32.to_le_bytes().into_iter().chain([0; 32768]),
        );
    });
    let mut file = CompoundFile::open(Cursor::new(root)).unwrap();
    file.remove_stream("/RSeStorage/RSeSegInfo").unwrap();
    let bulk = stream(&mut file, "/RSeStorage/B1");
    for i in 2..6 {
        file.create_stream(format!("/RSeStorage/M{i}")).unwrap();
        file.create_stream(format!("/RSeStorage/B{i}"))
            .unwrap()
            .write_all(&bulk)
            .unwrap();
    }
    let mut bytes = file.into_inner().into_inner();
    // reuse the starting sector and size of M1 for four more directory entries
    let entry = |data: &[u8], id| {
        data.as_chunks::<128>()
            .0
            .iter()
            .position(|row| row[66] == 2 && row[..6] == [b'M', 0, id, 0, 0, 0])
            .unwrap()
            * 128
    };
    let at = entry(&bytes, b'1');
    for id in b'2'..=b'5' {
        let dest = entry(&bytes, id);
        bytes.copy_within(at + 116..at + 128, dest + 116);
    }
    let part = fixed(0.);
    let run = |expanded_bytes| {
        open(
            "stack.iam",
            &bytes,
            &[("plate.ipt", &part)],
            Limits {
                expanded_bytes,
                ..Default::default()
            },
        )
    };
    assert_eq!(run(256 << 10).unwrap().inspect().occurrences.known, 1);
    assert!(bytes.len() + part.len() < 96 << 10);
    assert!(matches!(
        run(96 << 10),
        Err(ExchangeError::InvalidSource {
            reason: Refusal::LimitExceeded,
            ..
        })
    ));
}

#[test]
fn all_missing_members_are_listed_once_including_nested_references() {
    let frame = assembly(&[("B.ipt", "base", IDENTITY), ("a.ipt", "pin", IDENTITY)]);
    let root = assembly(&[
        ("z.iam", "extra", IDENTITY),
        ("frame.iam", "frame", IDENTITY),
        ("b.IPT", "base", IDENTITY),
    ]);
    let error = open(
        "root.iam",
        &root,
        &[("frame.iam", &frame)],
        Limits::default(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("missing supplied members a.ipt, b.ipt, z.iam"),
        "{error}"
    );
}

const DATABASE: &str = "/RSeStorage/V1/RSeDb";

fn part_ids(part: &[u8]) -> [u8; 32] {
    let mut file = CompoundFile::open(Cursor::new(part.to_vec())).unwrap();
    let mut ids = [0; 32];
    ids[..16].copy_from_slice(&stream(&mut file, DATABASE)[..16]);
    ids[16..].copy_from_slice(&stream(&mut file, "/RSeStorage/RSeDbRevisionInfo")[8..24]);
    let links = stream(&mut file, "/UFRxDoc");
    assert_eq!(&links[140..156], &ids[..16]);
    assert_eq!(&links[120..136], &ids[16..]);
    ids
}

fn stamp(bytes: Vec<u8>, path: &str, ids: [u8; 32]) -> Vec<u8> {
    replace(bytes, "/UFRxDoc", |links| {
        let name = utf16(path);
        let at = links.windows(name.len()).position(|w| w == name).unwrap() + name.len();
        links[at + 22..at + 54].copy_from_slice(&ids);
    })
}

#[test]
fn supplied_member_must_match_the_document_even_after_a_save() {
    let part = editable("pin", 10.);
    let edited = editable("pin", 15.);
    let other = editable("spacer", 15.);
    let ids = part_ids(&part);
    assert_eq!(ids[..16], part_ids(&edited)[..16]);
    assert_ne!(ids[16..], part_ids(&edited)[16..]);
    assert_ne!(ids[..16], part_ids(&other)[..16]);
    let root = stamp(assembly(&[("pin.ipt", "pin", IDENTITY)]), "pin.ipt", ids);
    let load = |bytes: &[u8]| open("root.iam", &root, &[("PIN.IPT", bytes)], Limits::default());
    for bytes in [&part, &edited] {
        assert_eq!(load(bytes).unwrap().inspect().occurrences.known, 1);
    }
    let refuse = |bytes: &[u8], why: &str| {
        let error = load(bytes).unwrap_err();
        let ExchangeError::InvalidSource {
            reason: Refusal::InvalidInput { message },
            inventory,
        } = error
        else {
            panic!("{error}")
        };
        assert!(
            message.contains(why) && message.contains("PIN.IPT"),
            "{message}"
        );
        assert_eq!(inventory.occurrences.known, 0);
    };
    refuse(&other, "document ID mismatch");
    let unknown = replace(part, DATABASE, |bytes| bytes[..16].fill(0));
    refuse(&unknown, "missing document ID");
}

#[test]
fn a_later_reference_checks_a_cached_subassembly_by_document_id() {
    let part = fixed(0.);
    let sub = assembly(&[("pin.ipt", "pin", IDENTITY)]);
    let mut file = CompoundFile::open(Cursor::new(sub)).unwrap();
    file.create_storage("/RSeStorage/V11").unwrap();
    file.create_stream("/RSeStorage/V11/RSeDb")
        .unwrap()
        .write_all(&[7; 16])
        .unwrap();
    let sub = file.into_inner().into_inner();
    let root = assembly(&[
        ("sub.iam", "first", IDENTITY),
        ("next.iam", "next", IDENTITY),
    ]);
    let next = assembly(&[("sub.iam", "second", IDENTITY)]);
    let run = |id| {
        let next = stamp(next.clone(), "sub.iam", [id; 32]);
        open(
            "root.iam",
            &root,
            &[("next.iam", &next), ("sub.iam", &sub), ("pin.ipt", &part)],
            Limits::default(),
        )
    };
    assert_eq!(run(7).unwrap().inspect().occurrences.known, 2);
    let error = run(8).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("document ID mismatch for supplied member sub.iam"),
        "{error}"
    );
}

#[test]
fn duplicate_filename_with_different_document_ids_is_refused() {
    let part = fixed(0.);
    let ids = part_ids(&part);
    let place = |x| [[1., 0., 0., x], IDENTITY[1], IDENTITY[2]];

    // single assembly referencing two different parts with the same basename
    let single = assembly(&[
        (r"C:\left\plate.ipt", "left", place(0.)),
        (r"C:\right\plate.ipt", "right", place(10.)),
    ]);
    let single = stamp(single, r"C:\left\plate.ipt", ids);
    let single = stamp(single, r"C:\right\plate.ipt", [0xB2; 32]);
    let error = open(
        "root.iam",
        &single,
        &[("plate.ipt", &part)],
        Limits::default(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("different document IDs"),
        "{error}"
    );

    // nested subassemblies referencing two different parts with the same basename
    let left = stamp(
        assembly(&[(r"C:\left\Part1.ipt", "body", IDENTITY)]),
        r"C:\left\Part1.ipt",
        ids,
    );
    let right_diff = stamp(
        assembly(&[(r"C:\right\Part1.ipt", "body", IDENTITY)]),
        r"C:\right\Part1.ipt",
        [0xB2; 32],
    );
    let right_same = stamp(
        assembly(&[(r"C:\right\Part1.ipt", "body", IDENTITY)]),
        r"C:\right\Part1.ipt",
        ids,
    );
    let top = assembly(&[("left.iam", "l", place(0.)), ("right.iam", "r", place(10.))]);
    let error = open(
        "top.iam",
        &top,
        &[
            ("left.iam", &left),
            ("right.iam", &right_diff),
            ("Part1.ipt", &part),
        ],
        Limits::default(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("different document IDs"),
        "{error}"
    );

    // matching document IDs across subassemblies still open cleanly
    let session = open(
        "top.iam",
        &top,
        &[
            ("left.iam", &left),
            ("right.iam", &right_same),
            ("Part1.ipt", &part),
        ],
        Limits::default(),
    )
    .unwrap();
    assert_eq!(session.inspect().occurrences.known, 2);
}

#[test]
fn non_final_kind_3_body_is_skipped_and_reported() {
    const LINK: [u8; 16] = 0x21750fccd1112780e38619962259017au128.to_be_bytes();
    const KERNEL: [u8; 16] = 0x5c5945f6d5113313100060a6bba647b5u128.to_be_bytes();
    let descriptor = |kind: u8, carrier: u32, key: i32| {
        let mut r = vec![0; 10];
        r.push(kind);
        r.extend((0x8000_0000 | carrier).to_le_bytes());
        r.extend(key.to_le_bytes());
        r.extend(43u32.to_le_bytes());
        r
    };
    let sab_rows = |sab: &[u8], shift: i32, key: i32| -> (usize, Vec<u8>, i32) {
        let mut pos = 31usize;
        let mut header_end = 0usize;
        let mut out = vec![];
        let mut row_buf = vec![];
        let mut row = 0i32;
        let mut field = 0usize;
        let mut head = String::new();
        while pos < sab.len() {
            let tag = sab[pos];
            let start = pos;
            pos += 1;
            match tag {
                4 | 12 | 21 => pos += 4,
                6 => pos += 8,
                7 | 13 | 14 => {
                    let n = sab[pos] as usize;
                    if field == 0 && matches!(tag, 13 | 14) {
                        if !head.is_empty() {
                            head.push('-');
                        }
                        head.push_str(&String::from_utf8_lossy(&sab[pos + 1..pos + 1 + n]));
                    }
                    pos += 1 + n;
                }
                10 | 11 | 15 | 16 => {}
                17 => {
                    if row == 0 {
                        header_end = pos;
                    } else {
                        row_buf.push(17);
                        out.extend(&row_buf);
                    }
                    row_buf.clear();
                    row += 1;
                    field = 0;
                    head.clear();
                    continue;
                }
                19 | 20 => pos += 24,
                other => panic!("unexpected SAB tag {other}"),
            }
            if head == "End-of-ASM-data" {
                break;
            }
            let mut token = sab[start..pos].to_vec();
            if field == 1 && head == "body" && tag == 4 {
                token[1..5].copy_from_slice(&key.to_le_bytes());
            } else if tag == 12 {
                let link = i32::from_le_bytes(token[1..5].try_into().unwrap());
                if link > 0 {
                    token[1..5].copy_from_slice(&(link + shift).to_le_bytes());
                }
            }
            if !matches!(tag, 13 | 14) || field > 0 {
                field += 1;
            }
            if row > 0 {
                row_buf.extend(token);
            }
        }
        (header_end, out, row)
    };
    let (a, _) = part_carriers(&fixed(0.));
    let (b, _) = part_carriers(&fixed(30.));
    let (a_sab, b_sab) = (&a[14..a.len() - 18], &b[14..b.len() - 18]);
    let (header_end, first, rows) = sab_rows(a_sab, 0, 1);
    let (_, extra, _) = sab_rows(b_sab, rows - 1, 2);
    let end = a_sab.windows(5).rposition(|w| w == b"\x0e\x03End").unwrap();
    let mut combined = a[..14].to_vec();
    combined.extend(&a_sab[..header_end]);
    combined.extend(first);
    combined.extend(extra);
    combined.extend(&a_sab[end..]);
    combined.extend(&a[a.len() - 18..]);

    // two kind-0 bodies both import (8,000 mm^3)
    let both_final = with_records(
        fixed(0.),
        "brep",
        25,
        &[
            (KERNEL, combined.clone()),
            (LINK, descriptor(0, 1, 1)),
            (LINK, descriptor(0, 1, 2)),
        ],
    );
    let session = open("p.ipt", &both_final, &[], Limits::default()).unwrap();
    assert_eq!(session.inspect().definitions.known, 2);
    let stl = convert(&session, Selection::Whole, Target::StlBinary);
    assert!((read_stl(&stl, FileUnit::Millimeter).unwrap().volume() - 8000.).abs() < 0.05);

    // second body marked kind 3 is skipped and reported (4,000 mm^3)
    let one_construction = with_records(
        fixed(0.),
        "brep",
        25,
        &[
            (KERNEL, combined.clone()),
            (LINK, descriptor(0, 1, 1)),
            (LINK, descriptor(3, 1, 2)),
        ],
    );
    let session = open("p.ipt", &one_construction, &[], Limits::default()).unwrap();
    assert_eq!(session.inspect().definitions.known, 1);
    assert!(
        session
            .inspect()
            .transfers
            .iter()
            .any(|t| t.reason == "inventor_non_final_body_skipped")
    );
    let stl = convert(&session, Selection::Whole, Target::StlBinary);
    assert!((read_stl(&stl, FileUnit::Millimeter).unwrap().volume() - 4000.).abs() < 0.05);

    // unknown kind 2 is refused
    let unknown_kind = with_records(
        fixed(0.),
        "brep",
        25,
        &[
            (KERNEL, combined.clone()),
            (LINK, descriptor(0, 1, 1)),
            (LINK, descriptor(2, 1, 2)),
        ],
    );
    let error = open("p.ipt", &unknown_kind, &[], Limits::default()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unsupported Inventor body descriptor kind 2"),
        "{error}"
    );

    // undescribed second body alongside a described body is refused
    let missing_desc = with_records(
        fixed(0.),
        "brep",
        25,
        &[(KERNEL, combined), (LINK, descriptor(0, 1, 1))],
    );
    let error = open("p.ipt", &missing_desc, &[], Limits::default()).unwrap_err();
    assert!(error.to_string().contains("no kind descriptor"), "{error}");
}

#[test]
fn suppressed_occurrence_with_saved_placement_is_omitted_and_reported() {
    const OCCURRENCE: [u8; 16] = 0x604d8790d011f8d10008cabc0663dc09u128.to_be_bytes();
    const STATE: [u8; 16] = 0x614d8790d011f8d10008cabc0663dc09u128.to_be_bytes();
    let part = fixed(0.);
    let root = assembly(&[
        ("plate.ipt", "kept", IDENTITY),
        (
            "plate.ipt",
            "hidden",
            [[1., 0., 0., 5.], IDENTITY[1], IDENTITY[2]],
        ),
    ]);
    let occurrence = |id: u32, state_rec: u32| {
        let mut r = vec![0; 30];
        for n in [
            0x3000_0002u32,
            0,
            id,
            0x3000_0002,
            1,
            0,
            0,
            0x8000_0000 | state_rec,
            0,
        ] {
            r.extend(n.to_le_bytes());
        }
        r.extend([0, 2]);
        r.extend(id.to_le_bytes());
        r.extend(3u32.to_le_bytes());
        r.extend(utf16("DCx"));
        r.extend([1, 0]);
        r
    };
    let state = |flags: u32| {
        let mut r = vec![0; 10];
        r.extend(flags.to_le_bytes());
        r
    };
    let bytes = with_records(
        root,
        "1",
        25,
        &[
            (OCCURRENCE, occurrence(1, 2)),
            (STATE, state(0)),
            (OCCURRENCE, occurrence(2, 4)),
            (STATE, state(0x100)),
        ],
    );
    let session = open(
        "root.iam",
        &bytes,
        &[("plate.ipt", &part)],
        Limits::default(),
    )
    .unwrap();
    let inv = session.inspect();
    assert_eq!(inv.occurrences.known, 1);
    assert_eq!(inv.items[0].occurrences, vec!["body1@kept[1]"]);
    assert!(
        inv.transfers
            .iter()
            .any(|t| t.reason == "inventor_suppressed_occurrence" && t.item == "hidden[2]")
    );
    let stl = convert(&session, Selection::Whole, Target::StlBinary);
    assert!((read_stl(&stl, FileUnit::Millimeter).unwrap().volume() - 4000.).abs() < 0.05);
}

#[test]
fn family_member_link_flag_0x20_parses_extra_fields() {
    let part = fixed(0.);
    let place = |x| [[1., 0., 0., x], IDENTITY[1], IDENTITY[2]];
    let root = assembly(&[
        ("bolt.ipt", "first", place(0.)),
        ("plate.ipt", "second", place(5.)),
    ]);
    let root = replace(root, "/UFRxDoc", |links| {
        let name = utf16("bolt.ipt");
        let at = links.windows(name.len()).position(|w| w == name).unwrap() + name.len();
        // flags is at +54 (fixed block) + 12 (index, occ_count, version) = +66
        let flags_at = at + 66;
        let flags = u32::from_le_bytes(links[flags_at..flags_at + 4].try_into().unwrap());
        links[flags_at..flags_at + 4].copy_from_slice(&(flags | 0x20).to_le_bytes());
        let mut extra = vec![];
        extra.extend(5u32.to_le_bytes());
        extra.extend(utf16("M6x20"));
        extra.extend(7u32.to_le_bytes());
        links.splice(flags_at + 4..flags_at + 4, extra);
    });
    let session = open(
        "root.iam",
        &root,
        &[("bolt.ipt", &part), ("plate.ipt", &part)],
        Limits::default(),
    )
    .unwrap();
    assert_eq!(session.inspect().occurrences.known, 2);
}

#[test]
fn cosmetic_weld_wire_body_is_omitted_while_solid_body_is_refused() {
    const LINK: [u8; 16] = 0x21750fccd1112780e38619962259017au128.to_be_bytes();
    const KERNEL: [u8; 16] = 0x5c5945f6d5113313100060a6bba647b5u128.to_be_bytes();
    let stack = assembly(&[("plate.ipt", "lower", IDENTITY)]);
    let stack = replace(stack, "/RSeStorage/RSeSegInfo", |registry| {
        let old = utf16("AmDcSegmentType");
        let pos = registry.windows(old.len()).position(|s| s == old).unwrap();
        registry.splice(
            pos - 4..pos + old.len(),
            17u32
                .to_le_bytes()
                .into_iter()
                .chain(utf16("AmBREPSegmentType")),
        );
    });
    let part = fixed(0.);
    let (carrier, empty) = part_carriers(&part);
    // build a wire-only body (lump link = -1, body key = 1) inside the empty carrier
    let end = empty.windows(5).rposition(|w| w == b"\x0e\x03End").unwrap();
    let mut wire = empty[..end].to_vec();
    wire.extend(b"\x0d\x04body");
    wire.push(12);
    wire.extend((-1i32).to_le_bytes()); // attribute
    wire.push(4);
    wire.extend(1i32.to_le_bytes()); // body key = 1
    wire.push(4);
    wire.extend(0i32.to_le_bytes());
    for _ in 0..3 {
        wire.push(12);
        wire.extend((-1i32).to_le_bytes()); // lump, wire, transform = -1
    }
    wire.push(17);
    wire.extend(&empty[end..]);

    let mut desc = vec![0; 10];
    desc.push(4); // cosmetic weld
    desc.extend(0x8000_0001u32.to_le_bytes()); // carrier 1
    desc.extend(1i32.to_le_bytes()); // key 1
    desc.extend(43u32.to_le_bytes());

    let wire_weld = with_records(
        stack.clone(),
        "1",
        25,
        &[(KERNEL, wire), (LINK, desc.clone())],
    );
    let session = open(
        "stack.iam",
        &wire_weld,
        &[("plate.ipt", &part)],
        Limits::default(),
    )
    .unwrap();
    assert_eq!(session.inspect().occurrences.known, 1);
    assert!(
        session
            .inspect()
            .transfers
            .iter()
            .any(|t| t.reason == "inventor_cosmetic_weld_omitted")
    );

    // a solid body with faces is still refused even if tagged state 4
    let solid_weld = with_records(stack, "1", 25, &[(KERNEL, carrier), (LINK, desc)]);
    let error = open(
        "stack.iam",
        &solid_weld,
        &[("plate.ipt", &part)],
        Limits::default(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("kernel contains a body"),
        "{error}"
    );
}

#[test]
fn version_15_record_numbers_count_only_stored_records() {
    let id = [
        0x26, 0x4d, 0x87, 0x90, 0xd0, 0x11, 0xf8, 0xd1, 0, 8, 0xca, 0xbc, 6, 0x63, 0xdc, 9,
    ];
    let make = |major: u8| {
        let mut parameter = vec![0; 22];
        parameter.extend(6u32.to_le_bytes());
        parameter.extend(utf16("height"));
        parameter.extend([0; 12]);
        parameter.extend(1.25f64.to_le_bytes().repeat(2));
        let mut table = vec![0; 14];
        // two block slots: slot 0 is unstored (0), slot 1 is stored (len | 0x8000_0000)
        table.extend(2u32.to_le_bytes());
        table.extend(0u32.to_le_bytes());
        table.extend((0x8000_0000 | parameter.len() as u32).to_le_bytes());
        for n in [12u32, 0, 4, 0, 4, 1] {
            table.extend(n.to_le_bytes());
        }
        table.extend(id);
        table.extend([0; 12]);
        let mut bulk = vec![];
        bulk.extend(256u32.to_le_bytes());
        bulk.extend(&parameter);
        bulk.extend((parameter.len() as u32).to_le_bytes());
        bulk.extend([255; 4]);
        let bytes = replace(fixed(0.), "/RSeStorage/Mdesign", |data| {
            data[41] = major;
            data.truncate(metadata_offset(data));
            let mut encoder = ZlibEncoder::new(vec![1], Compression::fast());
            encoder.write_all(&table).unwrap();
            data.extend(encoder.finish().unwrap());
        });
        replace(bytes, "/RSeStorage/Bdesign", |data| {
            repack(data, false, |raw| *raw = bulk);
        })
    };
    let v15 = open("v15.ipt", &make(15), &[], Limits::default()).unwrap();
    assert_eq!(v15.inspect().inventor_history[0].parameters[0].record, 1);
    let v16 = open("v16.ipt", &make(16), &[], Limits::default()).unwrap();
    assert_eq!(v16.inspect().inventor_history[0].parameters[0].record, 2);
}
