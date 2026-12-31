//! Exercise the authored operations, including secondary profiles, through
//! independent readers before and after changing a driving dimension.
#[path = "shared/parametric.rs"]
mod common;
#[path = "shared/free_form.rs"]
mod free_form;
#[path = "shared/heads.rs"]
mod heads;
use common::*;
use feruscad_exchange::{
    Format, ParametricEditability as Editability, ParametricExportError,
    ParametricTarget as Writer, export_parametric,
};
use feruscad_files::parametric::*;
use feruscad_kernel::FaceName;
use free_form::export_fixed;
use heads::keeps;

fn height() -> Formula {
    Formula::of(&key("thickness"))
}

fn exercise(first: FirstWork, later: Option<Work>, losses: &[&str]) {
    let plan = model(parts(first, later));
    let changed = plan.with_parameter(&key("thickness"), mm(9.)).unwrap();
    let mut previous: Option<(f64, feruscad_kernel::Bounds)> = None;
    for input in [plan, changed] {
        let built = input.rebuild().unwrap();
        let solid = &built.parts()[0].single_body().unwrap().solid;
        if let Some((volume, bounds)) = previous {
            assert!((solid.volume() - volume).abs() > 1.);
            assert_ne!(solid.bounds(), bounds);
        }
        previous = Some((solid.volume(), solid.bounds()));
        for &(writer, format) in WRITERS {
            let own = losses.iter().filter(|own| !keeps(writer, own));
            let losses: Vec<_> = own.copied().collect();
            let strict = export_parametric(&built, &key("part"), writer, HistoryMode::Strict);
            let fixed = writer == Writer::Step || !losses.is_empty();
            if fixed {
                let Err(ParametricExportError::StrictHistoryRefused {
                    target,
                    part,
                    reasons,
                }) = strict
                else {
                    panic!("{writer:?} should refuse {losses:?}");
                };
                assert_eq!(target, writer);
                assert_eq!(part, key("part"));
                for reason in &losses {
                    loss(&reasons, reason);
                }
                if writer == Writer::Step {
                    loss(&reasons, "step_fixed_brep");
                }
            } else {
                let file = strict.unwrap();
                assert_eq!(file.editability, Editability::EditableHistory);
                readback(&file, format, solid);
            }
            let file = export_fixed(&built, (writer, format));
            if fixed {
                assert_ne!(file.editability, Editability::EditableHistory);
                for reason in &losses {
                    loss(&file.transfers, reason);
                }
                if writer == Writer::Step {
                    loss(&file.transfers, "step_fixed_brep");
                }
            } else {
                assert_eq!(file.editability, Editability::EditableHistory);
            }
            let actual = readback(&file, format, solid);
            if losses.contains(&"ellipse") {
                let topology = actual.topology().unwrap();
                // Fusion gets the same walls without weights
                let is_weighted = format != Format::F3d;
                assert_eq!(
                    topology
                        .faces()
                        .iter()
                        .filter(|f| f
                            .spline()
                            .is_some_and(|(s, _)| s.is_rational() == is_weighted))
                        .count(),
                    4,
                    "{writer:?} lost ellipse walls"
                );
            }
        }
    }
}

#[test]
fn drill_heads() {
    for (head, reason) in [
        (
            PlannedDrillHead::Counterbore {
                radius: mm(4.),
                depth: mm(2.),
            },
            "counterbore",
        ),
        (
            PlannedDrillHead::Countersink {
                radius: mm(4.),
                angle: Formula::degrees(90.),
            },
            "countersink",
        ),
    ] {
        exercise(plate(), Some(drill(head)), &[reason]);
    }
}

#[test]
fn tool_patterns() {
    let count = Formula::number(3.);
    for (layout, reason) in [
        (
            PatternLayout::Linear {
                count: count.clone(),
                step: [12., 0., 0.].map(mm),
                centered: false,
            },
            "linear_pattern",
        ),
        (
            PatternLayout::Circular {
                count,
                origin: [20., 12., 0.].map(mm),
                axis: PlannedDirection::Cardinal(CardinalAxis::PosZ),
                start_angle: Formula::degrees(0.),
                step_angle: None,
            },
            "circular_pattern",
        ),
    ] {
        let pattern = PlannedPattern::new(
            layout,
            PatternOp::Cut(Operand::Prism {
                on: PlannedPlane::xy_offset(mm(-1.)),
                sketch: circle(8., 12., 1.),
                height: mm(12.),
            }),
        );
        exercise(plate(), Some(Work::Pattern(pattern)), &[reason]);
    }
}

