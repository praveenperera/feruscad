//! Synthetic designs and an opt-in, hash-checked offline Fusion corpus
#![cfg(feature = "fusion")]

#[path = "../../cli/tests/shared/fusion.rs"]
mod fusion;

use feruscad_exchange::{
    Exchange, ExchangeError, FileUnit, FusionCurve, FusionDimension, FusionExpression,
    FusionHistory, FusionNode, FusionOperation, FusionRead, FusionReference, FusionValue, Inputs,
    Limits, Origin, Outcome, Policy, Selection, Session, Target, write_fusion,
};
use feruscad_files::{
    parametric::{
        FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Parameters,
        ParametricModel, PlannedLoop, PlannedPart, PlannedPoint, PlannedRule, PlannedSketch,
        StepOrigin,
    },
    read_stl,
};
use feruscad_kernel::{PlaneName, v2};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

fn plate() -> Vec<u8> {
    let key = |s: &str| s.parse::<Key>().unwrap();
    let width = key("width");
    let half = key("half");
    let parameters = Parameters::new(vec![
        (width.clone(), Formula::mm(60.)),
        (half.clone(), Formula::of(&width) / 2.),
    ])
    .unwrap();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(key);
    let sketch = PlannedSketch::new(
        [
            (a.clone(), 0., 0.),
            (b.clone(), 60., 0.),
            (c.clone(), 60., 30.),
            (d.clone(), 0., 30.),
        ]
        .map(|(name, x, y)| PlannedPoint {
            name,
            near: v2(x, y),
        })
        .to_vec(),
        vec![
            PlannedRule::At {
                point: a.clone(),
                x: Formula::mm(0.),
                y: Formula::mm(0.),
            },
            PlannedRule::Horizontal {
                a: a.clone(),
                b: b.clone(),
            },
            PlannedRule::Vertical {
                a: b.clone(),
                b: c.clone(),
            },
            PlannedRule::Horizontal {
                a: d.clone(),
                b: c.clone(),
            },
            PlannedRule::Vertical {
                a: a.clone(),
                b: d.clone(),
            },
            PlannedRule::Distance {
                a: a.clone(),
                b: b.clone(),
                length: Formula::of(&width),
            },
            PlannedRule::Distance {
                a: a.clone(),
                b: d.clone(),
                length: Formula::of(&half),
            },
        ],
        PlannedLoop::Polygon(vec![a, b, c, d]),
        Vec::new(),
    )
    .unwrap();
    let model = ParametricModel::new(
        key("design"),
        ModelParts {
            parameters,
            parts: vec![PlannedPart {
                name: key("plate"),
                first: FirstFeature {
                    name: key("pad"),
                    work: FirstWork::Pad {
                        on: PlaneName::Xy,
                        sketch,
                        height: Formula::mm(10.),
                        origin: StepOrigin::Authored,
                    },
                },
                then: vec![],
            }],
            ..Default::default()
        },
    )
    .unwrap();
    write_fusion(
        &model.rebuild().unwrap(),
        &key("plate"),
        HistoryMode::Strict,
    )
    .unwrap()
    .bytes
}

fn open(name: &str, bytes: &[u8]) -> Result<Session, ExchangeError> {
    Exchange::open(Inputs::new(name, bytes), Limits::default())
}

fn convert(s: &Session, selection: Selection, target: Target) -> Result<Vec<u8>, ExchangeError> {
    let mut bytes = Vec::new();
    s.plan(s.select(selection)?, target, Policy::Standard)?
        .execute(&mut bytes, |_| {})?;
    Ok(bytes)
}

