//! Live printer equations and checked kernel recipes in FreeCAD.
use feruscad_files::parametric::terms::{On, Point, Positive};
use feruscad_files::{FcstdCache, parametric::*, read_fcstd};
use feruscad_kernel::v2;
use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};
use zip::ZipArchive;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn model(part: PlannedPart, parameters: Parameters) -> ParametricModel {
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters,
            parts: vec![part],
            outputs: vec![PlannedOutput {
                name: key("native"),
                format: OutputFormat::FreeCad,
            }],
            ..Default::default()
        },
    )
    .unwrap()
}

fn readback(built: &Rebuilt, output: &WrittenOutput, kind: &str) -> String {
    let mut zip = ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(zip.by_name("GuiDocument.xml").unwrap().size() > 0);
    assert!(xml.contains(".brp"));
    let doc = read_fcstd(&output.bytes).unwrap();
    let object = doc.objects.iter().find(|o| o.kind == kind).unwrap();
    assert_eq!(doc.objects[object.parent.unwrap()].kind, "App::Part");
    if kind == "Part::Extrusion" {
        let sketch = doc
            .objects
            .iter()
            .find(|o| o.kind == "Sketcher::SketchObject")
            .unwrap();
        assert_eq!(sketch.parent, object.parent);
    }
    let FcstdCache::Solids(solids) = &object.cache else {
        panic!("missing {kind} cache")
    };
    let [got] = solids.as_slice() else {
        panic!("expected one solid")
    };
    let expected = &built.parts()[0].single_body().unwrap().solid;
    assert!((got.volume() - expected.volume()).abs() <= expected.volume() * 1e-7);
    assert!(got.bounds().low.distance_to(expected.bounds().low) < 1e-6);
    assert!(got.bounds().high.distance_to(expected.bounds().high) < 1e-6);
    xml
}