#[test]
fn explicit_edge_finishes() {
    let stock = FaceName::feature("stock");
    let edges = vec![EdgeName([stock.side(1, 4), stock.side(2, 4)])];
    for work in [
        Work::Round {
            edges: edges.clone(),
            radius: mm(2.),
        },
        Work::Chamfer {
            edges,
            size: mm(2.),
        },
    ] {
        exercise(plate(), Some(work), &[]);
    }
}

#[test]
fn edge_queries() {
    use PlannedEdgeFilter::*;
    let filter = vec![
        Straight,
        Convex,
        Along(PlannedDirection::Cardinal(CardinalAxis::PosZ)),
        At([0., 0., 2.].map(mm)),
    ];
    for (op, reason) in [
        (
            PlannedAdvancedOp::RoundFiltered {
                filter: filter.clone(),
                radius: mm(2.),
            },
            "round_filtered",
        ),
        (
            PlannedAdvancedOp::ChamferFiltered {
                filter,
                size: mm(2.),
            },
            "chamfer_filtered",
        ),
    ] {
        exercise(
            plate(),
            Some(Work::Advanced(op)),
            &[reason, "straight", "convex", "along", "at"],
        );
    }
}

#[test]
fn shell() {
    exercise(
        plate(),
        Some(Work::Move(PlannedTransform::ShapeOp(Box::new(
            PlannedShapeOp::Shell {
                thickness: mm(1.),
                open_faces: vec![FaceName::feature("stock").end()],
            },
        )))),
        &["shell"],
    );
}

#[test]
fn turned_profile() {
    exercise(
        FirstWork::Shape(PlannedShape::Revolve {
            on: PlannedPlane::xy(),
            sketch: circle(0., 0., 1.),
            axis_origin: [height(), mm(0.)],
            axis_dir: [0., 1.].map(Formula::number),
            angle: Formula::degrees(90.),
        }),
        None,
        &["revolve"],
    );
}

fn ellipse() -> PlannedSketch {
    PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(PlannedProfile2d::Ellipse {
            center: xy(0., 0.),
            radius_x: mm(3.),
            radius_y: mm(2.),
        })),
        vec![],
    )
    .unwrap()
}

#[test]
fn elliptical_pad() {
    exercise(pad(ellipse()), None, &["ellipse"]);
}

#[test]
fn sweep() {
    exercise(
        FirstWork::Advanced(PlannedAdvancedShape::Sweep {
            on: PlannedPlane::xy(),
            sketch: ellipse(),
            path: PlannedPath3D::Polyline(vec![[0.; 3].map(mm), [mm(0.), mm(0.), height()]]),
            up: None,
        }),
        None,
        &["sweep", "ellipse"],
    );
}

#[test]
fn loft() {
    exercise(
        FirstWork::Shape(PlannedShape::Loft {
            sections: vec![
                PlannedSection {
                    on: PlannedPlane::xy(),
                    sketch: circle(0., 0., 3.),
                },
                PlannedSection {
                    on: PlannedPlane::xy_offset(height()),
                    sketch: ellipse(),
                },
            ],
        }),
        None,
        &["loft", "ellipse"],
    );
}

#[test]
fn bevel() {
    let FirstWork::Pad { sketch, .. } = plate() else {
        unreachable!()
    };
    exercise(
        FirstWork::Advanced(PlannedAdvancedShape::BeveledExtrude {
            on: PlannedPlane::xy(),
            sketch,
            height: height(),
            bevel: mm(1.),
        }),
        None,
        &["beveled_extrude"],
    );
}