#[test]
fn inspect_plate_with_bound_sketch_dimensions() {
    let s = open("plate.f3d", &plate()).unwrap();
    let inv = s.inspect();
    let h = inv.fusion_history.as_ref().unwrap();
    let named = |name| {
        h.parameters
            .iter()
            .find(|p| p.name.as_deref() == Some(name))
            .unwrap()
    };
    let width = named("width");
    let half = named("half");
    assert_eq!(width.origin, Origin::Imported);
    assert_eq!(width.value, Some(FusionValue::Number(60.)));
    assert_eq!(width.quantity, Some([1, 0, 0, 0]));
    assert!(matches!(width.expression, FusionExpression::Literal { .. }));
    assert_eq!(half.value, Some(FusionValue::Number(30.)));
    assert_eq!(width.unit.as_deref(), Some("mm"));
    let FusionExpression::Formula {
        text, references, ..
    } = &half.expression
    else {
        panic!("expected half-width formula")
    };
    assert_eq!(text, "$0 / 2");
    assert!(matches!(references.as_slice(), [FusionReference::Parameter(id)] if *id == width.id));
    assert!(
        h.dependencies
            .iter()
            .any(|e| e.via == FusionRead::Expression
                && e.origin == Origin::Imported
                && e.reader == FusionNode::Parameter(half.id.clone())
                && e.target == FusionNode::Parameter(width.id.clone()))
    );
    assert!(
        h.dependencies
            .iter()
            .any(|e| e.via == FusionRead::State && e.origin == Origin::Inferred)
    );
    assert_eq!(h.sketches.len(), 1);
    let sketch = &h.sketches[0];
    assert_eq!(
        sketch
            .entities
            .iter()
            .filter(|e| e.kind == Some(FusionCurve::Line))
            .count(),
        4
    );
    assert!(
        sketch
            .constraints
            .iter()
            .any(|c| c.origin == Origin::Imported && c.kind == "horizontal")
    );
    assert!(sketch.constraints.iter().any(|c| {
        c.entities.len() == 2
            && matches!(&c.dimension, Some(FusionDimension::Parameter(id)) if *id == width.id)
    }));
    assert_eq!(h.features.len(), 2);
    assert_eq!(h.timelines.len(), 1);
    let timeline = &h.timelines[0];
    assert_eq!(timeline.steps.len(), 2);
    assert_eq!(timeline.steps[0].feature, sketch.owner);
    assert_eq!(timeline.steps[1].ordinal, Some(1));
    assert!(h.features.iter().any(|f| {
        f.id == timeline.steps[1].feature
            && matches!(&f.operation, FusionOperation::Typed(kind) if kind == "extrude")
    }));
    assert!(!timeline.steps[1].rolled_back);
    assert!(timeline.problems.is_empty());
    let json = serde_json::to_value(inv).unwrap();
    assert_eq!(json["fusion_history"]["sketches"][0]["id"], sketch.id);
    assert_eq!(
        json["fusion_history"]["timelines"][0]["steps"][1]["ordinal"],
        1
    );
    for prop in [
        "timeline",
        "sketches",
        "constraints",
        "parameters",
        "joints",
    ] {
        assert!(inv.transfers.iter().any(|t| {
            t.property == prop
                && t.outcome == Outcome::Unsupported
                && t.consequence
                    .as_deref()
                    .unwrap()
                    .contains(&format!("Fusion {prop} omitted"))
        }));
    }
    let step = convert(&s, Selection::Whole, Target::Step).unwrap();
    let other = open("plate.step", &step).unwrap();
    assert_eq!(other.inspect().definitions.known, 1);
    assert!(
        serde_json::to_value(other.inspect())
            .unwrap()
            .get("fusion_history")
            .is_none()
    );
}

#[test]
fn assembly_keeps_history_and_rotates_the_plate() {
    let cube = fusion::cube();
    let placed = fusion::assembly(&cube, Some(&plate()));
    let s = open("placed.f3z", &placed).unwrap();
    assert_eq!(s.inspect().occurrences.known, 2);
    assert_eq!(
        s.inspect().fusion_history.as_ref().unwrap().sketches.len(),
        1
    );
    let stl = convert(
        &s,
        Selection::Subset(vec!["body-2.1".into()]),
        Target::StlBinary,
    )
    .unwrap();
    let bounds = read_stl(&stl, FileUnit::Millimeter)
        .unwrap()
        .bounds()
        .unwrap();
    let (a, b) = (bounds.low, bounds.high);
    for (got, want) in [a.x, a.y, a.z, b.x, b.y, b.z]
        .into_iter()
        .zip([170., 20., 30., 200., 80., 40.])
    {
        assert!((got - want).abs() < 1e-3, "{bounds:?}");
    }
    let missing = fusion::assembly(&cube, None);
    let ExchangeError::InvalidSource { inventory, .. } = open("missing.f3z", &missing).unwrap_err()
    else {
        panic!("expected inventory")
    };
    let paths: Vec<_> = inventory
        .transfers
        .iter()
        .filter(|t| t.reason == "unresolved_path")
        .collect();
    assert_eq!(paths.len(), 1);
    assert_eq!(
        inventory.occurrences.unknown, 1,
        "{:?}",
        inventory.transfers
    );
    let detail: serde_json::Value =
        serde_json::from_str(paths[0].consequence.as_ref().unwrap()).unwrap();
    assert_eq!(detail["reason"], "ExternalOrCloudOnly");
    assert_eq!(detail["detail"]["path"], "block.f3d");
}

