//! Public export tests, including the shared strict preflight.
#[path = "ir_schema_advanced.rs"]
mod advanced;
#[path = "shapes/cases.rs"]
mod shapes;

use feruscad_files::{FcstdCache, parametric::*, read_fcstd};
use shapes::{key, model};
use std::io::{Cursor, Read};
use zip::ZipArchive;

fn strict(built: &Rebuilt, why: &str) {
    assert!(
        matches!(built.write_with_history(&key("native"),HistoryMode::Strict),
        Err(OutputError::History(message)) if message.contains(why)),
        "{why}"
    );
}

#[track_caller]
fn inspect(built: &Rebuilt, kind: &str, loss: Option<&str>) -> String {
    let output = built.write(&key("native")).unwrap();
    let mut zip = ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(zip.by_name("GuiDocument.xml").unwrap().size() > 0);
    assert!(xml.contains("Spreadsheet::Sheet") && xml.contains(r#"alias="p_size""#));
    if let Some(why) = loss {
        assert!(
            output
                .transfers
                .iter()
                .any(|t| t.what == IntentKind::Features
                    && t.outcome == Outcome::Fixed
                    && t.why == why),
            "{why} {:?}",
            output.transfers
        );
    } else {
        assert!(
            output.transfers.iter().all(|t| !t.outcome.is_loss()),
            "{:?}",
            output.transfers
        );
        assert!(xml.contains("Parameters.p_size"));
    }
    let doc = read_fcstd(&output.bytes).unwrap();
    let object = doc
        .objects
        .iter()
        .find(|o| o.kind == kind)
        .unwrap_or_else(|| panic!("{kind} {:?}", output.transfers));
    let FcstdCache::Solids(solids) = &object.cache else {
        panic!("{kind} {:?}", object.cache)
    };
    let expected = &built.parts()[0].single_body().unwrap().solid;
    assert_eq!(solids.len(), 1);
    let got = &solids[0];
    assert!((got.volume() - expected.volume()).abs() <= expected.volume() * 1e-7);
    assert!(got.bounds().low.distance_to(expected.bounds().low) < 1e-6);
    assert!(got.bounds().high.distance_to(expected.bounds().high) < 1e-6);
    xml
}

fn oval(vertical: bool, sweep: bool) -> ParametricModel {
    let size = Formula::of(&key("size"));
    let (a, b) = (size.clone() * 2., size.clone());
    let (radius_x, radius_y) = if vertical { (b, a) } else { (a, b) };
    let outline = PlannedProfile2d::Ellipse {
        center: [size.clone(), -size.clone()],
        radius_x,
        radius_y,
    };
    let sketch = PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(outline)),
        vec![],
    )
    .unwrap();
    let on = PlannedPlane::xy();
    let height = size * 3.;
    let work = if sweep {
        FirstWork::Advanced(PlannedAdvancedShape::Sweep {
            on,
            sketch,
            path: PlannedPath3D::Polyline(vec![
                [0.; 3].map(Formula::mm),
                [Formula::mm(0.), Formula::mm(0.), height],
            ]),
            up: None,
        })
    } else {
        FirstWork::Pad {
            on,
            sketch,
            height,
            origin: StepOrigin::Authored,
        }
    };
    model(
        PlannedPart::single(
            key("part"),
            FirstFeature {
                name: key("stock"),
                work,
            },
            vec![],
        ),
        Formula::mm(3.),
    )
    .unwrap()
}

