//! Strict Shared IR exports, with optional native recomputation via FREECAD_PYTHON.
use feruscad_files::parametric::*;
use feruscad_files::{FcstdBody, FcstdModel, FcstdPaint, FcstdPart, read_fcstd};
use feruscad_kernel::{FaceName, Placement, PlaneName, v2};
use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};
use zip::ZipArchive;

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn of(s: &str) -> Formula {
    Formula::of(&key(s))
}
fn xy() -> PlannedPlane {
    PlannedPlane::canonical(PlaneName::Xy)
}
fn body(name: &str, sketch: PlannedSketch) -> PlannedBody {
    PlannedBody {
        name: key(name),
        first: FirstFeature {
            name: key("base"),
            work: FirstWork::Pad {
                on: xy(),
                sketch,
                height: of("thick").positive_length(),
                origin: StepOrigin::Authored,
            },
        },
        then: vec![],
    }
}
fn step(name: &str, work: Work) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work,
        origin: StepOrigin::Authored,
    }
}

fn rounded() -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("c"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: key("c"),
            x: of("cx"),
            y: of("cy"),
        }],
        PlannedLoop::RoundedRectangle {
            center: key("c"),
            width: of("width").positive_length(),
            height: of("height"),
            radius: of("radius").positive_length(),
        },
        vec![],
    )
    .unwrap()
}

fn triangle() -> PlannedSketch {
    // Clockwise input. The kernel reverses it for an outer wire.
    let points = [("a", 0., 0.), ("b", 0., 3.), ("c", 4., 0.)];
    PlannedSketch::new(
        points
            .map(|(p, x, y)| PlannedPoint {
                name: key(p),
                near: v2(x, y),
            })
            .to_vec(),
        points
            .map(|(p, x, y)| PlannedRule::Coordinates {
                point: key(p),
                x: if p == "c" {
                    of("width") / 6.
                } else {
                    Formula::mm(x)
                },
                y: Formula::mm(y),
            })
            .to_vec(),
        PlannedLoop::UnorientedPolygon(["a", "b", "c"].map(key).to_vec()),
        vec![],
    )
    .unwrap()
}

fn model(bodies: Vec<PlannedBody>) -> ParametricModel {
    model_of(PlannedPart::new_bodies(key("part"), bodies).unwrap())
}

fn model_of(part: PlannedPart) -> ParametricModel {
    let mut values = [
        ("width", 24.),
        ("height", 16.),
        ("cx", 2.),
        ("cy", 1.),
        ("radius", 2.),
        ("depth", 2.),
        ("gap", 1.),
    ]
    .map(|(p, v)| (key(p), Formula::mm(v)))
    .to_vec();
    values.push((key("thick"), (of("depth") * 3.).positive_length()));
    ParametricModel::new(
        key("test"),
        ModelParts {
            parameters: Parameters::new(values).unwrap(),
            parts: vec![part],
            occurrences: vec![Occurrence {
                name: key("copy"),
                part: key("part"),
                place: Placement::STILL,
                is_held: true,
            }],
            outputs: vec![PlannedOutput {
                name: key("cad"),
                format: OutputFormat::FreeCad,
            }],
            ..Default::default()
        },
    )
    .unwrap()
}

fn strict(built: &Rebuilt) -> Result<WrittenOutput, OutputError> {
    built.write_with_history(&key("cad"), HistoryMode::Strict)
}

#[test]
fn strict_freecad_reports_split_seams_on_an_editable_pad() {
    let part = PlannedPart::new_bodies(key("part"), vec![body("stock", rounded())]).unwrap();
    let split = PlannedSplit::new(PlannedSeams::Listed(vec![PlannedSeam {
        plane: PlannedPlane::xy_offset(Formula::mm(3.)),
        joint: Picked::always(SeamJoint::Flat),
    }]))
    .unwrap();
    for (part, expected) in [(part.clone(), 0), (part.with_split(split), 1)] {
        let model = model_of(part);
        let built = model.rebuild().unwrap();
        let file = strict(&built).unwrap();
        xml(&file.bytes);
        let id = ItemId::Part(model.part_id(&key("part")).unwrap());
        let lost = file.transfers.iter().filter(|t| {
            t.what == IntentKind::Requirements
                && t.of == id
                && t.origin == Origin::Authored
                && t.outcome == Outcome::Unsupported
                && t.why.contains("split seams of part")
        });
        assert_eq!(lost.count(), expected);
    }
}

