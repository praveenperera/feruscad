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
        ParametricModel, PlannedLoop, PlannedPart, PlannedPoint, PlannedRule, PlannedSketch,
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

fn editable() -> Vec<u8> {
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
    let part = PlannedPart {
        name: key("plate"),
        first: FirstFeature {
            name: key("base"),
            work: FirstWork::Pad {
                on: PlaneName::Xy,
                sketch,
                height: Formula::parameter(key("height")),
                origin: Default::default(),
            },
        },
        then: vec![],
    };
    let model = ParametricModel::new(
        key("model"),
        ModelParts {
            parameters: Parameters::new(vec![(key("height"), Formula::mm(10.))]).unwrap(),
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
    let bytes = editable();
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

fn zstd_metadata(data: &mut Vec<u8>) {
    let count = |offset| u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap()) as usize;
    let mut offset = 51 + 2 * count(47) + 28;
    for _ in 0..2 {
        offset += 4 + count(offset);
    }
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
    invalid(&root, &[], "missing supplied member plate.ipt");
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
            input_bytes: 128 << 10,
            ..Default::default()
        };
        assert!(bomb.len() < limits.input_bytes);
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
