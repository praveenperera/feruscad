//! Synthetic designs and an opt-in, hash-checked offline Fusion corpus
#![cfg(feature = "fusion")]

#[path = "../../cli/tests/shared/fusion.rs"]
mod fusion;

use feruscad_exchange::{
    Exchange, ExchangeError, FileUnit, FusionCurve, FusionDimension, FusionExpression,
    FusionHistory, FusionNode, FusionOperand, FusionOperation, FusionRead, FusionReference,
    FusionValue, Inputs, Limits, Origin, Outcome, Policy, Selection, Session, Target, write_fusion,
};
use feruscad_files::{
    parametric::{
        Depth, FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Parameters,
        ParametricModel, PlannedFeature, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint,
        PlannedRule, PlannedSketch, StepOrigin, Support, Work,
    },
    read_stl,
};
use feruscad_kernel::{FaceName, PlaneName, v2};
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
            parts: vec![PlannedPart::single(
                key("plate"),
                FirstFeature {
                    name: key("pad"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::canonical(PlaneName::Xy),
                        sketch,
                        height: Formula::mm(10.),
                        origin: StepOrigin::Authored,
                    },
                },
                vec![],
            )],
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
    let deps = h.dependencies.as_ref().unwrap();
    assert!(deps.iter().any(|e| e.via == FusionRead::Expression
        && e.origin == Origin::Imported
        && e.reader == FusionNode::Parameter(half.id.clone())
        && e.target == FusionNode::Parameter(width.id.clone())));
    assert!(deps.iter().any(|e| {
        e.via == FusionRead::State
            && e.origin == Origin::Inferred
            && matches!(e.target, FusionNode::State(_))
    }));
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
    // the sketch has a parameter of its own that says nothing but the name of the width
    let is_width = |id: &String| {
        let own = h.parameters.iter().find(|p| p.id == *id).unwrap();
        *id == width.id
            || matches!(&own.expression, FusionExpression::Formula { text, references, .. }
                if text == "$0"
                    && matches!(references.as_slice(), [FusionReference::Parameter(of)] if *of == width.id))
    };
    assert!(sketch.constraints.iter().any(|c| {
        c.operands.len() == 2
            && c.operands
                .iter()
                .all(|op| matches!(op, FusionOperand::Entity(_)))
            && matches!(&c.dimension, Some(FusionDimension::Parameter(id)) if is_width(id))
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

fn counts(h: &FusionHistory) -> [usize; 14] {
    let deps = h.dependencies.as_deref().unwrap_or(&[]);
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
        h.spatial_sketches.len(),
        h.spatial_sketches.iter().map(|s| s.entities.len()).sum(),
        h.features.len(),
        h.timelines.len(),
        h.timelines
            .iter()
            .flat_map(|t| &t.steps)
            .filter(|s| s.rolled_back)
            .count(),
        deps.iter().filter(|e| e.origin == Origin::Imported).count(),
        deps.iter().filter(|e| e.origin == Origin::Inferred).count(),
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
    let mut total = [0; 14];
    let mut admitted = [0; 14];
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
    assert_eq!(admitted[..7], [1750, 127, 477, 4904, 400, 4, 26]);
    assert_eq!(total[..7], [2050, 127, 556, 5562, 468, 4, 26]);
    assert_eq!(admitted[7..11], [1383, 254, 6, 1743]);
    assert_eq!(total[7..11], [1667, 302, 17, 1978]);
    assert_eq!(admitted[12..14], [12, 0]);
    assert_eq!(total[12..14], [33, 0]);
    assert!(admitted[11] > 0 && admitted[11] <= admitted[7]);
    assert!(total[11] > 0 && total[11] <= total[7]);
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

fn plate_with_holes(holes: usize) -> Vec<u8> {
    let key = |s: &str| s.parse::<Key>().unwrap();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(key);
    let sketch = PlannedSketch::new(
        [
            (a.clone(), 0., 0.),
            (b.clone(), 400., 0.),
            (c.clone(), 400., 260.),
            (d.clone(), 0., 260.),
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
                length: Formula::of(&key("width")),
            },
            PlannedRule::Distance {
                a: a.clone(),
                b: d.clone(),
                length: Formula::mm(260.),
            },
        ],
        PlannedLoop::Polygon(vec![a, b, c, d]),
        Vec::new(),
    )
    .unwrap();
    let then = (0..holes)
        .map(|i| {
            let (x, y) = (15. + 20. * (i % 19) as f64, 15. + 16. * (i / 19) as f64);
            PlannedFeature {
                name: key(&format!("hole{i}")),
                origin: StepOrigin::Authored,
                work: Work::Pocket {
                    on: Support::Face(FaceName::feature("pad").end()),
                    sketch: PlannedSketch::new(
                        vec![PlannedPoint {
                            name: key("m"),
                            near: v2(0., 0.),
                        }],
                        vec![PlannedRule::At {
                            point: key("m"),
                            x: Formula::mm(x),
                            y: Formula::mm(y),
                        }],
                        PlannedLoop::Circle {
                            center: key("m"),
                            radius: Formula::mm(3.),
                        },
                        Vec::new(),
                    )
                    .unwrap(),
                    depth: Depth::Through,
                },
            }
        })
        .collect();
    let model = ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(vec![(key("width"), Formula::mm(400.))]).unwrap(),
            parts: vec![PlannedPart::single(
                key("plate"),
                FirstFeature {
                    name: key("pad"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::canonical(PlaneName::Xy),
                        sketch,
                        height: Formula::mm(10.),
                        origin: StepOrigin::Authored,
                    },
                },
                then,
            )],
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

fn multi_member_package(member: &[u8], names: &[String]) -> Vec<u8> {
    fn pack(files: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(&data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }
    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
    fn word(to: &mut Vec<u8>, n: u32) {
        to.extend(n.to_le_bytes());
    }
    fn text(to: &mut Vec<u8>, s: &str, unicode: bool) {
        word(to, s.len().try_into().unwrap());
        if unicode {
            to.extend(wide(s));
        } else {
            to.extend(s.as_bytes());
        }
    }
    fn local(to: &mut Vec<u8>, id: u64) {
        to.push(1);
        to.extend(id.to_le_bytes());
        to.extend([0, 0]);
    }
    const GUID: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let mut template = ZipArchive::new(Cursor::new(member)).unwrap();
    let mut root = Vec::new();
    for name in ["Manifest.dat", "FusionAssetName[Active]/Manifest.dat"] {
        let mut bytes = Vec::new();
        template
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        root.push((name, bytes));
    }
    let properties = br#"{"docstruct":{"version":"1.0.0","type":"assembly-design","subtype":"synthetic","attributes":{}}}"#;
    let mut props = Vec::new();
    word(&mut props, properties.len().try_into().unwrap());
    props.extend(properties);
    root.push(("Properties.dat", props));
    root.push(("ComponentReferenceData.json", b"{}".to_vec()));
    let mut meta = Vec::new();
    text(&mut meta, "Design", false);
    word(&mut meta, 0);
    text(&mut meta, GUID, true);
    word(&mut meta, 1234);
    meta.extend([0; 12]);
    text(&mut meta, "FusionDesignSegmentType", false);
    text(&mut meta, "Fusion", false);
    meta.extend([0; 8]);
    word(&mut meta, 1);
    text(&mut meta, "CE2913AA-CFE0-4F04-9102-24424ED3BCFA", false);
    text(&mut meta, "", false);
    word(&mut meta, 2);
    text(&mut meta, "Component", false);
    word(&mut meta, names.len() as u32);
    let mut bulk = Vec::new();
    let mut offsets = Vec::new();
    let designs: Vec<_> = std::iter::once("root.f3d")
        .chain(names.iter().map(String::as_str))
        .enumerate()
        .map(|(i, name)| {
            serde_json::json!({
                "file-version": 1,
                "targetFileName": name,
                "displayName": name,
                "lineageUrn": format!("urn:adsk.wipprod:dm.lineage:Item{i}"),
                "versionUrn": format!("urn:adsk.wipprod:fs.file:vf.Item{i}?version=1"),
            })
        })
        .collect();
    let mut refs = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let id = 1000 + i as u64;
        let x = 10. * (i + 1) as f64;
        let role = format!("aaaabbbb-cccc-dddd-eeee-ffff0000{id:04}");
        refs.push(serde_json::json!({
            "from": "root.f3d",
            "relativePath": name,
            "type": "XREF",
            "properties": [
                {"neutronRole": {"value": role, "dataType": "STRING"}},
                {"neutronData": {"value": role, "dataType": "STRING"}},
            ],
        }));
        meta.extend(id.to_le_bytes());
        offsets.extend(id.to_le_bytes());
        offsets.extend((bulk.len() as u64).to_le_bytes());
        word(&mut bulk, 3);
        bulk.extend(b"256");
        bulk.extend(id.to_le_bytes());
        word(&mut bulk, 0);
        bulk.push(1);
        word(&mut bulk, 1);
        bulk.push(1);
        bulk.extend(100_u64.to_le_bytes());
        bulk.push(1);
        word(&mut bulk, 0);
        text(&mut bulk, "11111111-2222-3333-4444-555555555555", true);
        bulk.push(0);
        text(&mut bulk, GUID, false);
        text(&mut bulk, &role, true);
        bulk.push(0);
        word(&mut bulk, 1);
        bulk.extend([0, 0]);
        for v in [
            0., -1., 0., x, 1., 0., 0., 2., 0., 0., 1., 3., 0., 0., 0., 1.,
        ] {
            bulk.extend(v.to_le_bytes());
        }
        word(&mut bulk, 1);
        local(&mut bulk, 7);
        bulk.push(2);
        word(&mut bulk, 1);
        word(&mut bulk, 42);
        for local_id in [8, 3, 6] {
            local(&mut bulk, local_id);
        }
    }
    word(&mut meta, 0);
    word(&mut meta, names.len() as u32);
    meta.extend(offsets);
    meta.extend([0; 20]);
    let redirects = serde_json::json!({
        "name": "RedirectionsStream",
        "schema-version": 0,
        "designs": designs,
        "references": refs,
    });
    root.push((
        "RedirectionsStream.dat",
        serde_json::to_vec(&redirects).unwrap(),
    ));
    root.push(("FusionAssetName[Active]/Design1/MetaStream.dat", meta));
    root.push(("FusionAssetName[Active]/Design1/BulkStream.dat", bulk));
    let mut files = vec![
        ("Manifest.json", br#"{"root":"root.f3d"}"#.to_vec()),
        (
            "DesignDescription.json",
            br#"{"designDescription":{"designGraphs":[]}}"#.to_vec(),
        ),
        ("root.f3d", pack(root)),
    ];
    for name in names {
        files.push((name.as_str(), member.to_vec()));
    }
    pack(files)
}

#[test]
fn multi_hole_archive_keeps_full_history_and_linear_state_dependencies() {
    let bytes = plate_with_holes(20);
    let session = open("plate42.f3d", &bytes).unwrap();
    let inv = session.inspect();
    let history = inv.fusion_history.as_ref().unwrap();
    assert_eq!(history.features.len(), 42);
    assert_eq!(history.timelines.len(), 1);
    assert_eq!(history.timelines[0].steps.len(), 42);
    let deps = history.dependencies.as_ref().unwrap();
    let state_edges = deps.iter().filter(|e| e.via == FusionRead::State).count();
    assert!(
        state_edges > 0 && state_edges <= 42,
        "state_edges={state_edges}"
    );
}

#[test]
fn six_linked_parts_with_102_features_each_keep_package_history() {
    let member = plate_with_holes(50);
    let names: Vec<_> = (0..6).map(|i| format!("p{i}.f3d")).collect();
    let bytes = multi_member_package(&member, &names);
    let session = open("six.f3z", &bytes).unwrap();
    let history = session.inspect().fusion_history.as_ref().unwrap();
    assert_eq!(history.features.len(), 612);
    assert!(history.dependencies.is_some());
}

#[test]
fn packages_with_129_linked_parts_and_long_utf8_names_open() {
    let part = plate();
    let many_names: Vec<_> = (0..129).map(|i| format!("p{i}.f3d")).collect();
    let many = multi_member_package(&part, &many_names);
    let s_many = open("many129.f3z", &many).unwrap();
    assert_eq!(s_many.inspect().occurrences.known, 129);
    assert!(s_many.inspect().fusion_history.is_some());

    let long_ascii = format!("{}.f3d", "a".repeat(160));
    let s_ascii = open("ascii.f3z", &multi_member_package(&part, &[long_ascii])).unwrap();
    assert_eq!(s_ascii.inspect().occurrences.known, 1);
    assert!(s_ascii.inspect().fusion_history.is_some());

    let japanese = format!("{}.f3d", "取付金具".repeat(8));
    let s_jp = open("jp.f3z", &multi_member_package(&part, &[japanese])).unwrap();
    assert_eq!(s_jp.inspect().occurrences.known, 1);
    assert!(s_jp.inspect().fusion_history.is_some());
}

#[test]
fn fusion_enforces_expanded_bytes_handles_uppercase_paramesh_and_avoids_f3z_double_count() {
    use feruscad_exchange::Refusal;
    use zip::CompressionMethod;

    // 1. uppercase .PARAMESH inside Fusion archive is recognized and reported
    let part = rewrite(&plate(), |_, _| {}, &[("BODY.PARAMESH", b"omitted")]);
    let session = open("upper.f3z", &fusion::assembly(&fusion::cube(), Some(&part))).unwrap();
    assert!(
        session
            .inspect()
            .transfers
            .iter()
            .any(|t| t.item == "BODY.PARAMESH" && t.reason == "fusion_mesh_omitted")
    );

    // 2. lowered expanded_bytes is enforced on .f3d and .f3z
    let cube = fusion::cube();
    let tight = Limits {
        expanded_bytes: 1024,
        ..Limits::default()
    };
    assert!(matches!(
        Exchange::open(Inputs::new("cube.f3d", &cube), tight.clone()),
        Err(ExchangeError::InvalidSource {
            reason: Refusal::LimitExceeded,
            ..
        })
    ));
    let pkg = fusion::assembly(&cube, Some(&part));
    assert!(matches!(
        Exchange::open(Inputs::new("pkg.f3z", &pkg), tight),
        Err(ExchangeError::InvalidSource {
            reason: Refusal::LimitExceeded,
            ..
        })
    ));

    // 3. nested .f3d container bytes are not double-counted against leaf bytes and may exceed 8 MiB
    let stored_pad = vec![0u8; 9 << 20];
    let mut padded_part = ZipWriter::new(Cursor::new(Vec::new()));
    let mut src = ZipArchive::new(Cursor::new(&cube)).unwrap();
    for i in 0..src.len() {
        let mut entry = src.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        padded_part
            .start_file(entry.name().unwrap(), SimpleFileOptions::default())
            .unwrap();
        padded_part.write_all(&data).unwrap();
    }
    padded_part
        .start_file(
            "Preview/thumbnail.png",
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .unwrap();
    padded_part.write_all(&stored_pad).unwrap();
    let large_f3d = padded_part.finish().unwrap().into_inner();
    assert!(large_f3d.len() > 8 << 20);
    let large_pkg = fusion::assembly(&cube, Some(&large_f3d));
    // deflated in .f3z so the archive itself is tiny while nested .f3d exceeds 8 MiB
    assert!(large_pkg.len() < 1 << 20);
    let opened = open("large_nested.f3z", &large_pkg).unwrap();
    assert_eq!(opened.inspect().occurrences.known, 2);

    // 4. budget tighter than container+leaves but above max(container, leaves) succeeds (no double-count)
    let mut archive = ZipArchive::new(Cursor::new(&pkg)).unwrap();
    let mut container_bytes = 0usize;
    let mut leaf_bytes = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let name = entry.name().unwrap().into_owned();
        if name.to_ascii_lowercase().ends_with(".f3d") {
            container_bytes += entry.size() as usize;
            let mut inner_bytes = Vec::new();
            entry.read_to_end(&mut inner_bytes).unwrap();
            let mut inner = ZipArchive::new(Cursor::new(&inner_bytes)).unwrap();
            for j in 0..inner.len() {
                let item = inner.by_index_raw(j).unwrap();
                if !item
                    .name()
                    .unwrap()
                    .to_ascii_lowercase()
                    .ends_with(".paramesh")
                {
                    leaf_bytes += item.size() as usize;
                }
            }
        } else {
            leaf_bytes += entry.size() as usize;
        }
    }
    let ceiling = container_bytes.max(leaf_bytes) + 4096;
    assert!(
        ceiling < container_bytes + leaf_bytes,
        "expected ceiling {ceiling} < double-counted {}",
        container_bytes + leaf_bytes
    );
    let exact = Limits {
        expanded_bytes: ceiling,
        ..Limits::default()
    };
    assert!(Exchange::open(Inputs::new("pkg.f3z", &pkg), exact).is_ok());
}