#[test]
fn ellipse_diameters_and_center_follow_edits() {
    for vertical in [false, true] {
        let plan = oval(vertical, false);
        for size in [3., 4.] {
            let built = plan
                .with_parameter(&key("size"), Formula::mm(size))
                .unwrap()
                .rebuild()
                .unwrap();
            let xml = inspect(&built, "PartDesign::Pad", None);
            built
                .write_with_history(&key("native"), HistoryMode::Strict)
                .unwrap();
            assert!(xml.contains("Part::GeomEllipse"));
            assert!(xml.contains(&format!(
                r#"MajorRadius="{}" MinorRadius="{size}""#,
                size * 2.
            )));
            assert!(xml.contains(&format!(r#"CenterX="{size}" CenterY="-{size}""#)));
            assert!(xml.contains(&format!(
                r#"AngleXU="{}""#,
                if vertical {
                    std::f64::consts::FRAC_PI_2
                } else {
                    0.
                }
            )));
            assert_eq!(xml.matches("InternalAlignmentType=").count(), 2);
            for i in 3..=6 {
                assert!(
                    xml.lines()
                        .any(|l| l.contains(&format!(r#"path=".Constraints[{i}]""#))
                            && l.contains("Parameters.p_size"))
                );
            }
        }
    }
}

#[test]
fn normal_sweep() {
    let built = oval(false, true).rebuild().unwrap();
    strict(&built, "extrusion-only");
    let xml = inspect(&built, "Part::Extrusion", None);
    assert!(xml.contains("Part::GeomEllipse") && xml.contains(".LengthFwd"));
}

#[test]
fn free_shapes_are_native_by_default_but_strict_preflight_is_extrusion_only() {
    for case in shapes::cases()
        .into_iter()
        .filter(|c| matches!(c.name, "cone" | "revolve" | "loft"))
    {
        let plan = case.initial();
        case.compare(&plan, case.values[0]);
        if let Ok(invalid) = plan.with_parameter(&key("size"), (case.unit)(case.invalid)) {
            assert!(invalid.rebuild().is_err());
        }
        let built = plan.rebuild().unwrap();
        strict(&built, "extrusion-only");
        assert!(
            built
                .write(&key("native"))
                .unwrap()
                .transfers
                .iter()
                .all(|t| !t.outcome.is_loss())
        );
    }
}

#[test]
fn advanced_results_and_losses() {
    use PlannedAdvancedOp::*;
    use PlannedAdvancedShape::*;
    for case in advanced::cases() {
        let plan = case.model();
        let body = plan.parts()[0].single_body().unwrap();
        let built = plan.rebuild().unwrap();
        let swap = "ellipse fixed because parameter edits may swap major and minor axes";
        let why = match body.then.last().map(|s| &s.work) {
            None => match &body.first.work {
                FirstWork::Pad { .. } => {
                    strict(&built, "swap");
                    inspect(&built, "Part::Feature", Some(swap));
                    for (size, reason) in [
                        (
                            2.,
                            "ellipse fixed because equal radii leave no unique major axis for Sketcher",
                        ),
                        (3., swap),
                    ] {
                        let edited = plan
                            .with_parameter(&key("size"), Formula::mm(size))
                            .unwrap()
                            .rebuild()
                            .unwrap();
                        strict(&edited, reason);
                        inspect(&edited, "Part::Feature", Some(reason));
                    }
                    continue;
                }
                FirstWork::Shape(PlannedShape::Advanced(a)) => match a.as_ref() {
                    Sweep { .. } => swap,
                    SweepBetween { .. } => {
                        "section sweep fixed because stop interpolation and transported frames cannot be bound"
                    }
                    ThreadRidge { .. } => {
                        "thread ridge fixed because helical tooth geometry cannot be bound"
                    }
                    BeveledExtrude { .. } => {
                        strict(&built, "extrusion-only");
                        let xml = inspect(&built, "Part::Loft", None);
                        assert_eq!(xml.matches("Sketcher::SketchObject").count(), 4);
                        continue;
                    }
                },
                _ => unreachable!(),
            },
            Some(Work::Move(PlannedTransform::ShapeOp(op))) => {
                let PlannedShapeOp::Advanced(a) = op.as_ref() else {
                    unreachable!()
                };
                match a.as_ref() {
                    Blend { .. } => "blend fixed because smooth union sampling cannot be bound",
                    ShellAround { .. } => {
                        "outward shell fixed because open faces lack stable FreeCAD references"
                    }
                    Thicken { .. } => {
                        "thicken fixed because face selections lack stable FreeCAD references"
                    }
                    Draft { .. } => {
                        "draft fixed because neutral plane and face selections cannot be bound"
                    }
                    Stretch { .. } => {
                        "stretch fixed because split-plane deformation has no FreeCAD feature"
                    }
                    MoveFaces { .. } => {
                        "move faces fixed because face offsets lack stable FreeCAD references"
                    }
                    PushFaces { .. } => {
                        "push faces fixed because face regions lack stable FreeCAD references"
                    }
                    RoundFiltered { .. } => {
                        "filtered fillet fixed because edge queries cannot be bound in FreeCAD"
                    }
                    ChamferFiltered { .. } => {
                        "filtered chamfer fixed because edge queries cannot be bound in FreeCAD"
                    }
                }
            }
            Some(Work::Boolean { .. }) => {
                "Boolean with a free shape tool fixed because the tool is not a PartDesign extrusion"
            }
            _ => unreachable!(),
        };
        strict(&built, "extrusion-only");
        inspect(&built, "Part::Feature", Some(why));
    }
}

#[test]
fn unsupported_sweep_frame_and_nonrectangular_bevel() {
    let plan = oval(false, true);
    let mut part = plan.parts()[0].clone();
    let first = &part.single_body().unwrap().first.work;
    let Some(PlannedAdvancedShape::Sweep {
        on, sketch, path, ..
    }) = first.advanced().cloned()
    else {
        unreachable!()
    };
    for (shape, why) in [
        (
            PlannedAdvancedShape::Sweep {
                on: on.clone(),
                sketch,
                path,
                up: Some(PlannedDirection::Cardinal(CardinalAxis::PosX)),
            },
            "sweep fixed because path transitions or transported profile orientation cannot be bound",
        ),
        (
            PlannedAdvancedShape::BeveledExtrude {
                on,
                sketch: PlannedSketch::new(
                    vec![],
                    vec![],
                    PlannedLoop::Profile2d(Box::new(PlannedProfile2d::RegularPolygon {
                        center: [0.; 2].map(Formula::mm),
                        radius: Formula::of(&key("size")),
                        sides: Formula::number(6.),
                        rotation: Formula::degrees(0.),
                    })),
                    vec![],
                )
                .unwrap(),
                height: Formula::mm(10.),
                bevel: Formula::mm(0.5),
            },
            "beveled extrusion fixed because the inset cannot be bound as four rectangular sections",
        ),
    ] {
        part.single_body_mut().unwrap().first.work = FirstWork::Advanced(shape);
        let built = model(part.clone(), Formula::mm(3.))
            .unwrap()
            .rebuild()
            .unwrap();
        strict(&built, "extrusion-only");
        inspect(&built, "Part::Feature", Some(why));
    }
}
