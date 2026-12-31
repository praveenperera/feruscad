//! Inspect authored objects and independently reopen fixed solids.
#[path = "shapes/cases.rs"]
mod cases;
use cases::{key, model};
use feruscad_files::{FcstdCache, parametric::*, read_fcstd};
use std::io::{Cursor, Read};
use zip::ZipArchive;

fn driver() -> Formula {
    Formula::of(&key("size"))
}

#[track_caller]
fn inspect(model: ParametricModel, expected: Result<(&str, &str), &str>) -> WrittenOutput {
    let built = model.rebuild().unwrap();
    let output = built.write(&key("native")).unwrap();
    let mut zip = ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(zip.by_name("GuiDocument.xml").unwrap().size() > 0);
    assert!(xml.contains("Spreadsheet::Sheet") && xml.contains(r#"alias="p_size""#));
    let doc = read_fcstd(&output.bytes).unwrap();
    match expected {
        Ok((kind, path)) => {
            assert!(
                doc.objects.iter().any(|o| o.kind == kind),
                "{kind} {:?}",
                output.transfers
            );
            assert!(
                xml.lines()
                    .any(|line| line.contains(&format!(r#"path=".{path}"#))
                        && line.contains("Parameters.p_size")),
                "{kind} {path} {xml}"
            );
            assert!(
                output
                    .transfers
                    .iter()
                    .any(|t| t.what == IntentKind::Features && t.outcome == Outcome::Translated)
            );
            assert!(
                output.transfers.iter().all(|t| !t.outcome.is_loss()),
                "{:?}",
                output.transfers
            );
        }
        Err(reason) => {
            assert!(
                output
                    .transfers
                    .iter()
                    .any(|t| t.what == IntentKind::Features
                        && t.outcome == Outcome::Fixed
                        && t.why.contains(reason)),
                "{reason} {:?}",
                output.transfers
            );
            assert!(xml.contains(".brp"));
            let fixed = doc
                .objects
                .iter()
                .find(|o| o.kind == "Part::Feature")
                .unwrap();
            let FcstdCache::Solids(solids) = &fixed.cache else {
                panic!("missing {reason} solid")
            };
            let expected = &built.parts()[0].single_body().unwrap().solid;
            assert_eq!(solids.len(), expected.bodies().unwrap().len());
            let volume: f64 = solids.iter().map(|s| s.volume()).sum();
            assert!((volume - expected.volume()).abs() <= expected.volume() * 1e-7);
        }
    }
    output
}

#[test]
fn free_shapes_and_operations() {
    for case in cases::cases() {
        let expected = match case.name {
            "cone" => Ok(("Part::Cone", "Radius2")),
            "sphere" => Ok(("Part::Sphere", "Radius")),
            "torus" => Ok(("Part::Torus", "Radius2")),
            "revolve" => Ok(("Part::Revolution", "Angle")),
            "loft" => Ok(("Part::Loft", "Constraints[0]")),
            "mirror" => Ok(("Part::Mirroring", "Base.x")),
            "polyline" | "arc" => Err("pipe"),
            "boolean" => Err("Boolean"),
            name => Err(name),
        };
        let plan = case.initial();
        case.compare(&plan, case.values[0]);
        if let Ok(invalid) = plan.with_parameter(&key("size"), (case.unit)(case.invalid)) {
            assert!(invalid.rebuild().is_err());
        }
        inspect(plan, expected);
    }
}

fn pad(outline: PlannedProfile2d) -> PlannedPart {
    let sketch = PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(outline)),
        vec![],
    )
    .unwrap();
    PlannedPart::single(
        key("part"),
        FirstFeature {
            name: key("stock"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch,
                height: Formula::mm(3.),
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}

fn polygon() -> PlannedProfile2d {
    PlannedProfile2d::RegularPolygon {
        center: [0.; 2].map(Formula::mm),
        radius: driver(),
        sides: Formula::number(6.),
        rotation: Formula::degrees(15.),
    }
}

#[test]
fn driven_profiles() {
    use PlannedProfile2d::*;
    use PlannedSegment2d::*;
    let mm = Formula::mm;
    let slot = Slot {
        from: [0., 0.].map(mm),
        to: [8., 0.].map(mm),
        width: driver(),
    };
    let path = Path {
        start: [0., 0.].map(mm),
        segments: vec![
            LineTo {
                x: driver(),
                y: mm(0.),
            },
            ArcTo {
                through: [driver() + mm(2.), mm(2.)],
                x: driver(),
                y: mm(4.),
            },
            LineTo {
                x: mm(0.),
                y: mm(4.),
            },
        ],
        closed: true,
    };
    for (outline, property) in [
        (slot.clone(), "Constraints[1]"),
        (
            Offset {
                base: Box::new(slot.clone()),
                distance: mm(1.),
                join: PlannedCornerJoin::Round,
            },
            "Constraints[1]",
        ),
        (
            Boolean {
                op: ProfileBoolOp::Difference,
                left: Box::new(polygon()),
                right: Box::new(RegularPolygon {
                    center: [0.; 2].map(mm),
                    radius: mm(1.),
                    sides: Formula::number(4.),
                    rotation: Formula::degrees(0.),
                }),
            },
            "Constraints[0]",
        ),
        (polygon(), "Constraints[0]"),
        (path, "Constraints[2]"),
    ] {
        inspect(
            model(pad(outline), mm(4.)).unwrap(),
            Ok(("Sketcher::SketchObject", property)),
        );
    }
    let offset = Offset {
        base: Box::new(polygon()),
        distance: mm(1.),
        join: PlannedCornerJoin::Round,
    };
    let boolean = Boolean {
        op: ProfileBoolOp::Union,
        left: Box::new(polygon()),
        right: Box::new(slot),
    };
    for (outline, reason) in [(offset, "2D offset"), (boolean, "2D Boolean")] {
        inspect(model(pad(outline), mm(4.)).unwrap(), Err(reason));
    }
}

#[test]
fn patterns_keep_all_copies() {
    use PatternLayout::*;
    let mm = Formula::mm;
    let x = [20., 0., 0.].map(mm);
    for (layout, reason) in [
        (
            Linear {
                count: driver(),
                step: x.clone(),
                centered: false,
            },
            "linear pattern",
        ),
        (
            Grid {
                cols: driver(),
                rows: Formula::number(2.),
                step_x: x,
                step_y: [0., 20., 0.].map(mm),
                centered: false,
                row_stagger: None,
            },
            "grid pattern",
        ),
        (
            Circular {
                count: driver(),
                origin: [20., 0., 0.].map(mm),
                axis: PlannedDirection::Cardinal(CardinalAxis::PosZ),
                start_angle: Formula::degrees(0.),
                step_angle: None,
            },
            "circular pattern",
        ),
        (
            Ring {
                count: driver(),
                radius: mm(20.),
                start_angle: Formula::degrees(0.),
                step_angle: Formula::degrees(120.),
            },
            "circular pattern",
        ),
    ] {
        let mut part = cases::part(PlannedShape::Sphere {
            center: [0.; 3].map(mm),
            radius: mm(2.),
        });
        part.single_body_mut().unwrap().then.push(PlannedFeature {
            name: key("copies"),
            work: Work::Pattern(PlannedPattern {
                op: PatternOp::Body,
                layout: Box::new(layout),
            }),
            origin: StepOrigin::Authored,
        });
        inspect(model(part, Formula::number(3.)).unwrap(), Err(reason));
    }
}

#[test]
fn mechanical_and_print_settings() {
    use PlannedMechanical::*;
    let mm = Formula::mm;
    let on = PlannedPlane::xy;
    for (feature, reason) in [
        (
            Gear(Box::new(PlannedGear {
                on: on(),
                thickness: driver(),
                tooth: PlannedTooth::new(mm(1.)),
                kind: PlannedGearKind::External {
                    teeth: Formula::number(24.),
                    shift: Formula::number(0.),
                },
            })),
            "gear",
        ),
        (
            ThreadedRod {
                on: on(),
                diameter: mm(8.),
                pitch: mm(1.5),
                length: driver(),
                clearance: mm(0.2),
                left_hand: false,
                profile: Default::default(),
            },
            "thread",
        ),
        (
            Spring {
                on: on(),
                wire_diameter: mm(2.),
                coil_diameter: mm(20.),
                turns: Formula::number(2.),
                pitch: driver(),
            },
            "spring",
        ),
    ] {
        let mut part = PlannedPart::single(
            key("part"),
            FirstFeature {
                name: key("stock"),
                work: FirstWork::Mechanical(feature),
            },
            vec![],
        );
        part.print_settings = Some(PlannedPrintSettings {
            supports: Some(PlannedSupports::FromBed),
            pieces: Some(Formula::number(2.)),
            brim: Some(driver()),
            first_layer_relief: Some(mm(0.2)),
            ..Default::default()
        });
        let out = inspect(model(part, mm(6.)).unwrap(), Err(reason));
        assert!(
            out.transfers
                .iter()
                .any(|t| t.what == IntentKind::Requirements
                    && t.outcome == Outcome::Unsupported
                    && t.why.contains("print settings"))
        );
    }
}

#[test]
fn spreadsheet_equations_drive_placement_and_dimensions() {
    let mm = Formula::mm;
    let mut plan = ModelParts {
        parameters: Parameters::new(vec![
            (key("size"), mm(3.)),
            (key("height"), (driver() / mm(2.)).floor() * mm(6.)),
        ])
        .unwrap(),
        outputs: vec![PlannedOutput {
            name: key("native"),
            format: OutputFormat::FreeCad,
        }],
        ..Default::default()
    };
    plan.parts.push(cases::part(PlannedShape::Cone {
        on: PlannedPlane::xy_offset(driver()),
        bottom_radius: mm(4.),
        top_radius: mm(1.),
        height: Formula::of(&key("height")),
    }));
    let output = inspect(
        ParametricModel::new(key("test"), plan).unwrap(),
        Ok(("Part::Cone", "Placement.Base.z")),
    );
    let mut xml = String::new();
    ZipArchive::new(Cursor::new(output.bytes))
        .unwrap()
        .by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(xml.contains(r#"content="=(floor((p_size / 2)) * 6)" alias="p_height""#));
    assert!(xml.contains(r#"path=".Height" expression="(Parameters.p_height) * 1 mm""#));
}

#[test]
fn loft_sections_use_profile_dimensions_and_datum_offsets() {
    let sections = [Formula::mm(0.), driver()].map(|offset| PlannedSection {
        on: PlannedPlane::xy_offset(offset),
        sketch: PlannedSketch::new(
            vec![],
            vec![],
            PlannedLoop::Profile2d(Box::new(polygon())),
            vec![],
        )
        .unwrap(),
    });
    let plan = model(
        cases::part(PlannedShape::Loft {
            sections: sections.to_vec(),
        }),
        Formula::mm(4.),
    )
    .unwrap();
    let output = inspect(plan, Ok(("Part::Loft", "Placement.Base.z")));
    let doc = read_fcstd(&output.bytes).unwrap();
    assert_eq!(
        doc.objects
            .iter()
            .filter(|o| o.kind == "Sketcher::SketchObject")
            .count(),
        2
    );
}

#[test]
fn changing_vertex_count_requires_a_fixed_polygon() {
    let outline = PlannedProfile2d::RegularPolygon {
        center: [0.; 2].map(Formula::mm),
        radius: Formula::mm(5.),
        sides: driver(),
        rotation: Formula::degrees(0.),
    };
    inspect(
        model(pad(outline), Formula::number(7.)).unwrap(),
        Err("side count"),
    );
}
