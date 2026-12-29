//! Public export tests, including the shared strict preflight.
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
    let output = if let Some(why) = loss {
        strict(built, why);
        built.write(&key("native"))
    } else {
        built.write_with_history(&key("native"), HistoryMode::Strict)
    }
    .unwrap();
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
    let xml = inspect(&built, "Part::Extrusion", None);
    assert!(xml.contains("Part::GeomEllipse") && xml.contains(".LengthFwd"));
}

#[test]
fn free_shapes_are_native_in_strict_mode() {
    for case in shapes::cases().into_iter().filter(|c| {
        matches!(
            c.name,
            "cone" | "sphere" | "torus" | "revolve" | "loft" | "mirror"
        )
    }) {
        let plan = case.initial();
        case.compare(&plan, case.values[0]);
        if let Ok(invalid) = plan.with_parameter(&key("size"), (case.unit)(case.invalid)) {
            assert!(invalid.rebuild().is_err());
        }
        let built = plan.rebuild().unwrap();
        assert!(
            built
                .write_with_history(&key("native"), HistoryMode::Strict)
                .unwrap()
                .transfers
                .iter()
                .all(|t| !t.outcome.is_loss())
        );
    }
}

fn advanced(first: FirstWork, edits: Vec<Work>, size: Formula) -> Rebuilt {
    let part = PlannedPart::single(
        key("part"),
        FirstFeature {
            name: key("stock"),
            work: first,
        },
        edits
            .into_iter()
            .enumerate()
            .map(|(i, work)| PlannedFeature {
                name: key(&format!("edit{i}")),
                work,
                origin: StepOrigin::Authored,
            })
            .collect(),
    );
    model(part, size).unwrap().rebuild().unwrap()
}

fn rect(width: f64, height: f64) -> PlannedSketch {
    let mm = Formula::mm;
    let profile = PlannedProfile2d::Path {
        start: [mm(0.), mm(0.)],
        segments: [[width, 0.], [width, height], [0., height]]
            .map(|[x, y]| PlannedSegment2d::LineTo { x: mm(x), y: mm(y) })
            .into(),
        closed: true,
    };
    PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(profile)),
        vec![],
    )
    .unwrap()
}

fn ellipse(x: Formula, y: Formula) -> PlannedSketch {
    PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(PlannedProfile2d::Ellipse {
            center: [1., -1.].map(Formula::mm),
            radius_x: x,
            radius_y: y,
        })),
        vec![],
    )
    .unwrap()
}

fn pad(sketch: PlannedSketch, height: f64) -> FirstWork {
    FirstWork::Pad {
        on: PlannedPlane::xy(),
        sketch,
        height: Formula::mm(height),
        origin: StepOrigin::Authored,
    }
}

#[test]
fn advanced_shapes_and_losses() {
    use PlannedAdvancedShape::*;
    let mm = Formula::mm;
    let size = || Formula::of(&key("size"));
    let path = || PlannedPath3D::Polyline(vec![[0.; 3].map(mm), [0., 0., 8.].map(mm)]);
    let swap = "ellipse fixed because parameter edits may swap major and minor axes";
    for (value, reason) in [
        (1., swap),
        (
            2.,
            "ellipse fixed because equal radii leave no unique major axis for Sketcher",
        ),
        (3., swap),
    ] {
        let built = advanced(pad(ellipse(size(), mm(2.)), 3.), vec![], mm(value));
        inspect(&built, "Part::Feature", Some(reason));
    }
    let build = |shape| advanced(FirstWork::Advanced(shape), vec![], mm(1.));
    let bevel = build(BeveledExtrude {
        on: PlannedPlane::xy(),
        sketch: rect(12., 10.),
        height: mm(8.),
        bevel: size(),
    });
    let xml = inspect(&bevel, "Part::Loft", None);
    assert_eq!(xml.matches("Sketcher::SketchObject").count(), 4);
    for (shape, why) in [
        (
            Sweep {
                on: PlannedPlane::xy_offset(mm(2.)),
                sketch: ellipse(mm(2.), size()),
                path: path(),
                up: Some(PlannedDirection::Cardinal(CardinalAxis::PosY)),
            },
            swap,
        ),
        (
            SweepBetween {
                stops: vec![
                    (Formula::number(0.), ellipse(mm(2.), mm(2.))),
                    (Formula::number(1.), ellipse(size(), mm(2.))),
                ],
                path: path(),
                straight: true,
                up: None,
            },
            "section sweep fixed because stop interpolation and transported frames cannot be bound",
        ),
        (
            ThreadRidge {
                radius: mm(5.),
                pitch: mm(3.),
                height: mm(9.),
                depth: size(),
                half_width: mm(0.8),
                crest: mm(0.1),
            },
            "thread ridge fixed because helical tooth geometry cannot be bound",
        ),
    ] {
        inspect(&build(shape), "Part::Feature", Some(why));
    }
}

