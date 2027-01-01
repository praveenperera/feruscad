//! Kernel recipes and local design intent across the checked part writers.
#[path = "shared/parametric.rs"]
mod common;
use common::*;
use feruscad_exchange::{
    Format, Outcome, ParametricEditability as Editability, ParametricExportError,
    ParametricTarget as Writer, export_parametric,
};
use feruscad_files::parametric::freeform_topo::{Curve, PathFrame, PathTwist, Wiring};
use feruscad_files::parametric::solid_op::EdgeRounds;
use feruscad_files::parametric::surface_detail::{
    DetailSide, PlannedSkin, SkinReach, SkinSource, SurfaceDetail,
};
use feruscad_files::parametric::terms::{Edges, Face, On, Outline, Point, Positive, Turn, Way};
use feruscad_files::parametric::*;
use feruscad_kernel::{FaceName, TextAlign};

fn rectangle(width: f64, height: f64) -> PlannedSketch {
    let path = PlannedProfile2d::Path {
        start: xy(0., 0.),
        segments: [xy(width, 0.), xy(width, height), xy(0., height)]
            .map(|[x, y]| PlannedSegment2d::LineTo { x, y })
            .to_vec(),
        closed: true,
    };
    PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(path)),
        vec![],
    )
    .unwrap()
}

fn fixed(part: PlannedPart, expected: &[(&str, &str)], extra: &[&str]) {
    fixed_with(WRITERS, Parameters::default(), part, expected, extra);
}

fn fixed_with(
    writers: &[(Writer, Format)],
    parameters: Parameters,
    part: PlannedPart,
    expected: &[(&str, &str)],
    extra: &[&str],
) {
    let built = model(ModelParts {
        parameters,
        parts: vec![part],
        ..Default::default()
    })
    .rebuild()
    .unwrap();
    let solid = &built.parts()[0].single_body().unwrap().solid;
    for &(writer, format) in writers {
        let export = |mode| export_parametric(&built, &key("part"), writer, mode);
        let Err(ParametricExportError::StrictHistoryRefused {
            target, reasons, ..
        }) = export(HistoryMode::Strict)
        else {
            panic!("{writer:?} should refuse {expected:?}");
        };
        assert_eq!(target, writer);
        let file = export(HistoryMode::AllowFixed)
            .unwrap_or_else(|e| panic!("{writer:?} {expected:?}: {e}"));
        assert_eq!(file.editability, Editability::CheckedFixedSolid);
        for items in [&reasons, &file.transfers] {
            for (id, kind) in expected {
                loss(items, kind);
                for property in ["history", "operation"] {
                    assert!(items.iter().any(|t| t.item == *id
                        && t.property == property
                        && (property == "history" || t.reason == *kind)
                        && t.outcome == Outcome::Unsupported));
                }
            }
            for reason in extra {
                loss(items, reason);
            }
        }
        let actual = readback(&file, format, solid);
        actual.topology().unwrap();
        actual.to_mesh().to_solid().unwrap();
    }
}

#[test]
fn rounded_pipe() {
    fixed(
        PlannedPart::from_steps(
            key("part"),
            key("stock"),
            SolidOp::Sweep {
                outline: Outline(rectangle(0.8, 0.6).into()),
                path: Wiring {
                    pieces: vec![Curve::Bent {
                        corners: [[0., 0., 0.], [0., 0., 10.], [10., 0., 10.]]
                            .map(|p| Point(p.map(mm)))
                            .to_vec(),
                        radius: Positive(mm(3.)),
                    }],
                },
                frame: PathFrame::Steady {},
                twist: PathTwist::None {},
            },
            vec![],
        ),
        &[("stock", "rounded_pipe")],
        &["path"],
    );
}

#[test]
fn roof() {
    fixed(
        PlannedPart::from_steps(
            key("part"),
            key("stock"),
            SolidOp::Roof {
                outline: Outline(rectangle(12., 10.).into()),
                angle: Turn(Formula::degrees(40.)),
            },
            vec![],
        ),
        &[("stock", "roof")],
        &["path"],
    );
}

fn prism() -> Operand {
    Operand::Prism {
        on: PlannedPlane::xy(),
        sketch: rectangle(20., 18.),
        height: mm(8.),
    }
}

#[test]
fn uneven_chamfer_and_split() {
    fixed(
        PlannedPart::from_steps(
            key("part"),
            key("stock"),
            PlannedSolid::stock(prism()),
            vec![
                (
                    key("bevel"),
                    SolidEdit::UnevenChamfer {
                        edges: Edges(vec![PlannedEdgeFilter::At([10., 0., 8.].map(mm))]),
                        reference: Face(FaceName::feature("stock").end()),
                        on: Positive(mm(1.)),
                        across: Positive(mm(2.)),
                    },
                ),
                (
                    key("trim"),
                    SolidEdit::Split {
                        plane: On(PlannedPlane::xy_offset(mm(3.))),
                        positive: true,
                    },
                ),
            ],
        ),
        &[
            ("stock", "stock"),
            ("bevel", "uneven_chamfer"),
            ("trim", "split"),
        ],
        &["path", "at"],
    );
}

