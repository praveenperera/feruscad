//! Edit the shared definition and inspect the solid reconstructed from each saved part

#[cfg(feature = "inventor")]
mod inventor {

    use feruscad_exchange::{
        InventorEditability, InventorExport, InventorExportError, Origin, Outcome, export_inventor,
    };
    use feruscad_files::parametric::{
        Check, Depth, EdgeName, FirstFeature, FirstWork, Formula, HistoryMode, Key, Limit,
        ModelParts, Parameters, ParametricModel, PlannedFeature, PlannedLoop, PlannedPart,
        PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule, PlannedSketch, Purpose,
        Rebuilt, Status, Support, Work,
    };
    use feruscad_kernel::{FaceName, PlaneName, Surface, v2, v3};
    use std::f64::consts::PI;

    fn key(name: &str) -> Key {
        name.parse().unwrap()
    }
    fn size(name: &str) -> Formula {
        Formula::parameter(key(name))
    }
    fn sketch(points: Vec<(&str, Formula, Formula)>, outline: PlannedLoop) -> PlannedSketch {
        let places = points
            .iter()
            .map(|(name, _, _)| PlannedPoint {
                name: key(name),
                near: v2(0., 0.),
            })
            .collect();
        let rules = points
            .into_iter()
            .map(|(name, x, y)| PlannedRule::Coordinates {
                point: key(name),
                x,
                y,
            })
            .collect();
        PlannedSketch::new(places, rules, outline, vec![]).unwrap()
    }
    fn rectangle(x: Formula, y: Formula, w: Formula, h: Formula) -> PlannedSketch {
        let r = x.clone() + w;
        let t = y.clone() + h;
        sketch(
            vec![
                ("a", x.clone(), y.clone()),
                ("b", r.clone(), y),
                ("c", r, t.clone()),
                ("d", x, t),
            ],
            PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).into()),
        )
    }
    fn hole(x: Formula, r: f64) -> PlannedSketch {
        sketch(
            vec![("center", x, Formula::mm(20.))],
            PlannedLoop::Circle {
                center: key("center"),
                radius: Formula::mm(r),
            },
        )
    }
    fn feature(name: &str, work: Work) -> PlannedFeature {
        PlannedFeature {
            name: key(name),
            work,
            origin: Default::default(),
        }
    }
    fn plate() -> ModelParts {
        let base = FaceName::feature("stock");
        let pocket = |sketch, depth| Work::Pocket {
            on: Support::Face(base.end()),
            sketch,
            depth,
        };
        let parameters = Parameters::new(vec![
            (key("width"), Formula::mm(60.)),
            (key("half"), size("width") / Formula::number(2.)),
            (key("depth"), Formula::mm(40.)),
            (key("thick"), Formula::mm(10.)),
            (key("fillet"), Formula::mm(3.)),
        ])
        .unwrap();
        let part = PlannedPart::single(
            key("plate"),
            FirstFeature {
                name: key("stock"),
                work: FirstWork::Pad {
                    on: PlannedPlane::canonical(PlaneName::Xy),
                    sketch: rectangle(
                        Formula::mm(0.),
                        Formula::mm(0.),
                        size("width"),
                        size("depth"),
                    ),
                    height: size("thick"),
                    origin: Default::default(),
                },
            },
            vec![
                feature(
                    "corner",
                    Work::Round {
                        edges: vec![EdgeName([base.side(1, 4), base.side(2, 4)])],
                        radius: size("fillet"),
                    },
                ),
                feature("bore", pocket(hole(size("half"), 3.), Depth::Through)),
                feature(
                    "blind",
                    pocket(hole(Formula::mm(12.), 2.), Depth::Blind(Formula::mm(4.))),
                ),
            ],
        );
        ModelParts {
            parameters,
            parts: vec![part],
            requirements: vec![PlannedRequirement {
                name: key("clearance"),
                purpose: Purpose::Functional,
                reason: "corner clearance".into(),
                check: Check::Formula {
                    left: size("fillet"),
                    limit: Limit::AtMost,
                    right: Formula::mm(3.5),
                },
            }],
            ..Default::default()
        }
    }
    fn model(parts: ModelParts) -> ParametricModel {
        ParametricModel::new(key("sample"), parts).unwrap()
    }
    fn near(actual: f64, wanted: f64) {
        assert!((actual - wanted).abs() < 1e-6, "{actual} vs {wanted}");
    }

    fn sample(name: &str, out: &InventorExport) {
        if let Some(dir) = std::env::var_os("FERUSCAD_IPT_SAMPLES") {
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}.ipt")),
                &out.bytes,
            )
            .unwrap();
        }
    }

    fn refuses_moving_plane(rebuilt: &Rebuilt, name: &str) {
        let strict = export_inventor(rebuilt, &key("plate"), HistoryMode::Strict);
        let Err(InventorExportError::StrictHistoryRefused { reasons, .. }) = strict else {
            panic!("expected strict refusal")
        };
        assert!(
            reasons.iter().any(|t| t.item == name
                && t.origin == Origin::Inferred
                && t.outcome == Outcome::Approximated
                && t.reason == "moving_plane_required"
                && t.consequence.as_ref().unwrap().contains("overlapping cuts")),
            "{reasons:?}"
        );
    }

    fn on_fixed_stock(rebuilt: &Rebuilt, name: &str) -> InventorExport {
        refuses_moving_plane(rebuilt, name);
        let out = export_inventor(rebuilt, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(
            out.editability,
            InventorEditability::CheckedIntermediateSolid,
            "{:?}",
            out.transfers
        );
        assert!(!out.lengths_mm.contains_key("stock_height"));
        assert!(!out.lengths_mm.contains_key("blind_floor_height"));
        let supports: Vec<_> = out
            .transfers
            .iter()
            .filter(|t| t.item == name && t.property == "support")
            .map(|t| (t.outcome, t.reason))
            .collect();
        assert_eq!(supports, [(Outcome::Translated, "unique_replay")]);
        out
    }

    #[test]
    fn bounded_top_cut_keeps_its_depth_as_the_stock_moves() {
        let mut parts = plate();
        parts.requirements.push(PlannedRequirement {
            name: key("upper"),
            purpose: Purpose::Functional,
            reason: "maximum thickness".into(),
            check: Check::Formula {
                left: size("thick"),
                limit: Limit::LessOrEqual,
                right: Formula::mm(20.),
            },
        });
        let mut design = model(parts);
        for thickness in [10., 6., 20., 10.] {
            design = design
                .with_parameter(&key("thick"), Formula::mm(thickness))
                .unwrap();
            let rebuilt = design.rebuild().unwrap();
            let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
            assert_eq!(out.editability, InventorEditability::EditableHistory);
            near(out.lengths_mm["blind_depth"], 4.);
            near(out.lengths_mm["blind_travel"], 20. - thickness + 4.);
            near(out.lengths_mm["thick"], thickness);
            assert!(
                out.transfers
                    .iter()
                    .any(|t| t.item == "blind" && t.reason == "bounded_top_cut")
            );
            assert!(out.solid.topology().unwrap().faces().iter().any(|f| {
                matches!(f.surface(), Surface::Flat { through, outward }
                    if outward.vector().z > 0.99 && (through.z - (thickness - 4.)).abs() < 1e-6)
            }));
        }
        let exceeded = design
            .with_parameter(&key("thick"), Formula::mm(21.))
            .unwrap()
            .rebuild()
            .unwrap();
        refuses_moving_plane(&exceeded, "blind");
    }

    #[test]
    fn rebuild_plate() {
        let mut design = model(plate());
        for (name, value, width, height, radius) in [
            ("baseline", 0., 60., 10., 3.),
            ("width", 72., 72., 10., 3.),
            ("thick", 14., 72., 14., 3.),
            ("fillet", 4., 72., 14., 4.),
        ] {
            if name != "baseline" {
                design = design
                    .with_parameter(&key(name), Formula::mm(value))
                    .unwrap();
                assert!(matches!(
                    design.status(&key("clearance")).unwrap(),
                    Status::Invalidated { .. }
                ));
            }
            let rebuilt = design.rebuild().unwrap();
            design = rebuilt.model().clone();
            let check = design.status(&key("clearance")).unwrap();
            assert!(if radius > 3.5 {
                matches!(check, Status::Failed { .. })
            } else {
                *check == Status::Measured
            });
            let out = on_fixed_stock(&rebuilt, "blind");
            for (param, value) in [
                ("width", width),
                ("half", width / 2.),
                ("bore_center_x", width / 2.),
                ("bore_diameter", 6.),
                ("blind_depth", 4.),
            ] {
                near(out.lengths_mm[param], value);
            }
            assert!(
                out.transfers
                    .iter()
                    .any(|t| t.item == "bore" && t.reason == "through_all")
            );
            assert!(
                out.transfers
                    .iter()
                    .any(|t| t.item == "blind" && t.reason == "blind_cut")
            );
            assert_eq!(
                out.native_validation,
                "0 native Autodesk Inventor runs — unverified in Inventor"
            );
            assert!(
                out.transfers
                    .iter()
                    .any(|t| t.item == "clearance"
                        && t.consequence.as_deref() == Some(check.as_str()))
            );
            sample(name, &out);
            let bounds = out.solid.bounds();
            near(bounds.low.distance_to(v3(0., 0., 0.)), 0.);
            near(bounds.high.distance_to(v3(width, 40., height)), 0.);
            let topology = out.solid.topology().unwrap();
            let mut cylinders = vec![];
            for face in topology.faces().iter() {
                if let Surface::Cylinder {
                    axis,
                    radius,
                    hollow,
                } = face.surface()
                {
                    let b = face.bounds();
                    cylinders.push((
                        axis.through.x,
                        axis.through.y,
                        radius,
                        hollow,
                        b.low.z,
                        b.high.z,
                    ));
                }
            }
            assert_eq!(cylinders.len(), 3);
            cylinders.sort_by(|a, b| a.0.total_cmp(&b.0));
            for ((x, y, r, inside, low, high), (cx, cy, want, hollow, floor)) in
                cylinders.into_iter().zip([
                    (12., 20., 2., true, height - 4.),
                    (width / 2., 20., 3., true, 0.),
                    (width - radius, 40. - radius, radius, false, 0.),
                ])
            {
                near(x, cx);
                near(y, cy);
                near(r, want);
                assert_eq!(inside, hollow);
                near(low, floor);
                near(high, height);
            }
            let exact =
                (width * 40. - (1. - PI / 4.) * radius * radius - PI * 9.) * height - PI * 16.;
            assert!(
                (out.solid.volume() - exact).abs() < 0.3,
                "{} vs {exact}",
                out.solid.volume()
            );
        }
    }

    #[test]
    fn chamfer_and_rectangular_pocket() {
        let mut parts = plate();
        let stock = FaceName::feature("stock");
        parts.parts[0].single_body_mut().unwrap().then = vec![
            feature(
                "bevel",
                Work::Chamfer {
                    edges: vec![EdgeName([stock.side(1, 4), stock.side(2, 4)])],
                    size: Formula::mm(2.),
                },
            ),
            feature(
                "recess",
                Work::Pocket {
                    on: Support::Plane(PlannedPlane::canonical(PlaneName::Xy)),
                    sketch: rectangle(
                        Formula::mm(4.),
                        Formula::mm(5.),
                        Formula::mm(8.),
                        Formula::mm(9.),
                    ),
                    depth: Depth::AlongNormal(Formula::mm(3.)),
                },
            ),
        ];
        let rebuilt = model(parts).rebuild().unwrap();
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, InventorEditability::EditableHistory);
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == "bevel" && t.reason == "named_chamfer")
        );
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == "recess" && t.reason == "blind_cut")
        );
        near(out.solid.volume(), 24000. - 20. - 216.);
    }

    #[test]
    fn fixed_base_and_unique_later_cut() {
        let mut parts = plate();
        let part = parts.parts[0].single_body_mut().unwrap();
        part.first.work = FirstWork::Imported(
            feruscad_kernel::block(
                v3(60., 40., 10.),
                feruscad_kernel::BoxPosition::Corner(feruscad_kernel::ORIGIN),
            )
            .unwrap()
            .into(),
        );
        let through = part.then[1].clone();
        part.then.clear();
        let rebuilt = model(parts.clone()).rebuild().unwrap();
        let strict = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict);
        assert!(
            matches!(strict,Err(InventorExportError::StrictHistoryRefused{reasons,..}) if reasons.iter().any(|t|t.item=="stock" && t.outcome==Outcome::Unsupported))
        );
        let fixed = export_inventor(&rebuilt, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(fixed.editability, InventorEditability::CheckedFixedSolid);
        assert!(
            fixed
                .transfers
                .iter()
                .any(|t| t.item == "stock" && t.outcome == Outcome::Invalidated)
        );
        near(fixed.solid.volume(), 24000.);
        parts.parts[0].single_body_mut().unwrap().then.push(through);
        let rebuilt = model(parts).rebuild().unwrap();
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(
            out.editability,
            InventorEditability::CheckedIntermediateSolid
        );
        assert!(out.transfers.iter().any(|t| t.item == "bore"
            && t.origin == Origin::Inferred
            && t.reason == "unique_replay"));
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == "stock" && t.outcome == Outcome::Invalidated)
        );
        assert!((out.solid.volume() - (24000. - 90. * PI)).abs() < 0.1);
    }

    #[test]
    fn no_faceting_a_sphere() {
        let mut parts = plate();
        let body = parts.parts[0].single_body_mut().unwrap();
        body.first.work = FirstWork::Imported(
            feruscad_kernel::sphere(8., Default::default())
                .unwrap()
                .into(),
        );
        body.then.clear();
        let rebuilt = model(parts).rebuild().unwrap();
        let saved = export_inventor(&rebuilt, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(saved.editability, InventorEditability::CheckedFixedSolid);
        let topology = saved.solid.topology().unwrap();
        assert_eq!(topology.faces().len(), 1);
        assert!(matches!(topology.faces().iter().next().unwrap().surface(),
            feruscad_kernel::Surface::Sphere { radius, .. } if (radius - 8.).abs() < 1e-8));
    }

    #[test]
    fn joined_boss_tracks_the_stock_top() {
        let mut parts = plate();
        parts.parts[0].single_body_mut().unwrap().then = vec![feature(
            "boss",
            Work::Pad {
                on: Support::Face(FaceName::feature("stock").end()),
                sketch: rectangle(
                    Formula::mm(4.),
                    Formula::mm(5.),
                    Formula::mm(8.),
                    Formula::mm(9.),
                ),
                height: Formula::mm(3.),
            },
        )];
        let rebuilt = model(parts)
            .with_parameter(&key("thick"), Formula::mm(14.))
            .unwrap()
            .rebuild()
            .unwrap();
        let out = on_fixed_stock(&rebuilt, "boss");
        near(out.lengths_mm["boss_height"], 3.);
        sample("boss", &out);
        near(out.solid.bounds().high.z, 17.);
        near(out.solid.volume(), 60. * 40. * 14. + 8. * 9. * 3.);
    }

    #[test]
    fn unsupported_expression_cannot_become_a_constant() {
        let mut parts = plate();
        parts.parts[0].single_body_mut().unwrap().then.truncate(1);
        let rebuilt = model(parts)
            .with_parameter(&key("fillet"), Formula::mm(-3.).abs())
            .unwrap()
            .rebuild()
            .unwrap();
        let strict = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict);
        assert!(
            matches!(strict,Err(InventorExportError::StrictHistoryRefused{reasons,..}) if reasons.iter().any(|t|t.item=="fillet" && t.property=="parameter"))
        );
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(out.editability, InventorEditability::CheckedFixedSolid);
        assert!(out.lengths_mm.is_empty());
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == "fillet" && t.outcome == Outcome::Invalidated)
        );
    }

    #[test]
    fn broken_drivers_stop_at_the_fixed_prefix() {
        let rebuilt = model(plate())
            .with_parameter(&key("fillet"), Formula::mm(-3.).abs())
            .unwrap()
            .rebuild()
            .unwrap();
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(
            out.editability,
            InventorEditability::CheckedIntermediateSolid
        );
        for (step, driver) in [("stock", "width"), ("corner", "fillet")] {
            assert!(out.transfers.iter().any(|t| t.item == step
                && t.property == "dependency"
                && t.outcome == Outcome::Invalidated
                && t.consequence.as_deref() == Some(driver)));
        }
        near(out.lengths_mm["bore_center_x"], 30.);
        near(out.lengths_mm["blind_depth"], 4.);
        assert!(out.transfers.iter().any(|t| t.item == "blind"
            && t.origin == Origin::Inferred
            && t.reason == "unique_replay"));
        assert!((out.solid.volume() - 23647.677013353066).abs() < 0.3);
    }

    fn hole_grid(n: u32) {
        let mut parts = plate();
        let body = parts.parts[0].single_body_mut().unwrap();
        body.first.work = FirstWork::Pad {
            on: PlannedPlane::canonical(PlaneName::Xy),
            sketch: box_sketch(0., 0., 100., 100.),
            height: Formula::mm(10.),
            origin: Default::default(),
        };
        body.then = (0..n)
            .map(|i| {
                let x = Formula::mm(4. + 4. * f64::from(i % 20));
                let y = Formula::mm(4. + 4. * f64::from(i / 20));
                feature(
                    &format!("h{i}"),
                    Work::Pocket {
                        on: Support::Face(FaceName::feature("stock").end()),
                        sketch: sketch(
                            vec![("center", x, y)],
                            PlannedLoop::Circle {
                                center: key("center"),
                                radius: Formula::mm(1.),
                            },
                        ),
                        depth: Depth::Through,
                    },
                )
            })
            .collect();
        let rebuilt = model(parts).rebuild().unwrap();
        let start = std::time::Instant::now();
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
        let elapsed = start.elapsed();
        eprintln!("{n} editable holes took {elapsed:?}");
        assert_eq!(out.editability, InventorEditability::EditableHistory);
        assert_eq!(
            out.transfers
                .iter()
                .filter(|t| t.reason == "through_all")
                .count(),
            n as usize
        );
        assert!(
            (out.solid.volume() - (100000. - 10. * PI * f64::from(n))).abs() < 0.005 * f64::from(n)
        );
        sample(&format!("grid_{n}"), &out);
    }

    #[test]
    fn editable_hole_grid() {
        hole_grid(50);
    }

    #[test]
    #[ignore = "additional sizes for timing full history"]
    fn editable_hole_grid_scaling() {
        hole_grid(25);
        hole_grid(100);
    }

    #[test]
    fn late_top_round() {
        let mut parts = plate();
        let stock = FaceName::feature("stock");
        let steps = &mut parts.parts[0].single_body_mut().unwrap().then;
        steps.clear();
        for i in 0..24 {
            steps.push(feature(
                &format!("hole_{i}"),
                Work::Pocket {
                    on: Support::Face(stock.end()),
                    sketch: hole(Formula::mm(4. + 2. * f64::from(i)), 0.75),
                    depth: Depth::Through,
                },
            ));
        }
        steps.push(feature(
            "rim",
            Work::Round {
                edges: vec![EdgeName([stock.end(), stock.side(1, 4)])],
                radius: Formula::mm(1.),
            },
        ));
        let rebuilt = model(parts).rebuild().unwrap();
        let start = std::time::Instant::now();
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::AllowFixed).unwrap();
        let elapsed = start.elapsed();
        eprintln!("26-step export took {elapsed:?}");
        assert_eq!(out.editability, InventorEditability::CheckedFixedSolid);
        assert!((out.solid.volume() - (24000. - 135. * PI - 40. * (1. - PI / 4.))).abs() < 2.);
        assert!(elapsed.as_secs_f64() < 2.);
    }

    fn box_sketch(x: f64, y: f64, width: f64, height: f64) -> PlannedSketch {
        rectangle(
            Formula::mm(x),
            Formula::mm(y),
            Formula::mm(width),
            Formula::mm(height),
        )
    }

    fn stock(width: f64, parameters: Vec<(Key, Formula)>, then: Vec<PlannedFeature>) -> ModelParts {
        ModelParts {
            parameters: Parameters::new(parameters).unwrap(),
            parts: vec![PlannedPart::single(
                key("plate"),
                FirstFeature {
                    name: key("stock"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::canonical(PlaneName::Xy),
                        sketch: box_sketch(0., 0., width, 40.),
                        height: Formula::mm(10.),
                        origin: Default::default(),
                    },
                },
                then,
            )],
            ..Default::default()
        }
    }

    #[test]
    fn through_slot_cannot_cut_above_its_support_after_a_rib_edit() {
        let rib = Work::Pad {
            on: Support::Plane(PlannedPlane::canonical(PlaneName::Xy)),
            sketch: box_sketch(50., 5., 30., 30.),
            height: size("rib_h"),
        };
        let slot = Work::Pocket {
            on: Support::Face(FaceName::feature("stock").end()),
            sketch: box_sketch(40., 15., 30., 6.),
            depth: Depth::Through,
        };
        let design = model(stock(
            60.,
            vec![(key("rib_h"), Formula::mm(8.))],
            vec![feature("rib", rib), feature("slot", slot)],
        ));
        let rebuilt = design.rebuild().unwrap();
        let strict = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict);
        let Err(InventorExportError::StrictHistoryRefused { reasons, .. }) = strict else {
            panic!("expected refusal for a moving rib")
        };
        assert!(reasons.iter().any(|t| {
            t.item == "slot"
                && t.reason == "moving_plane_required"
                && t.consequence
                    .as_deref()
                    .unwrap()
                    .contains("above the support face")
        }));
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(
            out.editability,
            InventorEditability::CheckedIntermediateSolid
        );
        for name in ["stock", "rib"] {
            assert!(out.transfers.iter().any(|t| t.item == name
                && t.property == "feature"
                && t.reason == "fixed_construction"));
        }
        assert!(!out.lengths_mm.contains_key("rib_h"));
        assert!(!out.lengths_mm.contains_key("rib_height"));
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == "slot" && t.reason == "through_all")
        );
        assert!(
            !out.transfers
                .iter()
                .any(|t| t.outcome == Outcome::Approximated)
        );
        near(
            out.solid.volume(),
            24000. + 20. * 30. * 8. - 20. * 6. * 10. - 10. * 6. * 8.,
        );
        sample("rib_slot", &out);

        let raised = design
            .with_parameter(&key("rib_h"), Formula::mm(15.))
            .unwrap()
            .rebuild()
            .unwrap();
        near(
            raised.parts()[0].single_body().unwrap().solid.volume(),
            32700.,
        );
        assert!(matches!(
            export_inventor(&raised, &key("plate"), HistoryMode::Strict),
            Err(InventorExportError::StrictHistoryRefused { .. })
        ));
    }

    #[test]
    fn generated_height_respects_used_and_unused_source_names() {
        for used in [false, true] {
            let mut steps = vec![];
            if used {
                steps.push(feature(
                    "cut",
                    Work::Pocket {
                        on: Support::Plane(PlannedPlane::canonical(PlaneName::Xy)),
                        sketch: box_sketch(5., 5., 6., 6.),
                        depth: Depth::AlongNormal(size("stock_height") / Formula::number(2.)),
                    },
                ));
            }
            let rebuilt = model(stock(
                60.,
                vec![(key("stock_height"), Formula::mm(7.))],
                steps,
            ))
            .rebuild()
            .unwrap();
            let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
            near(out.lengths_mm["stock_height_2"], 10.);
            if used {
                near(out.lengths_mm["stock_height"], 7.);
                near(out.lengths_mm["cut_depth"], 3.5);
            } else {
                assert!(!out.lengths_mm.contains_key("stock_height"));
                assert!(
                    out.transfers
                        .iter()
                        .any(|t| t.item == "stock_height" && t.reason == "unused_parameter")
                );
            }
        }
    }

    #[test]
    fn unit_names_avoid_other_source_names_when_escaped() {
        let params = ["min", "yd", "T", "H", "S", "min_2"].map(|name| (key(name), Formula::mm(1.)));
        let cut = Work::Pocket {
            on: Support::Plane(PlannedPlane::canonical(PlaneName::Xy)),
            sketch: box_sketch(5., 5., 6., 6.),
            depth: Depth::AlongNormal(size("min") + size("yd") + size("T") + size("H") + size("S")),
        };
        let rebuilt = model(stock(60., params.into(), vec![feature("cut", cut)]))
            .rebuild()
            .unwrap();
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
        for name in ["min", "yd", "T", "H", "S", "min_2"] {
            assert!(!out.lengths_mm.contains_key(name));
        }
        for name in ["min_3", "yd_2", "T_2", "H_2", "S_2"] {
            near(out.lengths_mm[name], 1.);
        }
        near(out.lengths_mm["cut_depth"], 5.);
    }

    #[test]
    fn through_slot_freezes_editable_pad_when_fixed_base_rises_above_its_sketch() {
        // authored case: blind pocket fixes stock + 14 mm rib; boss starts at z=10
        let rib = Work::Pad {
            on: Support::Plane(PlannedPlane::canonical(PlaneName::Xy)),
            sketch: box_sketch(42., 5., 14., 30.),
            height: Formula::mm(14.),
        };
        let pocket = Work::Pocket {
            on: Support::Face(FaceName::feature("rib").end()),
            sketch: box_sketch(45., 24., 6., 8.),
            depth: Depth::Blind(Formula::mm(2.)),
        };
        let boss = Work::Pad {
            on: Support::Face(FaceName::feature("stock").end()),
            sketch: box_sketch(10., 10., 20., 20.),
            height: size("boss_h"),
        };
        let slot = Work::Pocket {
            on: Support::Face(FaceName::feature("boss").end()),
            sketch: box_sketch(15., 15., 35., 6.),
            depth: Depth::Through,
        };
        let authored = model(stock(
            60.,
            vec![(key("boss_h"), Formula::mm(6.))],
            vec![
                feature("rib", rib),
                feature("pocket", pocket),
                feature("boss", boss),
                feature("slot", slot.clone()),
            ],
        ))
        .rebuild()
        .unwrap();
        let out = export_inventor(&authored, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(
            out.editability,
            InventorEditability::CheckedIntermediateSolid
        );
        assert!(!out.lengths_mm.contains_key("boss_h"));
        assert!(!out.lengths_mm.contains_key("boss_height"));
        assert!(out.transfers.iter().any(|t| {
            t.item == "boss"
                && t.property == "feature"
                && t.reason == "fixed_construction"
                && t.consequence
                    .as_deref()
                    .is_some_and(|d| d.contains("slot") && d.contains("moving_plane_required"))
        }));
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == "slot" && t.reason == "through_all")
        );

        // imported base case: 10 mm imported block + editable rib from XY + through slot
        let imported_block = feruscad_kernel::block(
            v3(60., 40., 10.),
            feruscad_kernel::BoxPosition::Corner(feruscad_kernel::ORIGIN),
        )
        .unwrap();
        let imported_model = ParametricModel::new(
            key("imported_rib"),
            ModelParts {
                parameters: Parameters::new(vec![(key("rib_h"), Formula::mm(15.))]).unwrap(),
                parts: vec![PlannedPart::single(
                    key("plate"),
                    FirstFeature {
                        name: key("base"),
                        work: FirstWork::Imported(imported_block.into()),
                    },
                    vec![
                        feature(
                            "rib",
                            Work::Pad {
                                on: Support::Plane(PlannedPlane::canonical(PlaneName::Xy)),
                                sketch: box_sketch(40., 5., 15., 30.),
                                height: size("rib_h"),
                            },
                        ),
                        feature(
                            "slot",
                            Work::Pocket {
                                on: Support::Face(FaceName::feature("rib").end()),
                                sketch: box_sketch(10., 15., 40., 6.),
                                depth: Depth::Through,
                            },
                        ),
                    ],
                )],
                ..Default::default()
            },
        )
        .unwrap()
        .rebuild()
        .unwrap();
        let out = export_inventor(&imported_model, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(
            out.editability,
            InventorEditability::CheckedIntermediateSolid
        );
        assert!(!out.lengths_mm.contains_key("rib_h"));
        assert!(!out.lengths_mm.contains_key("rib_height"));
        assert!(out.transfers.iter().any(|t| {
            t.item == "rib"
                && t.property == "feature"
                && t.reason == "fixed_construction"
                && t.consequence
                    .as_deref()
                    .is_some_and(|d| d.contains("slot") && d.contains("moving_plane_required"))
        }));

        // positive control: flat 10 mm fixed stock + editable boss on z=10 + through hole
        let boss_with_hole = model(stock(
            60.,
            vec![(key("boss_h"), Formula::mm(6.))],
            vec![
                feature(
                    "boss",
                    Work::Pad {
                        on: Support::Face(FaceName::feature("stock").end()),
                        sketch: box_sketch(10., 10., 20., 20.),
                        height: size("boss_h"),
                    },
                ),
                feature(
                    "bore",
                    Work::Pocket {
                        on: Support::Face(FaceName::feature("boss").end()),
                        sketch: hole(Formula::mm(20.), 4.),
                        depth: Depth::Through,
                    },
                ),
            ],
        ))
        .rebuild()
        .unwrap();
        let out = export_inventor(&boss_with_hole, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(
            out.editability,
            InventorEditability::CheckedIntermediateSolid
        );
        near(out.lengths_mm["boss_h"], 6.);
        near(out.lengths_mm["boss_height"], 6.);
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == "bore" && t.reason == "through_all")
        );
        assert!(out.transfers.iter().any(|t| {
            t.item == "stock"
                && t.property == "feature"
                && t.reason == "fixed_construction"
                && t.consequence
                    .as_deref()
                    .is_some_and(|d| d.contains("boss") && d.contains("moving_plane_required"))
        }));
    }

    #[test]
    fn unused_implied_parameter_name_is_never_reused() {
        let unused: Vec<_> = (0..25)
            .map(|n| (key(&format!("d{n}")), Formula::mm(1.)))
            .collect();
        let slot = Work::Pocket {
            on: Support::Face(FaceName::feature("stock").end()),
            sketch: box_sketch(10., 10., 20., 8.),
            depth: Depth::Through,
        };
        let rebuilt = model(stock(60., unused, vec![feature("slot", slot)]))
            .rebuild()
            .unwrap();
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
        for n in 0..25 {
            let name = format!("d{n}");
            assert!(!out.lengths_mm.contains_key(&name), "collided with {name}");
            assert!(
                out.transfers
                    .iter()
                    .any(|t| t.item == name && t.reason == "unused_parameter")
            );
        }
    }

    #[test]
    fn document_identity_keeps_part_id_across_edits_and_updates_revision() {
        use std::io::{Cursor, Read};
        let export = |name, width, steps| {
            let rebuilt = ParametricModel::new(key(name), stock(width, vec![], steps))
                .unwrap()
                .rebuild()
                .unwrap();
            export_inventor(&rebuilt, &key("plate"), HistoryMode::AllowFixed)
                .unwrap()
                .bytes
        };
        let ids = |bytes: &[u8]| {
            let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
            let mut doc = [0; 16];
            file.open_stream("/RSeStorage/V1/RSeDb")
                .unwrap()
                .read_exact(&mut doc)
                .unwrap();
            let mut rev_stream = [0; 24];
            file.open_stream("/RSeStorage/RSeDbRevisionInfo")
                .unwrap()
                .read_exact(&mut rev_stream)
                .unwrap();
            let mut rev = [0; 16];
            rev.copy_from_slice(&rev_stream[8..24]);
            (doc, rev)
        };
        let first = export("one", 60., vec![]);
        assert_eq!(first, export("one", 60., vec![]));
        let (doc_one_60, rev_one_60) = ids(&first);
        let (doc_one_33, rev_one_33) = ids(&export("one", 33., vec![]));
        let (doc_two_60, rev_two_60) = ids(&export("two", 60., vec![]));
        assert_eq!(doc_one_60, doc_one_33);
        assert_ne!(rev_one_60, rev_one_33);
        assert_ne!(doc_one_60, doc_two_60);
        assert_ne!(rev_one_60, rev_two_60);

        // fixed-only fallback exports also isolate model identity
        let fixed_step = vec![feature(
            "slant",
            Work::Pad {
                on: Support::Face(FaceName::feature("stock").side(0, 4)),
                sketch: box_sketch(1., 1., 4., 4.),
                height: Formula::mm(2.),
            },
        )];
        let (fdoc_one, _) = ids(&export("one", 60., fixed_step.clone()));
        let (fdoc_two, _) = ids(&export("two", 60., fixed_step));
        assert_ne!(fdoc_one, fdoc_two);
    }

    fn boss(sketch: PlannedSketch) -> Work {
        Work::Pad {
            on: Support::Face(FaceName::feature("stock").end()),
            sketch,
            height: Formula::mm(3.),
        }
    }

    fn underside(sketch: PlannedSketch, depth: f64) -> Work {
        Work::Pocket {
            on: Support::Plane(PlannedPlane::canonical(PlaneName::Xy)),
            sketch,
            depth: Depth::AlongNormal(Formula::mm(depth)),
        }
    }

    #[test]
    fn size_edits_never_fill_the_bore() {
        for (name, widths) in [("boss", [50., 76.]), ("blind", [60., 28.])] {
            let mut parts = plate();
            let steps = &mut parts.parts[0].single_body_mut().unwrap().then;
            steps.remove(0);
            if name == "boss" {
                steps[1] = feature(name, boss(box_sketch(32., 15., 12., 10.)));
            }
            let mut design = model(parts);
            for width in widths {
                design = design
                    .with_parameter(&key("width"), Formula::mm(width))
                    .unwrap();
                let rebuilt = design.rebuild().unwrap();
                let reference = rebuilt.parts()[0].single_body().unwrap().solid.volume();
                if width == 28. {
                    assert!((reference - 10905.071).abs() < 0.01, "{reference}");
                    refuses_moving_plane(&rebuilt, name);
                    // the intersecting cylinder trims cannot cross the exact STEP bridge
                    assert!(
                        matches!(export_inventor(&rebuilt,&key("plate"),HistoryMode::AllowFixed),Err(InventorExportError::Solid(reason)) if reason.contains("cannot identify the selected exact STEP boundary"))
                    );
                    continue;
                }
                let out = on_fixed_stock(&rebuilt, name);
                near(out.lengths_mm["bore_center_x"], width / 2.);
                assert!((out.solid.volume() - reference).abs() < 1.);
                if name == "boss" {
                    near(out.lengths_mm["boss_height"], 3.);
                    assert!((reference - (width * 400. - 90. * PI + 360.)).abs() < 1.);
                } else {
                    near(out.lengths_mm["blind_depth"], 4.);
                }
                sample(&format!("{name}_{width}"), &out);
            }
        }
    }

    fn faces(out: &InventorExport, name: &str, reason: &str, count: usize) {
        assert!(
            out.transfers.iter().any(|t| t.item == name
                && t.reason == reason
                && t.consequence.as_deref() == Some(count.to_string().as_str())),
            "{:?}",
            out.transfers
        );
    }

    #[test]
    fn equal_depth_cuts_keep_both_makers() {
        for (label, count) in [("holes", 2), ("pockets", 5)] {
            let mut parts = plate();
            let profile = |x| {
                if count == 2 {
                    hole(Formula::mm(x), 2.)
                } else {
                    box_sketch(x, 10., 8., 9.)
                }
            };
            parts.parts[0].single_body_mut().unwrap().then = [("h1", 12.), ("h2", 40.)]
                .map(|(name, x)| feature(name, underside(profile(x), 4.)))
                .into();
            let rebuilt = model(parts.clone()).rebuild().unwrap();
            let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
            assert_eq!(out.editability, InventorEditability::EditableHistory);
            faces(&out, "h1", "verified_face_tags", count);
            faces(&out, "h2", "verified_face_tags", count);
            sample(label, &out);
            for step in &mut parts.parts[0].single_body_mut().unwrap().then {
                let Work::Pocket { on, depth, .. } = &mut step.work else {
                    unreachable!()
                };
                *on = Support::Face(FaceName::feature("stock").end());
                *depth = Depth::Blind(Formula::mm(4.));
            }
            let out = on_fixed_stock(&model(parts).rebuild().unwrap(), "h1");
            faces(&out, "h1", "verified_face_tags", count);
            faces(&out, "h2", "verified_face_tags", count);
            sample(&format!("top_{label}"), &out);
        }
    }

    #[test]
    fn adjacent_bosses_keep_separate_tags() {
        let mut parts = plate();
        parts.parts[0].single_body_mut().unwrap().then = [("left", 12.), ("right", 40.)]
            .map(|(name, x)| feature(name, boss(box_sketch(x, 10., 8., 9.))))
            .into();
        let out = on_fixed_stock(&model(parts).rebuild().unwrap(), "left");
        for name in ["left", "right"] {
            faces(&out, name, "verified_face_tags", 5);
        }
        near(out.solid.volume(), 24432.);
        sample("bosses", &out);
    }

    #[test]
    fn imported_pocket_keeps_its_base_faces() {
        let mut parts = plate();
        let pocket = |x| underside(box_sketch(x, 10., 8., 9.), 3.);
        parts.parts[0].single_body_mut().unwrap().then = vec![feature("old", pocket(12.))];
        let imported = model(parts.clone()).rebuild().unwrap().parts()[0]
            .single_body()
            .unwrap()
            .solid
            .clone();
        let body = parts.parts[0].single_body_mut().unwrap();
        body.first = FirstFeature {
            name: key("imported"),
            work: FirstWork::Imported(imported),
        };
        body.then = vec![feature("new", pocket(40.))];
        let rebuilt = model(parts).rebuild().unwrap();
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(
            out.editability,
            InventorEditability::CheckedIntermediateSolid,
            "{:?}",
            out.transfers
        );
        faces(&out, "imported", "fixed_base_faces", 11);
        faces(&out, "new", "verified_face_tags", 5);
        near(out.solid.volume(), 23568.);
        sample("imported", &out);
    }

    #[test]
    fn mirrored_pocket_corners() {
        let mut parts = plate();
        let cut = Work::Pocket {
            on: Support::Face(FaceName::feature("stock").start()),
            sketch: box_sketch(10., -24., 20., 12.),
            depth: Depth::Blind(Formula::mm(4.)),
        };
        let pocket = FaceName::feature("pocket");
        for i in 0..4 {
            let edges = vec![EdgeName([pocket.side(i, 4), pocket.side((i + 1) % 4, 4)])];
            for (kind, work) in [
                (
                    "round",
                    Work::Round {
                        edges: edges.clone(),
                        radius: Formula::mm(2.),
                    },
                ),
                (
                    "bevel",
                    Work::Chamfer {
                        edges,
                        size: Formula::mm(2.),
                    },
                ),
            ] {
                parts.parts[0].single_body_mut().unwrap().then =
                    vec![feature("pocket", cut.clone()), feature(kind, work)];
                let rebuilt = model(parts.clone()).rebuild().unwrap();
                let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
                assert_eq!(out.editability, InventorEditability::EditableHistory);
                faces(&out, kind, "verified_face_tags", 1);
                sample(&format!("{kind}_{i}"), &out);
            }
        }
    }

    #[test]
    fn only_live_equations_are_translated() {
        let mut parts = plate();
        parts.parts[0].single_body_mut().unwrap().then =
            vec![feature("cut", underside(hole(size("half"), 2.), 4.))];
        let mut lid = parts.parts[0].clone();
        lid.name = key("lid");
        let lid_body = lid.single_body_mut().unwrap();
        lid_body.name = key("lid");
        lid_body.then.clear();
        let FirstWork::Pad { height, .. } = &mut lid_body.first.work else {
            unreachable!()
        };
        *height = size("lid_area") / size("width");
        parts.parts.push(lid);
        let mut parameters = parts.parameters.formulas().to_vec();
        parameters.extend([
            (key("area"), size("width") * Formula::mm(40.)),
            (key("biggest"), size("width").max(size("thick"))),
            (key("ratio"), Formula::number(1.) / size("width")),
            (key("lid_area"), size("width") * size("thick")),
        ]);
        parts.parameters = Parameters::new(parameters).unwrap();
        let rebuilt = model(parts).rebuild().unwrap();
        for mode in [HistoryMode::Strict, HistoryMode::AllowFixed] {
            let out = export_inventor(&rebuilt, &key("plate"), mode).unwrap();
            assert_eq!(out.editability, InventorEditability::EditableHistory);
            for name in ["area", "biggest", "ratio", "lid_area", "fillet"] {
                assert!(!out.lengths_mm.contains_key(name));
                assert!(out.transfers.iter().any(|t| t.item == name
                    && t.outcome == Outcome::Unsupported
                    && t.reason == "unused_parameter"));
            }
            near(out.lengths_mm["cut_center_x"], 30.);
            near(out.lengths_mm["half"], 30.);
            sample("parameters", &out);
        }
        assert!(
            matches!(export_inventor(&rebuilt,&key("lid"),HistoryMode::Strict),Err(InventorExportError::StrictHistoryRefused{reasons,..}) if reasons.iter().any(|t|t.item=="lid_area" && t.reason=="unsupported_equation"))
        );
    }

    #[test]
    fn reports_free_height() {
        let mut parts = plate();
        let body = parts.parts[0].single_body_mut().unwrap();
        body.then.clear();
        let FirstWork::Pad { sketch, .. } = &mut body.first.work else {
            unreachable!()
        };
        *sketch = PlannedSketch::new(
            [
                ("a", 0., 0.),
                ("b", 60., 0.),
                ("c", 60., 40.),
                ("d", 0., 40.),
            ]
            .map(|(n, x, y)| PlannedPoint {
                name: key(n),
                near: v2(x, y),
            })
            .into(),
            vec![
                PlannedRule::At {
                    point: key("a"),
                    x: Formula::mm(0.),
                    y: Formula::mm(0.),
                },
                PlannedRule::Horizontal {
                    a: key("a"),
                    b: key("b"),
                },
                PlannedRule::Vertical {
                    a: key("b"),
                    b: key("c"),
                },
                PlannedRule::Horizontal {
                    a: key("c"),
                    b: key("d"),
                },
                PlannedRule::Vertical {
                    a: key("d"),
                    b: key("a"),
                },
                PlannedRule::Distance {
                    a: key("a"),
                    b: key("b"),
                    length: size("width"),
                },
            ],
            PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).into()),
            vec![],
        )
        .unwrap();
        let rebuilt = model(parts).rebuild().unwrap();
        assert_eq!(
            rebuilt.parts()[0].single_body().unwrap().sketches[0].freedom,
            1
        );
        let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
        assert!(out.transfers.iter().any(|t| t.item == "stock"
            && t.reason == "under_constrained"
            && t.consequence.as_deref() == Some("Free degrees of freedom: 1")));
        near(out.solid.volume(), 24000.);
        sample("free_height", &out);
    }

    #[test]
    fn zero_offset_face_pocket_keeps_editable_history() {
        let base = FaceName::feature("stock").end();
        for offset in [Formula::mm(0.0), size("width") - size("width")] {
            let mut parts = plate();
            parts.parts[0].single_body_mut().unwrap().then = vec![feature(
                "bore",
                Work::Pocket {
                    on: Support::face_with_offset(base.clone(), offset),
                    sketch: hole(size("half"), 3.0),
                    depth: Depth::Through,
                },
            )];
            let rebuilt = model(parts).rebuild().unwrap();
            let out = export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
            assert_eq!(out.editability, InventorEditability::EditableHistory);
        }

        let mut parts = plate();
        parts.parts[0].single_body_mut().unwrap().then = vec![feature(
            "bore",
            Work::Pocket {
                on: Support::face_with_offset(base, Formula::mm(2.0)),
                sketch: hole(size("half"), 3.0),
                depth: Depth::Through,
            },
        )];
        let rebuilt = model(parts).rebuild().unwrap();
        assert!(matches!(
            export_inventor(&rebuilt, &key("plate"), HistoryMode::Strict),
            Err(InventorExportError::StrictHistoryRefused { .. })
        ));
    }
}