fn recompute(bytes: &[u8], diameter: f64) {
    let Some(python) = std::env::var_os("FREECAD_PYTHON") else {
        return;
    };
    let mut child = Command::new(python)
        .arg("-c")
        .arg(
            r#"
import FreeCAD as App, Part, Sketcher, Spreadsheet, pathlib, sys, tempfile
def check(doc, diameter):
    doc.recompute()
    for obj in doc.Objects:
        assert 'Invalid' not in obj.State, (obj.Name, obj.State)
    solid, = doc.findObjects('Part::Extrusion')
    assert solid.Shape.isValid() and len(solid.Shape.Solids) == 1
    bounds = solid.Shape.BoundBox
    for actual, expected in zip((bounds.XLength,bounds.YLength,bounds.ZLength),(diameter,diameter,10)):
        assert abs(actual-expected) < 1e-6, (actual, expected)
with tempfile.TemporaryDirectory() as folder:
    path = pathlib.Path(folder)/'printer.FCStd'
    path.write_bytes(sys.stdin.buffer.read())
    doc = App.openDocument(str(path))
    diameter = float(sys.argv[1])
    check(doc, diameter)
    cell = doc.Parameters.getCellFromAlias('p_size')
    doc.Parameters.set(cell, str(doc.Parameters.get(cell) + 1))
    check(doc, diameter+1)
    doc.save()
    App.closeDocument(doc.Name)
    check(App.openDocument(str(path)), diameter+1)
"#,
        )
        .arg(diameter.to_string())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn printer_equations_follow_calibration_and_edits() {
    let mm = Formula::mm;
    let printer = Parameters::calibration(0.4, 0.2, 0.2, [-0.1, 0.1, 0.2, 0.4]).unwrap();
    let parameters = Parameters::for_printer(
        vec![
            (key("size"), mm(4.)),
            (
                key("diameter"),
                Formula::of(&key("hole")) + Formula::of(&key("gap")) * 2.,
            ),
        ],
        printer,
        vec![
            (key("hole"), Parameters::hole(Formula::of(&key("size")))),
            (key("gap"), Parameters::gap("sliding").unwrap()),
        ],
    )
    .unwrap();
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("center"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: key("center"),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("center"),
            radius: Formula::of(&key("diameter")) / 2.,
        },
        vec![],
    )
    .unwrap();
    let part = PlannedPart::single(
        key("part"),
        FirstFeature {
            name: key("stock"),
            work: FirstWork::Advanced(PlannedAdvancedShape::Sweep {
                on: PlannedPlane::xy(),
                sketch,
                path: PlannedPath3D::Polyline(vec![[0.; 3].map(mm), [0., 0., 10.].map(mm)]),
                up: None,
            }),
        },
        vec![],
    );
    let original = model(part, parameters);
    let other = Parameters::calibration(0.6, 0.3, 0.4, [0., 0.1, 0.3, 0.5]).unwrap();
    let edited = original.with_printer(other).unwrap();
    let resized = edited.with_parameter(&key("size"), mm(6.)).unwrap();
    for (plan, calibration, diameter) in [
        (original, printer, 4.6),
        (edited, other, 5.),
        (resized, other, 7.),
    ] {
        let built = plan.rebuild().unwrap();
        let output = built
            .write_with_history(&key("native"), HistoryMode::Strict)
            .unwrap();
        assert!(
            output
                .transfers
                .iter()
                .any(|t| t.what == IntentKind::Requirements
                    && t.outcome == Outcome::Unsupported
                    && t.why.contains("printer calibration"))
        );
        assert!(
            output
                .transfers
                .iter()
                .filter(|t| t.what != IntentKind::Requirements)
                .all(|t| !t.outcome.is_loss())
        );
        let xml = readback(&built, &output, "Part::Extrusion");
        assert!(xml.contains("Spreadsheet::Sheet"));
        assert!(xml.contains(&format!(
            r#"content="=(p_size + {})" alias="p_hole""#,
            calibration.hole_compensation
        )));
        assert!(xml.contains(&format!(
            r#"content="{}" alias="p_gap""#,
            calibration.sliding
        )));
        assert!(xml.contains(r#"content="=(p_hole + (p_gap * 2))" alias="p_diameter""#));
        assert!(
            xml.lines()
                .any(|l| l.contains(".Constraints[") && l.contains("Parameters.p_diameter"))
        );
        let size = built.parts()[0]
            .single_body()
            .unwrap()
            .solid
            .bounds()
            .size();
        assert!((size.x - diameter).abs() < 1e-6 && (size.y - diameter).abs() < 1e-6);
        recompute(&output.bytes, diameter);
    }
}

#[test]
fn kernel_recipe_requires_a_checked_fixed_solid() {
    let mm = Formula::mm;
    let part = PlannedPart::from_steps(
        key("part"),
        key("bar"),
        SolidOp::Bar {
            from: Point([0.; 3].map(mm)),
            to: Point([0., 0., 10.].map(mm)),
            radius: Positive(mm(2.)),
        },
        vec![(
            key("trim"),
            SolidEdit::Split {
                plane: On(PlannedPlane::xy_offset(mm(3.))),
                positive: true,
            },
        )],
    );
    let built = model(part, Parameters::new(vec![]).unwrap())
        .rebuild()
        .unwrap();
    let why =
        "a solid recipe has no editable FreeCAD construction and requires a checked fixed solid";
    assert!(
        matches!(built.write_with_history(&key("native"),HistoryMode::Strict),
        Err(OutputError::History(reason)) if reason == format!("part: {why}"))
    );
    let output = built
        .write_with_history(&key("native"), HistoryMode::AllowFixed)
        .unwrap();
    for (what, name) in [
        (IntentKind::Geometry, "part"),
        (IntentKind::Features, "part / bar"),
        (IntentKind::Features, "part / trim"),
    ] {
        assert!(output.transfers.iter().any(|t| t.what == what
            && t.outcome == Outcome::Fixed
            && t.why == format!("{name}: {why}")));
    }
    let xml = readback(&built, &output, "Part::Feature");
    assert!(!xml.contains("PartDesign::Body"));
}