fn rewrite(
    bytes: &[u8],
    mut change: impl FnMut(&str, &mut Vec<u8>),
    extra: &[(&str, &[u8])],
) -> Vec<u8> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        change(&entry.name().unwrap(), &mut data);
        output
            .start_file(entry.name().unwrap(), SimpleFileOptions::default())
            .unwrap();
        output.write_all(&data).unwrap();
    }
    for &(name, data) in extra {
        output
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        output.write_all(data).unwrap();
    }
    output.finish().unwrap().into_inner()
}

#[test]
fn omitted_paramesh_does_not_hide_package_history() {
    let part = rewrite(&plate(), |_, _| {}, &[("body.paramesh", b"omitted")]);
    let s = open("mesh.f3z", &fusion::assembly(&fusion::cube(), Some(&part))).unwrap();
    assert_eq!(
        s.inspect().fusion_history.as_ref().unwrap().sketches.len(),
        1
    );
    assert!(
        s.inspect()
            .transfers
            .iter()
            .any(|t| t.item == "body.paramesh" && t.reason == "fusion_mesh_omitted")
    );
}

fn counts(h: &FusionHistory) -> [usize; 12] {
    [
        h.parameters.len(),
        h.parameters
            .iter()
            .filter(|p| {
                matches!(
                    p.expression,
                    FusionExpression::Formula { .. } | FusionExpression::Source { .. }
                )
            })
            .count(),
        h.sketches.len(),
        h.sketches.iter().map(|s| s.entities.len()).sum(),
        h.sketches.iter().map(|s| s.constraints.len()).sum(),
        h.features.len(),
        h.timelines.len(),
        h.timelines
            .iter()
            .flat_map(|t| &t.steps)
            .filter(|s| s.rolled_back)
            .count(),
        h.dependencies
            .iter()
            .filter(|e| e.origin == Origin::Imported)
            .count(),
        h.dependencies
            .iter()
            .filter(|e| e.origin == Origin::Inferred)
            .count(),
        h.joints.len(),
        h.articulations.len(),
    ]
}

fn sha256(bytes: &[u8]) -> String {
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    String::from_utf8(result.stdout).unwrap()[..64].to_owned()
}