#[cfg(feature = "solidworks")]
#[test]
fn editable_cut_patterns_track_spacing() {
    use feruscad_exchange::{Exchange, Format, Inputs, Limits, Origin, Outcome};
    let count = Formula::number(3.);
    let step = [Formula::of(&key("pitch")), mm(0.), mm(0.)];
    for layout in [
        PatternLayout::Linear {
            count: count.clone(),
            step: step.clone(),
            centered: false,
        },
        PatternLayout::Grid {
            cols: count,
            rows: Formula::number(2.),
            step_x: step,
            step_y: [0., 10., 0.].map(mm),
            centered: false,
            row_stagger: None,
        },
    ] {
        let pattern = PlannedPattern::new(
            layout,
            PatternOp::Cut(Operand::Prism {
                on: PlannedPlane::xy(),
                sketch: circle(6., 6., 2.),
                height: mm(3.),
            }),
        );
        let mut input = parts(plate(), Some(Work::Pattern(pattern)));
        input.parameters =
            Parameters::new(vec![(key("thickness"), mm(6.)), (key("pitch"), mm(10.))]).unwrap();
        let plan = model(input);
        for pitch in [10., 13.] {
            let built = plan
                .with_parameter(&key("pitch"), mm(pitch))
                .unwrap()
                .rebuild()
                .unwrap();
            for mode in [HistoryMode::Strict, HistoryMode::AllowFixed] {
                let file =
                    export_parametric(&built, &key("part"), Writer::Solidworks, mode).unwrap();
                assert_eq!(file.editability, Editability::EditableHistory);
                assert!(file.transfers.iter().any(|t| t.item == "tool"
                    && t.property == "pattern"
                    && t.origin == Origin::Authored
                    && t.outcome == Outcome::Translated));
                assert!(
                    !file
                        .transfers
                        .iter()
                        .any(|t| t.item == "tool" && t.outcome == Outcome::Unsupported)
                );
                let actual = readback(
                    &file,
                    Format::Sldprt,
                    &built.parts()[0].single_body().unwrap().solid,
                );
                for i in [0., 1., 2.] {
                    let x = 6. + pitch * i;
                    assert!(!actual.contains(feruscad_kernel::v3(x, 6., 1.)));
                    assert!(actual.contains(feruscad_kernel::v3(x, 6., 4.)));
                }
                let session =
                    Exchange::open(Inputs::new("part.sldprt", &file.bytes), Limits::default())
                        .unwrap();
                let history = &session.inspect().solidworks_history[0];
                assert!(history.features.iter().any(|f| f.name == "LPattern1"));
                assert!(
                    history
                        .equations
                        .iter()
                        .any(|e| e.contains("D3@LPattern1") && e.contains("pitch"))
                );
            }
        }
    }
}

#[test]
fn draft() {
    exercise(
        plate(),
        Some(Work::Advanced(PlannedAdvancedOp::Draft {
            faces: vec![FaceName::feature("stock").side(0, 4)],
            angle: Formula::degrees(3.),
            neutral: PlannedPlane::xy(),
        })),
        &["draft"],
    );
}

#[test]
fn multiple_losses_survive_the_first_refusal() {
    let mut input = parts(
        pad(ellipse()),
        Some(Work::Move(PlannedTransform::ShapeOp(Box::new(
            PlannedShapeOp::Resize {
                scale: [1.5, 1., 1.].map(Formula::number),
                about: None,
            },
        )))),
    );
    input.parts[0]
        .single_body_mut()
        .unwrap()
        .then
        .push(PlannedFeature {
            name: key("reflect"),
            origin: StepOrigin::Authored,
            work: Work::Move(PlannedTransform::ShapeOp(Box::new(PlannedShapeOp::Mirror(
                PlannedPlane::xy(),
            )))),
        });
    let built = model(input).rebuild().unwrap();
    for &(writer, format) in WRITERS {
        let Err(ParametricExportError::StrictHistoryRefused { reasons, .. }) =
            export_parametric(&built, &key("part"), writer, HistoryMode::Strict)
        else {
            panic!("expected refusal from {writer:?}");
        };
        let file = export_fixed(&built, (writer, format));
        for transfers in [&reasons, &file.transfers] {
            for (item, reason) in [
                ("stock", "ellipse"),
                ("tool", "resize"),
                ("reflect", "mirror"),
            ] {
                loss(transfers, reason);
                assert!(
                    transfers
                        .iter()
                        .any(|t| t.item == item && t.reason == reason)
                );
            }
        }
        assert_eq!(file.editability, Editability::CheckedFixedSolid);
        readback(
            &file,
            format,
            &built.parts()[0].single_body().unwrap().solid,
        );
    }
}

#[test]
fn sweep_between_sections() {
    exercise(
        FirstWork::Advanced(PlannedAdvancedShape::SweepBetween {
            stops: vec![
                (Formula::number(0.), circle(0., 0., 3.)),
                (Formula::number(1.), ellipse()),
            ],
            path: PlannedPath3D::Polyline(vec![[0.; 3].map(mm), [mm(0.), mm(0.), height()]]),
            straight: true,
            up: None,
        }),
        None,
        &["sweep_between", "ellipse"],
    );
}