fn xml(bytes: &[u8]) -> String {
    let doc = read_fcstd(bytes).unwrap();
    assert!(doc.objects.iter().any(|o| o.kind == "PartDesign::Pad"));
    let mut text = String::new();
    ZipArchive::new(Cursor::new(bytes))
        .unwrap()
        .by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn verify(model: ParametricModel, cut: impl Fn(f64, f64) -> f64) -> String {
    let original = model.rebuild().unwrap();
    let bytes = strict(&original).unwrap().bytes;
    let text = xml(&bytes);
    let edits = [
        ("width", 30.),
        ("height", 18.),
        ("cx", 3.),
        ("cy", -1.),
        ("radius", 3.),
        ("depth", 2.5),
        ("gap", 0.5),
    ];
    let mut changed = model;
    for (name, value) in edits {
        changed = changed
            .with_parameter(&key(name), Formula::mm(value))
            .unwrap();
    }
    let edited = changed.rebuild().unwrap();
    assert_ne!(text, xml(&strict(&edited).unwrap().bytes));

    let measures = |built: &Rebuilt| {
        let value = |name| built.model().parameters().value(&key(name)).unwrap().value;
        let width = value("width");
        let area = width * value("height")
            - (4. - std::f64::consts::PI) * value("radius") * value("radius");
        let triangle = width / 6. * 3. / 2.;
        built.parts()[0]
            .bodies()
            .enumerate()
            .map(|(index, body)| {
                let volume = if index == 0 {
                    area * value("thick") - triangle * cut(value("depth"), value("gap"))
                } else {
                    triangle * value("thick")
                };
                // FerusCAD measures facets. FreeCAD should recover the exact arcs.
                assert!((body.solid.volume() - volume).abs() < volume * 0.0002);
                let b = body.solid.bounds();
                [
                    volume, b.low.x, b.low.y, b.low.z, b.high.x, b.high.y, b.high.z,
                ]
            })
            .collect::<Vec<_>>()
    };
    let expected = (measures(&original), edits, measures(&edited));
    let Some(python) = std::env::var_os("FREECAD_PYTHON") else {
        return text;
    };
    let mut child = Command::new(python)
        .arg("-c")
        .arg(
            r#"
import FreeCAD as App, Part, Sketcher, _PartDesign, json, pathlib, sys, tempfile
before, edits, after = json.loads(sys.argv[1])
def check(doc, expected):
    doc.recompute()
    for obj in doc.Objects:
        assert 'Invalid' not in obj.State, (obj.Name, obj.State)
        if obj.TypeId == 'Sketcher::SketchObject':
            assert obj.FullyConstrained, obj.Name
    bodies = doc.findObjects('PartDesign::Body')
    assert len(bodies) == len(expected)
    for body, wanted in zip(bodies, expected):
        shape = body.Shape
        assert shape.isValid() and len(shape.Solids) == 1
        b = shape.BoundBox
        actual = [shape.Volume,b.XMin,b.YMin,b.ZMin,b.XMax,b.YMax,b.ZMax]
        for a,w in zip(actual,wanted):
            assert abs(a-w) < 1e-8 * max(1,abs(w)), (actual,wanted)
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d)/'test.FCStd'
    path.write_bytes(sys.stdin.buffer.read())
    doc = App.openDocument(str(path))
    check(doc,before)
    for name,value in edits:
        setattr(doc.Parameters,'p_'+name,value)
    check(doc,after)
    doc.save()
    App.closeDocument(doc.Name)
    check(App.openDocument(str(path)),after)
"#,
        )
        .arg(serde_json::to_string(&expected).unwrap())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&bytes).unwrap();
    assert!(child.wait().unwrap().success());
    text
}