#[test]
fn only_fusion_keeps_the_steps_of_nested_stock() {
    let body = PlannedBody {
        name: key("tool"),
        first: FirstFeature {
            name: key("ball"),
            work: FirstWork::Shape(PlannedShape::Sphere {
                center: [0.; 3].map(mm),
                radius: mm(4.),
            }),
        },
        then: vec![],
    };
    let part = || {
        let stock = PlannedSolid::stock(Operand::Construction(Box::new(body.clone())));
        PlannedPart::from_steps(key("part"), key("stock"), stock, vec![])
    };
    let others: Vec<_> = WRITERS
        .iter()
        .copied()
        .filter(|(_, format)| *format != Format::F3d)
        .collect();
    fixed_with(
        &others,
        Parameters::default(),
        part(),
        &[("stock", "stock"), ("ball", "sphere")],
        &[],
    );
    #[cfg(feature = "fusion")]
    {
        let built = model(ModelParts {
            parts: vec![part()],
            ..Default::default()
        })
        .rebuild()
        .unwrap();
        let file = export_parametric(&built, &key("part"), Writer::Fusion, HistoryMode::Strict);
        let file = file.unwrap();
        assert_eq!(file.editability, Editability::EditableHistory);
        let lost: Vec<_> = file
            .transfers
            .iter()
            .filter(|t| t.outcome == Outcome::Unsupported && t.reason != "fusion_encoder_notice")
            .collect();
        assert!(lost.is_empty(), "{lost:?}");
    }
}

#[test]
fn face_healing_keeps_the_earlier_round_loss() {
    fixed(
        PlannedPart::from_steps(
            key("part"),
            key("stock"),
            PlannedSolid::stock(prism()),
            vec![
                (
                    key("round"),
                    SolidEdit::FilletEach {
                        rounds: vec![EdgeRounds {
                            edges: Edges(vec![PlannedEdgeFilter::At([10., 0., 8.].map(mm))]),
                            radius: Positive(mm(1.)),
                        }],
                    },
                ),
                (
                    key("heal"),
                    SolidEdit::RemoveFaces {
                        faces: vec![Face(FaceName::feature("round"))],
                    },
                ),
            ],
        ),
        &[
            ("stock", "stock"),
            ("round", "fillet_each"),
            ("heal", "remove_faces"),
        ],
        &["path", "at"],
    );
}

#[test]
fn lettering() {
    let font = include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf");
    let font = FontInput::new(font.as_slice()).unwrap();
    let parameters = Parameters::default()
        .with_content(key("font"), ContentInput::Font(font))
        .unwrap();
    let drawing = || {
        Outline(PlannedDrawing::Text {
            font: Reference::new(&key("font")),
            words: Words::Fixed("H".into()),
            size: mm(6.),
            align: TextAlign::Left,
        })
    };
    let on = || PlannedSkin {
        of: SkinSource::Current {},
        at: Point([4., 4., 8.].map(mm)),
        up: Way(PlannedDirection::Cardinal(CardinalAxis::PosY)),
        reach: SkinReach::Face,
    };
    let drawn = |side| SurfaceDetail::Drawn {
        drawing: drawing(),
        on: on(),
        side,
        depth: Positive(mm(1.)),
    };
    let pierced = SurfaceDetail::Pierced {
        drawing: drawing(),
        on: on(),
    };
    for (kind, detail) in [
        ("raised", drawn(DetailSide::Raised)),
        ("engraved", drawn(DetailSide::Engraved)),
        ("pierced", pierced),
    ] {
        fixed_with(
            WRITERS,
            parameters.clone(),
            PlannedPart::from_steps(
                key("part"),
                key("stock"),
                PlannedSolid::stock(prism()),
                vec![(key("letter"), SolidEdit::Detail { detail })],
            ),
            &[("stock", "stock"), ("letter", kind)],
            &["path"],
        );
    }
}

