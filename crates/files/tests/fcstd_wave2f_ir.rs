//! Choice-driven FreeCAD equations, manufacturing disclosures and checked fallback.
use feruscad_files::parametric::terms::{Point, Positive};
use feruscad_files::{FcstdCache, parametric::*, read_fcstd};
use feruscad_kernel::v2;
use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};
use zip::ZipArchive;

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn mm(x: f64) -> Formula {
    Formula::mm(x)
}
fn of(s: &str) -> Formula {
    Formula::of(&key(s))
}
fn rectangle(width: Formula, height: Formula) -> PlannedSketch {
    let center = key("center");
    PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::RoundedRectangle {
            center,
            width,
            height,
            radius: mm(0.),
        },
        vec![],
    )
    .unwrap()
}

fn slab(name: &str, width: Formula, height: Formula, z: Formula) -> PlannedPart {
    let sketch = rectangle(width, mm(10.));
    PlannedPart::single(
        key(name),
        FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                sketch,
                on: PlannedPlane::xy_offset(z),
                height,
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}

fn readback(built: &Rebuilt, output: &WrittenOutput, kinds: &[&str]) -> String {
    let mut zip = ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(zip.by_name("GuiDocument.xml").unwrap().size() > 0);
    assert!(xml.contains(".brp"));
    let doc = read_fcstd(&output.bytes).unwrap();
    assert_eq!(built.parts().len(), kinds.len());
    for (part, &kind) in built.parts().iter().zip(kinds) {
        let object = doc.objects.iter().rfind(|o| o.kind == kind).unwrap();
        let FcstdCache::Solids(solids) = &object.cache else {
            panic!("missing {kind} cache")
        };
        let [got] = solids.as_slice() else {
            panic!("expected one solid")
        };
        let expected = &part.single_body().unwrap().solid;
        assert!((got.volume() - expected.volume()).abs() <= expected.volume() * 1e-7);
        assert!(got.bounds().low.distance_to(expected.bounds().low) < 1e-6);
        assert!(got.bounds().high.distance_to(expected.bounds().high) < 1e-6);
    }
    xml
}

fn parameters() -> Parameters {
    let printer = Parameters::calibration(0.4, 0.2, 0.2, [-0.1, 0.1, 0.25, 0.4]).unwrap();
    Parameters::for_printer(
        vec![(key("size"), mm(6.))],
        printer,
        vec![(key("hole"), Parameters::hole(of("size")))],
    )
    .unwrap()
    .with_choice(key("fit"), vec!["Snug".into(), "Sliding".into()], "Snug")
    .unwrap()
    .with_lookup(
        key("slot"),
        key("fit"),
        vec![
            ("Snug".into(), of("hole") + mm(1.)),
            ("Sliding".into(), of("hole") + mm(3.)),
        ],
    )
    .unwrap()
    .with_fit_gap(key("gap"), key("fit"))
    .unwrap()
    .with_equations(vec![(key("width"), of("slot") + of("gap") * 2.)])
    .unwrap()
}

fn model(
    parameters: Parameters,
    parts: Vec<PlannedPart>,
    requirements: Vec<PlannedRequirement>,
) -> ParametricModel {
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters,
            parts,
            requirements,
            outputs: vec![PlannedOutput {
                name: key("native"),
                format: OutputFormat::FreeCad,
            }],
            ..Default::default()
        },
    )
    .unwrap()
}

fn assembly() -> ParametricModel {
    let mut p = parameters();
    let pair = [key("base"), key("lid")];
    let fit = p
        .fit_of(
            key("joint"),
            pair.clone(),
            key("gap"),
            Some([mm(0.), mm(0.), mm(-1.)]),
        )
        .unwrap();
    let travel = p
        .keeps_clear(key("slide"), pair, [mm(0.), mm(0.), mm(3.)], mm(1.))
        .unwrap();
    let mut base = slab("base", of("width") + mm(4.), mm(2.), mm(0.));
    base.bodies_mut().next().unwrap().then.push(PlannedFeature {
        name: key("pocket"),
        origin: StepOrigin::Authored,
        work: Work::Pocket {
            on: Support::Plane(PlannedPlane::xy_offset(mm(2.))),
            sketch: rectangle(of("width"), mm(6.)),
            depth: Depth::Blind(mm(1.)),
        },
    });
    let settings = &mut base.manufacturing;
    settings.auto_supports = true;
    settings.auto_brim = true;
    settings.plate = Some(2);
    settings.spot = Some([mm(1.), of("width")]);
    settings.most_overhang = Some(of("width").squared());
    settings.least_contact = Some(mm(2.).squared());
    settings.most_reach = Some(mm(3.));
    settings.body_gap = Some(of("gap"));
    let mut lid = slab("lid", of("width"), mm(2.), mm(3.) + of("gap"));
    lid.manufacturing.brim = Some(false);
    lid.print_settings = Some(PlannedPrintSettings {
        supports: Some(PlannedSupports::Off),
        ..Default::default()
    });
    model(p, vec![base, lid], vec![fit, travel])
}