#[test]
#[ignore = "requires FUSION_CORPUS_DIR, FUSION_MANIFEST and sha256sum"]
fn cleared_fusion_corpus() {
    let dir = PathBuf::from(std::env::var_os("FUSION_CORPUS_DIR").unwrap());
    let manifest = fs::read_to_string(std::env::var_os("FUSION_MANIFEST").unwrap()).unwrap();
    let out = std::env::var_os("FUSION_STEP_DIR").map(PathBuf::from);
    let mut files = BTreeMap::new();
    let mut keep = 0;
    for row in manifest.lines().skip(1) {
        let fields: Vec<_> = row.split('\t').collect();
        let &[source, _, license, hash, _, action] = fields.as_slice() else {
            panic!("invalid fixture manifest row {row}");
        };
        if license.starts_with("CC0-1.0 ") && action.starts_with("KEEP ") {
            keep += 1;
            let name = source.rsplit('/').next().unwrap();
            assert!(name.ends_with(".f3d") || name.ends_with(".f3z"));
            if let Some(prev) = files.insert(name, hash) {
                assert_eq!(prev, hash);
            }
        }
    }
    assert_eq!((keep, files.len()), (299, 294));
    let mut total = [0; 12];
    let mut admitted = [0; 12];
    let mut opened = 0;
    let mut exported = 0;
    for (name, expected) in files {
        let bytes = fs::read(dir.join(name)).unwrap();
        assert_eq!(sha256(&bytes), expected, "{name}");
        let result = open(name, &bytes);
        if let Err(error) = &result {
            println!("refusal\t{name}\t{error}");
        }
        let (inv, status) = match &result {
            Ok(s) => {
                opened += 1;
                (s.inspect(), "opened")
            }
            Err(ExchangeError::InvalidSource { inventory, .. }) => (inventory.as_ref(), "refused"),
            Err(e) => panic!("{name}: {e}"),
        };
        let h = inv
            .fusion_history
            .as_ref()
            .unwrap_or_else(|| panic!("missing history for {name}"));
        match name {
            "F30a.f3z" | "F30b.f3z" => assert_eq!(inv.occurrences.known, 2),
            "hidden_part_in_linked_design.f3z" => assert_eq!(inv.occurrences.known, 8),
            "as_built_rigid_joint.f3d" => {
                assert_eq!(h.joints.len(), 1);
                assert!(h.features.iter().any(|f| f.id == h.joints[0].feature));
            }
            _ => {}
        }
        let row = counts(h);
        for (i, n) in row.iter().enumerate() {
            total[i] += n;
            if result.is_ok() {
                admitted[i] += n;
            }
        }
        println!(
            "history\t{name}\t{status}\t{}\t{row:?}",
            inv.occurrences.known
        );
        if let (Some(out), Ok(session)) = (&out, result) {
            match convert(&session, Selection::Whole, Target::Step) {
                Ok(step) => {
                    fs::write(out.join(format!("{name}.step")), step).unwrap();
                    exported += 1;
                }
                Err(e) => println!("unavailable\t{name}\t{e}"),
            }
        }
    }
    println!("opened {opened} {admitted:?}, all archives {total:?}");
    assert_eq!(opened, 246);
    assert_eq!(
        admitted,
        [1750, 127, 477, 4904, 400, 1383, 254, 6, 1743, 5940, 12, 0]
    );
    assert_eq!(
        total,
        [2050, 127, 556, 5562, 468, 1667, 302, 17, 1978, 6799, 33, 0]
    );
    if out.is_some() {
        assert_eq!(exported, 239);
    }
}

#[test]
fn assembly_exposes_rolled_back_extrude() {
    let mut changed = false;
    let part = rewrite(
        &plate(),
        |name, bytes| {
            if name.ends_with("FusionDesignSegmentType1/BulkStream.dat") {
                let extrude: Vec<_> = "Extrude"
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect();
                let start = bytes
                    .windows(extrude.len())
                    .position(|w| w == extrude)
                    .unwrap();
                // the saved rollback flag immediately precedes the timestamp reference
                let flags = &mut bytes[start + 76..start + 80];
                assert_eq!(flags, [1, 0, 0, 1]);
                flags[2] = 1;
                changed = true;
            }
        },
        &[],
    );
    assert!(changed);
    let s = open(
        "rolled.f3z",
        &fusion::assembly(&fusion::cube(), Some(&part)),
    )
    .unwrap();
    let history = s.inspect().fusion_history.as_ref().unwrap();
    let timeline = history
        .timelines
        .iter()
        .find(|t| t.steps.len() == 2)
        .unwrap();
    assert!(!timeline.steps[0].rolled_back);
    assert!(timeline.steps[1].rolled_back);
    assert!(
        s.inspect()
            .transfers
            .iter()
            .any(|t| t.reason == "rolled_back_steps")
    );
}