#[test]
fn calibrated_choice_drives_editable_plate() {
    let mut cut = drill(PlannedDrillHead::Plain);
    if let Work::Pocket { sketch, .. } = &mut cut {
        *sketch = PlannedSketch::new(
            sketch.points().to_vec(),
            sketch.rules().to_vec(),
            PlannedLoop::Circle {
                center: key("m"),
                radius: Formula::of(&key("diameter")) / 2.,
            },
            vec![],
        )
        .unwrap();
    }
    let mut input = parts(plate(), Some(cut));
    let printer = Parameters::calibration(0.4, 0.2, 0.1, [-0.1, 0.1, 0.25, 0.4]).unwrap();
    let mut parameters = Parameters::for_printer(
        vec![(key("nominal"), mm(4.))],
        printer,
        vec![(
            key("diameter"),
            Parameters::hole(Formula::of(&key("nominal"))),
        )],
    )
    .unwrap()
    .with_choice(key("fit"), vec!["Snug".into(), "Loose".into()], "Snug")
    .unwrap()
    .with_lookup(
        key("base"),
        key("fit"),
        vec![("Snug".into(), mm(6.)), ("Loose".into(), mm(9.))],
    )
    .unwrap()
    .with_fit_gap(key("gap"), key("fit"))
    .unwrap()
    .with_equations(vec![(
        key("thickness"),
        Formula::of(&key("base")) + Formula::of(&key("gap")),
    )])
    .unwrap();
    let m = &mut input.parts[0].manufacturing;
    m.auto_supports = true;
    m.brim = Some(false);
    m.plate = Some(2);
    m.spot = Some(xy(1., 2.));
    m.most_overhang = Some(mm(4.).squared());
    m.least_contact = Some(mm(3.).squared());
    m.most_reach = Some(mm(6.));
    m.body_gap = Some(mm(1.));
    m.least_width = Some(mm(0.4));
    m.auto_relief = true;
    let mut lid = plate();
    if let FirstWork::Pad { on, .. } = &mut lid {
        *on = PlannedPlane::xy_offset(Formula::of(&key("thickness")) + Formula::of(&key("gap")));
    }
    input.parts.push(PlannedPart::single(
        key("lid"),
        FirstFeature {
            name: key("cover"),
            work: lid,
        },
        vec![],
    ));
    let pair = [key("part"), key("lid")];
    input.requirements = vec![
        parameters
            .fit_of(key("joint"), pair.clone(), key("gap"), None)
            .unwrap(),
        parameters
            .keeps_clear(key("slide"), pair, [0., 0., 2.].map(mm), mm(0.05))
            .unwrap(),
    ];
    input.parameters = parameters;
    let original = model(input);
    let edited = original.with_choice(&key("fit"), "Loose").unwrap();
    let changed = edited
        .with_printer(Parameters::calibration(0.6, 0.3, 0.2, [-0.1, 0.2, 0.3, 0.5]).unwrap())
        .unwrap();
    for (plan, height) in [(original, 6.1), (edited, 9.4), (changed, 9.5)] {
        let built = plan.rebuild().unwrap();
        let solid = &built.parts()[0].single_body().unwrap().solid;
        assert!((solid.bounds().high.z - height).abs() < 1e-6);
        for &(writer, format) in WRITERS {
            let (mode, state) = if writer == Writer::Step {
                (HistoryMode::AllowFixed, Editability::CheckedFixedSolid)
            } else {
                (HistoryMode::Strict, Editability::EditableHistory)
            };
            let file = export_parametric(&built, &key("part"), writer, mode)
                .unwrap_or_else(|e| panic!("{writer:?}: {e:?}"));
            assert_eq!(file.editability, state);
            for reason in [
                "manufacturing_rules",
                "choice_selector",
                "printer_calibration",
                "hole_diameter_checks",
            ] {
                loss(&file.transfers, reason);
            }
            if state == Editability::EditableHistory {
                for name in ["nominal", "diameter", "base", "gap", "thickness"] {
                    assert!(
                        file.transfers.iter().any(|t| t.item == name
                            && t.property == "parameter"
                            && t.outcome == Outcome::Translated),
                        "{writer:?}: {name}"
                    );
                }
            }
            let rules = file
                .transfers
                .iter()
                .find(|t| t.property == "manufacturing")
                .unwrap()
                .consequence
                .as_ref()
                .unwrap();
            for field in [
                "auto_supports",
                "brim",
                "plate",
                "spot",
                "most_overhang",
                "least_contact",
                "most_reach",
                "body_gap",
                "least_width",
                "auto_relief",
            ] {
                assert!(rules.contains(field));
            }
            for (name, detail) in [
                ("joint", "calibrated per-side fit"),
                ("slide", "swept motion"),
            ] {
                assert!(file.transfers.iter().any(|t| t.item == name
                    && t.property == "requirement"
                    && t.outcome == Outcome::Invalidated
                    && t.consequence.as_ref().unwrap().contains(detail)));
            }
            let actual = readback(&file, format, solid);
            assert!((actual.bounds().high.z - height).abs() < 1e-6);
            let diameter = 4. + plan.printer().unwrap().hole_compensation;
            let area = 40. * 24. - std::f64::consts::PI * diameter * diameter / 4.;
            assert!((actual.volume() / height - area).abs() < 0.3);
        }
    }
}