#[test]
fn advanced_operation_losses() {
    use PlannedAdvancedOp::*;
    use PlannedEdgeFilter::*;
    use feruscad_kernel::FaceName;
    let mm = Formula::mm;
    let size = || Formula::of(&key("size"));
    let top = || FaceName::feature("stock").end();
    let side = || FaceName::feature("stock").side(0, 4);
    let stock = || pad(rect(12., 10.), 8.);
    let round = "filtered fillet fixed because edge queries cannot be bound in FreeCAD";
    let chamfer = "filtered chamfer fixed because edge queries cannot be bound in FreeCAD";
    for (op, why) in [
        (
            ShellAround {
                wall: size(),
                open_flat: false,
                open_faces: vec![top()],
            },
            "outward shell fixed because open faces lack stable FreeCAD references",
        ),
        (
            Thicken {
                thickness: size(),
                faces: vec![top()],
            },
            "thicken fixed because face selections lack stable FreeCAD references",
        ),
        (
            Draft {
                faces: vec![side()],
                neutral: PlannedPlane::xy(),
                angle: size(),
            },
            "draft fixed because neutral plane and face selections cannot be bound",
        ),
        (
            Stretch {
                axis: PlannedDirection::Cardinal(CardinalAxis::PosZ),
                at: mm(4.),
                delta: size(),
            },
            "stretch fixed because split-plane deformation has no FreeCAD feature",
        ),
        (
            MoveFaces {
                faces: vec![top()],
                distance: size(),
                others: mm(0.),
            },
            "move faces fixed because face offsets lack stable FreeCAD references",
        ),
        (
            PushFaces {
                faces: vec![top()],
                distance: size(),
            },
            "push faces fixed because face regions lack stable FreeCAD references",
        ),
        (
            RoundFiltered {
                filter: vec![
                    Straight,
                    Convex,
                    Along(PlannedDirection::Vector([0., 0., 1.].map(mm))),
                    At([mm(0.), mm(0.), size()]),
                ],
                radius: size(),
            },
            round,
        ),
        (
            ChamferFiltered {
                filter: vec![Along(PlannedDirection::Cardinal(CardinalAxis::PosZ))],
                size: size(),
            },
            chamfer,
        ),
        (
            Blend {
                other: Box::new(Operand::Prism {
                    on: PlannedPlane::xy(),
                    sketch: rect(12., 3.),
                    height: mm(14.),
                }),
                radius: size(),
                cell: mm(0.25),
            },
            "blend fixed because smooth union sampling cannot be bound",
        ),
    ] {
        let value = if matches!(op, Draft { .. }) {
            Formula::degrees(1.)
        } else {
            mm(1.)
        };
        inspect(
            &advanced(stock(), vec![Work::Advanced(op)], value),
            "Part::Feature",
            Some(why),
        );
    }
    for (first, edits, why) in [
        (
            pad(rect(12., 10.), 8.),
            vec![
                Work::Boolean {
                    op: Boolean::Join,
                    tool: Operand::Prism {
                        on: PlannedPlane::xy(),
                        sketch: rect(12., 3.),
                        height: mm(14.),
                    },
                },
                Work::Advanced(RoundFiltered {
                    filter: vec![Concave],
                    radius: size(),
                }),
            ],
            round,
        ),
        (
            pad(ellipse(mm(8.), mm(6.)), 8.),
            vec![Work::Advanced(ChamferFiltered {
                filter: vec![Curved],
                size: size(),
            })],
            chamfer,
        ),
        (
            pad(rect(12., 10.), 8.),
            vec![Work::Boolean {
                op: Boolean::Cut,
                tool: Operand::Advanced(PlannedAdvancedShape::BeveledExtrude {
                    on: PlannedPlane::xy_offset(mm(4.)),
                    sketch: rect(6., 6.),
                    height: mm(8.),
                    bevel: size(),
                }),
            }],
            "Boolean with a free shape tool fixed because the tool is not a PartDesign extrusion",
        ),
    ] {
        inspect(&advanced(first, edits, mm(1.)), "Part::Feature", Some(why));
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
        inspect(&built, "Part::Feature", Some(why));
    }
}