// one triangle in a separate design stream with mutually linked scope and mesh records
fn inline_mesh() -> Vec<u8> {
    fn text(bytes: &mut Vec<u8>, value: &str) {
        bytes.extend((value.len() as u32).to_le_bytes());
        bytes.extend(value.as_bytes());
    }
    let mut meta = Vec::new();
    text(&mut meta, "Design");
    meta.extend([0; 4]);
    meta.extend(36u32.to_le_bytes());
    meta.extend(
        "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    meta.extend(1234u32.to_le_bytes());
    meta.extend([0; 12]);
    text(&mut meta, "FusionDesignSegmentType");
    text(&mut meta, "Fusion");
    meta.extend([0; 8]);
    meta.extend(2u32.to_le_bytes());
    for (guid, version, id) in [
        ("6050B41C-C7D0-49DF-B5B9-DEC19A6682D2", 1u32, 1400u64),
        ("A8D4060F-FDFA-4149-B877-5D651339221E", 9, 1410),
    ] {
        text(&mut meta, guid);
        text(&mut meta, "");
        meta.extend(version.to_le_bytes());
        text(&mut meta, "Fusion");
        meta.extend(1u32.to_le_bytes());
        meta.extend(id.to_le_bytes());
    }
    meta.extend([0; 4]);
    meta.extend(2u32.to_le_bytes());
    let mut bulk = Vec::new();
    for (tag, id, target) in [("256", 1400u64, 1410u64), ("257", 1410, 1400)] {
        meta.extend(id.to_le_bytes());
        meta.extend((bulk.len() as u64).to_le_bytes());
        let mut record = Vec::new();
        text(&mut record, tag);
        record.extend(id.to_le_bytes());
        if id == 1400 {
            record.resize(21, 0);
            record.extend(1u32.to_le_bytes());
        } else {
            record.resize(77, 0);
        }
        record.push(1);
        record.extend(target.to_le_bytes());
        record.extend([0; 2]);
        if id == 1410 {
            record.resize(109, 0);
            record.extend(9u32.to_le_bytes());
            record.extend(
                [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
                    .into_iter()
                    .flat_map(f32::to_le_bytes),
            );
            // nine coordinates, one triangle, three vertex indices and three edges
            record.extend(
                [
                    9u32, 2, 1, 0, 2, 0, 0, 3, 0, 0, 3, 0, 1, 2, 6, 0, 1, 1, 2, 2, 0,
                ]
                .into_iter()
                .flat_map(u32::to_le_bytes),
            );
        }
        bulk.extend(record);
    }
    meta.extend([0; 20]);
    rewrite(
        &fusion::cube(),
        |_, _| {},
        &[
            (
                "FusionAssetName[Active]/FusionDesignSegmentType2/MetaStream.dat",
                &meta,
            ),
            (
                "FusionAssetName[Active]/FusionDesignSegmentType2/BulkStream.dat",
                &bulk,
            ),
        ],
    )
}

#[test]
fn inline_mesh_is_reported_in_an_assembly() {
    let s = open(
        "inline.f3z",
        &fusion::assembly(&fusion::cube(), Some(&inline_mesh())),
    )
    .unwrap();
    assert_eq!(s.inspect().occurrences.known, 2);
    assert!(
        s.inspect()
            .transfers
            .iter()
            .any(|t| t.reason == "fusion_mesh_omitted"
                && t.consequence.as_deref() == Some("Inline Fusion mesh omitted (1 triangles)")),
        "{:?}",
        s.inspect().transfers
    );
}

#[test]
fn oversized_parameter_table_leaves_geometry_available() {
    use cadmpeg_codec_f3d::F3dCodec;
    use cadmpeg_ir::{
        Codec, DecodeOptions,
        codec::write::{EncodeInput, Encoder},
        design::ids::ParameterId,
        examples::unit_cube,
    };
    let decoded = F3dCodec
        .decode(&mut Cursor::new(plate()), &DecodeOptions::default())
        .unwrap();
    let design = &decoded.ir().design;
    let mut cube = unit_cube().unwrap();
    let mut scope =
        cadmpeg_ir::design::scope::DesignScope::new(cube.model.product_definitions[0].id.clone());
    scope.unproduced.insert(cube.geometry.bodies[0].id.clone());
    let template = design
        .parameters
        .iter()
        .find(|p| p.name.as_ref().is_some_and(|n| n.as_str() == "width"))
        .unwrap();
    for i in 0..2049 {
        let mut p = template.clone();
        p.id = ParameterId::mint(format!("test:design:parameter#p{i}")).unwrap();
        p.scope = scope.definition.clone();
        p.owner = None;
        p.native_ref = None;
        p.position = Some(i);
        p.name = cadmpeg_core::text::NonBlankString::new(format!("Width{i}"));
        cube.design.parameters.push(p);
    }
    cube.design.scopes.push(scope);
    let mut bytes = vec![];
    F3dCodec
        .plan(EncodeInput::new(&cube, None))
        .unwrap()
        .write_to(&mut bytes)
        .unwrap();
    let s = open("many.f3d", &bytes).unwrap();
    let inv = s.inspect();
    assert_eq!(inv.definitions.known, 1);
    assert!(inv.fusion_history.is_none());
    assert!(inv.transfers.iter().any(|t| {
        t.reason == "fusion_history_unavailable"
            && t.consequence
                .as_deref()
                .unwrap()
                .contains("parameter limit")
    }));
}