fn recompute(bytes: &[u8], width: f64, gap: f64) {
    let Some(python) = std::env::var_os("FREECAD_PYTHON") else {
        return;
    };
    let script = r#"
import FreeCAD as App, Part, Sketcher, _PartDesign, pathlib, sys, tempfile
width, gap = map(float, sys.argv[1:])
def check(doc, w):
    doc.recompute()
    for obj in doc.Objects:
        assert 'Invalid' not in obj.State, (obj.Name, obj.State)
    assert 'fit_of joint' in doc.Comment
    assert abs(doc.Parameters.p_width-w)<1e-7
    base, lid = doc.findObjects('PartDesign::Body')
    for body, x, z, volume in [(base,w+4,0,(w+4)*20-w*6),(lid,w,3+gap,w*20)]:
        shape = body.Shape
        assert shape.isValid() and len(shape.Solids)==1
        b = shape.BoundBox
        for actual, expected in zip((b.XLength,b.YLength,b.ZLength,b.ZMin,shape.Volume),(x,10,2,z,volume)):
            assert abs(actual-expected)<1e-6, (body.Name, actual, expected)
with tempfile.TemporaryDirectory() as folder:
    path = pathlib.Path(folder)/'fit.FCStd'
    path.write_bytes(sys.stdin.buffer.read())
    doc = App.openDocument(str(path))
    check(doc,width)
    doc.Parameters.p_size += 1
    check(doc,width+1)
    gap += 0.1
    doc.Parameters.p_gap = gap
    check(doc,width+1.2)
    doc.save()
    App.closeDocument(doc.Name)
    check(App.openDocument(str(path)),width+1.2)
"#;
    let mut child = Command::new(python)
        .arg("-c")
        .arg(script)
        .arg(width.to_string())
        .arg(gap.to_string())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn choice_drives_pocket_and_lid() {
    let original = assembly();
    let sliding = original.with_choice(&key("fit"), "Sliding").unwrap();
    let other = Parameters::calibration(0.6, 0.3, 0.4, [-0.1, 0.1, 0.3, 0.5]).unwrap();
    let calibrated = sliding.with_printer(other).unwrap();
    for (plan, offset, gap, width) in [
        (original, 1, 0.1, 7.4),
        (sliding, 3, 0.25, 9.7),
        (calibrated, 3, 0.3, 10.),
    ] {
        let built = plan.rebuild().unwrap();
        assert!((built.parts()[0].bounds().size().x - width - 4.).abs() < 1e-6);
        assert!((built.parts()[1].bounds().low.z - 3. - gap).abs() < 1e-6);
        for mode in [HistoryMode::Strict, HistoryMode::AllowFixed] {
            let output = built.write_with_history(&key("native"), mode).unwrap();
            assert!(
                output
                    .transfers
                    .iter()
                    .filter(|t| !matches!(t.what, IntentKind::Requirements | IntentKind::Verdicts))
                    .all(|t| !t.outcome.is_loss())
            );
            for name in ["joint", "slide"] {
                assert_eq!(built.model().status(&key(name)).unwrap(), &Status::Measured);
                let id = ItemId::Requirement(plan.requirement_id(&key(name)).unwrap());
                assert!(output.transfers.iter().any(|t| t.of == id
                    && t.what == IntentKind::Requirements
                    && t.outcome == Outcome::Unsupported));
            }
            assert!(
                output
                    .transfers
                    .iter()
                    .any(|t| t.why.contains("print settings of lid")
                        && t.outcome == Outcome::Unsupported)
            );
            let xml = readback(&built, &output, &["PartDesign::Pocket", "PartDesign::Pad"]);
            assert!(xml.contains("selected lookup for fit"));
            assert!(xml.contains("selected calibrated fit gap for fit"));
            assert!(xml.contains("App::VarSet") && !xml.contains("Part::Feature"));
            assert!(xml.contains(&format!(
                r#"path=".p_slot" expression="(.p_hole + {offset})""#
            )));
            assert!(xml.contains(r#"path=".p_width" expression="(.p_slot + (.p_gap * 2))""#));
            assert!(
                xml.split_once(r#"name="p_gap""#)
                    .unwrap()
                    .1
                    .split_once("</Property>")
                    .unwrap()
                    .0
                    .contains(&format!(r#"<Float value="{gap}"/>"#))
            );
            assert!(xml.contains("Parameters.p_width") && xml.contains("Parameters.p_gap"));
            assert!(xml.contains("auto_supports, auto_brim, plate, spot, most_overhang, least_contact, most_reach, body_gap"));
            assert!(
                xml.contains("lid (brim)")
                    && xml.contains("keeps_clear slide")
                    && xml.contains("fit_of joint")
            );
            if mode == HistoryMode::Strict {
                recompute(&output.bytes, width, gap);
            }
        }
    }
}

#[test]
fn choice_does_not_hide_fixed_recipe() {
    let part = PlannedPart::from_steps(
        key("part"),
        key("bar"),
        SolidOp::Bar {
            from: Point([0.; 3].map(mm)),
            to: Point([0., 0., 10.].map(mm)),
            radius: Positive(of("width")),
        },
        vec![],
    );
    let original = model(parameters(), vec![part], vec![]);
    for fit in ["Snug", "Sliding"] {
        let built = original
            .with_choice(&key("fit"), fit)
            .unwrap()
            .rebuild()
            .unwrap();
        assert!(matches!(
            built.write_with_history(&key("native"), HistoryMode::Strict),
            Err(OutputError::History(why)) if why.contains("a solid recipe has no editable FreeCAD construction")
        ));
        let output = built
            .write_with_history(&key("native"), HistoryMode::AllowFixed)
            .unwrap();
        for what in [IntentKind::Geometry, IntentKind::Features] {
            assert!(output.transfers.iter().any(|t| t.what == what
                && t.outcome == Outcome::Fixed
                && t.why.contains("checked fixed solid")));
        }
        let xml = readback(&built, &output, &["Part::Feature"]);
        assert!(xml.contains(&format!("Choice fit = &quot;{fit}&quot;")));
        assert!(!xml.contains("PartDesign::Body"));
    }
}