#[test]
fn rounded_dimensions_and_guarded_formulas() {
    let m = model(vec![body("plate", rounded())]);
    assert!(m.with_parameter(&key("depth"), Formula::mm(-1.)).is_err());
    let text = verify(m, |_, _| 0.);
    assert_eq!(text.matches("<ArcOfCircle ").count(), 4);
    assert_eq!(text.matches("<LineSegment ").count(), 4);
    assert_eq!(text.matches(r#" Type="5" "#).count(), 8);
    assert_eq!(text.matches(r#" Type="12" "#).count(), 3);
    for driver in ["cx", "cy", "width", "height", "radius", "thick"] {
        assert!(text.contains(&format!("Parameters.p_{driver}")));
    }
    assert!(text.contains("(.p_depth * 3)"));
}

#[test]
fn polygon_pocket_along_normal_and_body_translation() {
    let mut plate = body("plate", rounded());
    plate.then.push(step(
        "cut",
        Work::Pocket {
            on: Support::Plane(xy()),
            sketch: triangle(),
            depth: Depth::AlongNormal(of("depth").positive_length()),
        },
    ));
    plate.then.push(step(
        "shift",
        Work::Move(PlannedTransform::Translate([
            of("width"),
            Formula::mm(0.),
            Formula::mm(1.),
        ])),
    ));
    let text = verify(model(vec![plate]), |depth, _| depth);
    assert_eq!(text.matches(r#" Type="1" "#).count(), 3);
    assert!(text.contains(
        r#"<Property name="Reversed" type="App::PropertyBool">
<Bool value="true"/>"#
    ));
    assert!(text.contains("Placement.Base.x"));
    assert!(text.contains("(Parameters.p_width / 6)"));
}

#[test]
fn face_offset_and_independent_bodies() {
    let mut plate = body("plate", rounded());
    let FirstWork::Pad { on, .. } = &mut plate.first.work else {
        unreachable!()
    };
    *on = PlannedPlane::facing(
        [Formula::mm(0.), Formula::mm(0.), of("cy")],
        PlannedDirection::Cardinal(CardinalAxis::PosZ),
    );
    plate.then.push(step(
        "cut",
        Work::Pocket {
            on: Support::face_with_offset(FaceName::feature("base").end(), of("gap")),
            sketch: triangle(),
            depth: Depth::Blind(of("depth")),
        },
    ));
    let m = model(vec![plate, body("second", triangle())]);
    let built = m.rebuild().unwrap();
    let document = FcstdModel {
        name: "test".parse().unwrap(),
        parts: vec![FcstdPart {
            name: "local".parse().unwrap(),
            place: Placement::STILL,
            bodies: built.parts()[0]
                .bodies()
                .map(|b| FcstdBody {
                    name: b.name.as_str().parse().unwrap(),
                    solid: &b.solid,
                    history: &b.history,
                    paint: FcstdPaint::Plain,
                })
                .collect(),
        }],
    };
    let (file, _) = built
        .write_editable_freecad_part(&document, key("part"), HistoryMode::Strict)
        .unwrap();
    assert_eq!(file.bodies.len(), 2);
    let text = verify(m, |depth, gap| depth - gap);
    assert_eq!(text.matches(r#"type="PartDesign::Body""#).count(), 2);
    assert!(text.contains("Placement.Base.z"));
    assert!(text.contains("Parameters.p_gap"));
}

#[test]
fn strict_refuses_an_intermediate_move() {
    let mut plate = body("plate", rounded());
    let shift = step(
        "shift",
        Work::Move(PlannedTransform::Translate([
            of("gap"),
            Formula::mm(0.),
            Formula::mm(0.),
        ])),
    );
    plate.then.push(shift);
    plate.then.push(step(
        "cut",
        Work::Pocket {
            on: Support::Plane(xy()),
            sketch: triangle(),
            depth: Depth::AlongNormal(of("depth")),
        },
    ));
    let built = model(vec![plate]).rebuild().unwrap();
    assert!(
        matches!(strict(&built),Err(OutputError::History(reason)) if reason.contains("only final moves"))
    );
}

#[test]
fn strict_refuses_intersection_instead_of_flattening_it() {
    let mut plate = body("plate", rounded());
    plate.then.push(step(
        "clip",
        Work::Boolean {
            op: Boolean::Common,
            tool: Operand::Prism {
                on: xy(),
                sketch: triangle(),
                height: of("depth"),
            },
        },
    ));
    let built = model(vec![plate]).rebuild().unwrap();
    assert!(
        matches!(strict(&built), Err(OutputError::History(reason)) if reason.contains("intersection"))
    );
}
