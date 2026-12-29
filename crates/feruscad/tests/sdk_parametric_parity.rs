//! Differential replay of placed designs and shared drivers across construction families.
use feruscad::{
    Area, AssemblyOrder, Brim, Check, Clearance, CornerJoin, Design, Dim, DimRow, Direction,
    Exceptions, FaceName, Formula, InsertStep, IntentKind, ItemId, Length, Loop, Move, Name,
    ParamScope, ParametricModel, Part, PartFit, Path, Plane, Point2, Point3, PointIn, Printer,
    Relief, Requirement, RestOptions, Solid, Status, Subject, Supports, ThreadOptions, Verdict,
    degrees, mm,
};
use feruscad_files::parametric::{Outcome, PlannedSupports};

const Z: Length = Length::ZERO;

fn edit(model: &ParametricModel, key: &str, value: f64) -> ParametricModel {
    model
        .with_parameter(&key.parse().unwrap(), Formula::mm(value))
        .unwrap()
}

fn assembly(height: f64, x: f64) -> Design {
    let mut scope = ParamScope::new();
    let h = scope
        .declare("height", mm(height), mm(3.)..=mm(5.))
        .unwrap();
    let x = scope.declare("offset", mm(x), Z..=mm(20.)).unwrap();
    let base = Part::new(
        "base",
        &Solid::block_dim(mm(10.), mm(10.), &h, Point3::ORIGIN).unwrap(),
    )
    .unwrap();
    let lid = Part::new(
        "lid",
        &Solid::block(mm(6.), mm(16.), mm(4.), Point3::ORIGIN).unwrap(),
    )
    .unwrap()
    .with_place(Move::turn(degrees(90.), Direction::Z).then((Z, Z, mm(4.03))))
    .unwrap()
    .with_print(Move::turn(degrees(90.), Direction::X))
    .unwrap()
    .with_supports(Supports::FromBed)
    .unwrap()
    .with_brim(Brim::Width(mm(2.)))
    .unwrap();
    let pin = Part::new(
        "pin",
        &Solid::block_dim(mm(2.), mm(2.), mm(3.), (&x, Z, Z)).unwrap(),
    )
    .unwrap()
    .with_place((Z, Z, mm(10.)))
    .unwrap();
    let gap = PartFit::clearance(&base, &lid, Clearance::new(mm(0.33)).unwrap())
        .unwrap()
        .pulled((Z, Z, mm(0.3)))
        .unwrap()
        .within(Clearance::new(mm(0.01)).unwrap())
        .unwrap();
    let rest = PartFit::rests_on_with(
        &lid,
        &base,
        RestOptions {
            down: -Direction::Z,
            within: mm(0.06),
        },
    )
    .unwrap();
    // The pin approaches from below. At x=8 it crosses the lid but clears the base.
    let order = AssemblyOrder::new(
        &[&base],
        vec![
            InsertStep::new(&lid, -Direction::Z, mm(12.)).unwrap(),
            InsertStep::new(&pin, Direction::Z, mm(16.)).unwrap(),
        ],
    )
    .unwrap();
    let room = Requirement::fits_in(&base, (mm(11.), mm(11.), mm(5.))).unwrap();
    Design::new(
        &Printer::unmeasured(),
        vec![base, lid, pin],
        vec![gap, rest],
        vec![room, order.into()],
    )
    .unwrap()
    .with_parameters(&scope)
    .unwrap()
}

#[track_caller]
fn same(actual: &feruscad_kernel::Solid, expected: &Solid) {
    assert!((actual.volume() - expected.volume().in_mm3()).abs() < 1e-5);
    let bounds = expected.bounds();
    assert!(actual.bounds().low.distance_to(bounds.low().into()) < 1e-6);
    assert!(actual.bounds().high.distance_to(bounds.high().into()) < 1e-6);
    assert!(actual.centroid().distance_to(expected.centroid().into()) < 1e-6);
}

#[test]
fn edits_invalidate_then_recheck_the_placed_assembly() {
    let model = assembly(4., 12.)
        .to_parametric()
        .unwrap()
        .into_complete()
        .unwrap();
    let checked = model.rebuild().unwrap();
    assert!(
        checked
            .model()
            .requirements()
            .all(|(_, s)| s == &Status::Measured)
    );
    for (h, x, contact, insert) in [
        (4., 12., true, true),
        (3.6, 12., false, true),
        (4., 8., true, false),
    ] {
        let changed = if h != 4. {
            edit(checked.model(), "height", h)
        } else {
            edit(checked.model(), "offset", x)
        };
        assert!(changed.requirements().all(|(_, s)| matches!(
            s,
            Status::Invalidated {
                held_before: true,
                ..
            }
        )));
        let rebuilt = changed.rebuild().unwrap();
        let fresh = assembly(h, x);
        assert_eq!(changed.occurrences().len(), 3);
        for part in fresh.parts() {
            let key = part.name().as_str().parse().unwrap();
            let actual = rebuilt.part(&key).unwrap();
            let solid = &actual.single_body().unwrap().solid;
            let bodies = part.bodies();
            let expected = bodies[0].solid();
            same(solid, expected);
            let place = rebuilt.place(&key).unwrap();
            assert_eq!(
                place,
                changed
                    .occurrences()
                    .iter()
                    .find(|o| o.name == key)
                    .unwrap()
                    .place
            );
            for axis in [Direction::X, Direction::Y, Direction::Z] {
                let p = axis * mm(10.);
                let mapped = part
                    .to_assembly_frame()
                    .apply_point(PointIn::new(p))
                    .point();
                assert!(place.map().point(p.into()).distance_to(mapped.into()) < 1e-8);
            }
            if key.as_str() == "lid" {
                same(
                    &solid.moved(actual.print.unwrap().map()).unwrap(),
                    &expected
                        .moved(Move::turn(degrees(90.), Direction::X))
                        .unwrap(),
                );
                let settings = changed
                    .parts()
                    .iter()
                    .find(|p| p.name == key)
                    .unwrap()
                    .print_settings
                    .as_ref()
                    .unwrap();
                assert_eq!(settings.supports, Some(PlannedSupports::FromBed));
                assert_eq!(
                    changed
                        .parameters()
                        .value_of(settings.brim.as_ref().unwrap())
                        .unwrap()
                        .value,
                    2.
                );
            }
        }
        let answers = match fresh.verify(&Exceptions::none()) {
            Ok(v) => v.report().answers.clone(),
            Err(e) => e.report.answers,
        };
        let mut seen = [false; 3];
        for (req, status) in rebuilt.model().requirements() {
            let (index, subject, pass) = match &req.check {
                Check::Clearance {
                    pulled: Some(_), ..
                } => (0, Subject::Clearance, contact),
                Check::RestsOn { .. } => (1, Subject::RestsOn, contact),
                Check::AssemblyOrder { steps, .. } => {
                    assert_eq!(
                        steps.iter().map(|s| s.part.as_str()).collect::<Vec<_>>(),
                        ["lid", "pin"]
                    );
                    (2, Subject::AssemblyOrder, insert)
                }
                Check::Measured { .. } | Check::Formula { .. } => {
                    assert_eq!(status, &Status::Measured);
                    continue;
                }
                other => panic!("{other:?}"),
            };
            seen[index] = true;
            let answer = answers.iter().find(|a| a.subject == subject).unwrap();
            assert!(
                matches!(
                    (pass, answer.verdict, status),
                    (true, Verdict::Holds(_), Status::Measured)
                        | (false, Verdict::Fails(_), Status::Failed { .. })
                ),
                "{answer:?} vs {status:?}"
            );
        }
        assert_eq!(seen, [true; 3]);
    }
}

#[test]
fn unsupported_print_options_are_individual_transfers() {
    let solid = Solid::block(mm(10.), mm(8.), mm(4.), Point3::ORIGIN)
        .unwrap()
        .named("stock")
        .unwrap();
    let part = Part::new("sample", &solid)
        .unwrap()
        .with_bed(&FaceName::feature("stock").end())
        .unwrap()
        .with_least_contact(Area::mm2(12.))
        .unwrap()
        .with_most_overhang(Area::mm2(5.))
        .unwrap()
        .with_most_reach(mm(4.))
        .unwrap()
        .with_most_mid_air(2)
        .unwrap()
        .with_least_width(mm(0.5))
        .unwrap()
        .with_pieces(2)
        .unwrap()
        .with_relief(Relief::By(mm(0.1)))
        .unwrap()
        .with_brim(Brim::Off)
        .unwrap()
        .with_supports(Supports::Everywhere)
        .unwrap();
    for (part, berth) in [
        (part.with_plate(2).unwrap(), "plate"),
        (part.with_spot(2, (mm(12.), mm(13.))).unwrap(), "spot"),
    ] {
        let partial = Design::new(&Printer::unmeasured(), vec![part], vec![], vec![])
            .unwrap()
            .to_parametric()
            .unwrap()
            .into_complete()
            .unwrap_err();
        let losses = partial.omissions();
        assert_eq!(losses.len(), 7, "{losses:?}");
        for option in [
            "bed",
            berth,
            "least_contact",
            "most_overhang",
            "most_reach",
            "most_mid_air",
            "least_width",
        ] {
            assert!(
                losses.iter().any(|t| matches!(t.of, ItemId::Body(_))
                    && t.what == IntentKind::Requirements
                    && t.outcome == Outcome::Unsupported
                    && t.why.contains(&format!("`{option}`"))),
                "{losses:?}"
            );
        }
        let model = partial.into_partial_model();
        let settings = model.parts()[0].print_settings.as_ref().unwrap();
        assert_eq!(settings.supports, Some(PlannedSupports::Everywhere));
        for (formula, value) in [
            (&settings.pieces, 2.),
            (&settings.brim, 0.),
            (&settings.first_layer_relief, 0.1),
        ] {
            assert_eq!(
                model
                    .parameters()
                    .value_of(formula.as_ref().unwrap())
                    .unwrap()
                    .value,
                value
            );
        }
    }
}

fn replay(make: impl Fn(Dim<Length>) -> feruscad::Result<Solid>) {
    let mut scope = ParamScope::new();
    let size = scope.declare("size", mm(4.), mm(2.)..=mm(8.)).unwrap();
    let original = make(size.dim()).unwrap();
    let model = original
        .to_parametric_in(&Name::new("sample").unwrap(), &scope)
        .unwrap()
        .into_complete()
        .unwrap();
    for value in [4., 6.] {
        let rebuilt = edit(&model, "size", value).rebuild().unwrap();
        same(
            &rebuilt.parts()[0].single_body().unwrap().solid,
            &make(mm(value).into()).unwrap(),
        );
    }
}

#[test]
fn oblique_rods_follow_both_endpoints_and_reject_zero_length() {
    replay(|d| {
        Solid::cylinder_along_dim(&d / 4., (&d, Z, mm(1.)), (mm(4.), &d, mm(9.)))?
            .moved_dim((Z, -&d, Z))
    });
    replay(|d| Solid::cylinder_along_dim(&d, Point3::ORIGIN, (mm(3.), mm(5.), mm(7.))));
    let mut scope = ParamScope::new();
    let x = scope.declare("end", mm(4.), Z..=mm(7.)).unwrap();
    let rod = Solid::cylinder_along_dim(mm(1.), Point3::ORIGIN, (&x, Z, Z)).unwrap();
    let model = rod
        .to_parametric_in(&Name::new("rod").unwrap(), &scope)
        .unwrap()
        .into_complete()
        .unwrap();
    assert!(model.with_parameter(x.key(), Formula::mm(0.)).is_err());
    let mut other = ParamScope::new();
    let r = other.declare("radius", mm(1.), Z..=mm(2.)).unwrap();
    assert!(Solid::cylinder_along_dim(&r, Point3::ORIGIN, (&x, Z, Z)).is_err());
}

#[test]
fn planar_operations_on_a_rotated_translated_datum() {
    let plane = Plane::ground()
        .moved(
            Move::turn(degrees(31.), Direction::X)
                .then(Move::turn(degrees(23.), Direction::Z))
                .then((mm(9.), mm(5.), mm(2.))),
        )
        .unwrap();
    // A translated solved sketch carries its shift on the plane itself. Both
    // local axes contribute to each world coordinate of the new origin.
    replay(|d| {
        let mut sketch = feruscad::Sketch::new();
        let pins = [(0., 0.), (8., 0.), (3., 5.)].map(|(x, y)| sketch.pin((mm(x), mm(y))));
        sketch.require_dim(feruscad::DimSketchRule::Horizontal(pins[0], pins[1]));
        sketch
            .solve()?
            .polygon(&pins)?
            .moved_dim((&d, &d * 2.))?
            .drawing()
            .extrude_on_dim(plane, &d)
    });
    for join in [CornerJoin::Round, CornerJoin::Bevel, CornerJoin::Miter] {
        replay(|d| {
            let arc = Path::start(Point2::ORIGIN)?
                .line_dim((&d, Z))?
                .arc_dim((&d + mm(2.), mm(2.)), (&d, mm(4.)))?
                .line((Z, mm(4.)))?
                .close()?
                .drawing();
            let slot = Loop::slot_dim((Z, mm(2.)), (&d, mm(2.)), mm(2.))?.drawing();
            let border = Loop::rectangle(mm(20.), mm(7.))?.drawing();
            let hole = Loop::regular_dim(6., &d / 4.)?
                .drawing()
                .moved_dim((&d / 2., mm(2.)))?;
            arc.join(&slot)?
                .common(&border)?
                .cut(&hole)?
                .offset_dim(&d / 40., join)?
                .extrude_on_dim(plane, &d)?
                .moved_dim((&d, Z, Z))
        });
    }
}

#[test]
fn multi_tool_booleans_and_patterns_share_one_driver() {
    replay(|d| {
        let stock = Solid::block_dim(&d * 6., mm(12.), mm(3.), Point3::ORIGIN)?;
        let boss = |x| Solid::cylinder_dim(&d / 3., mm(4.), (x, Z, Z));
        let blank = Solid::join_all(&[stock, boss(-&d)?, boss(d.clone())?])?;
        let bores =
            Solid::cylinder_dim(&d / 8., mm(10.), (-&d, Z, mm(-3.)))?.in_row_dim(DimRow {
                along: Direction::X,
                count: 3.0.into(),
                spacing: d.clone(),
            })?;
        let notch = Solid::sphere_dim(&d / 2., (Z, mm(6.), Z))?;
        blank.cut_all(&[bores, notch])
    });
}

#[test]
fn walls_and_transforms_keep_their_dimensions() {
    let stock = Solid::block(mm(20.), mm(16.), mm(12.), Point3::ORIGIN)
        .unwrap()
        .named("box")
        .unwrap();
    replay(|d| stock.shell_named(&[FaceName::feature("box").end()], &d / 4.));
    replay(|d| stock.hollow_dim(&d / 4.));
    replay(|d| {
        stock
            .offset_dim(&d / 4.)?
            .mirrored_dim(Direction::X, &d)?
            .scaled_dim(1.5, 1., 0.75, Some((Z, &d, Z).into()))
    });
}

#[test]
fn mechanical_dimensions_follow_scope_edits() {
    let mut scope = ParamScope::new();
    let d = scope.declare("length", mm(10.), mm(8.)..=mm(14.)).unwrap();
    let teeth = scope.declare_count("teeth", 24, 20..=32).unwrap();
    let options = ThreadOptions::default();
    let symbolic = [
        Solid::threaded_rod_dim(mm(12.), mm(2.), &d, mm(0.2), &options).unwrap(),
        Solid::thread_cutter_dim(mm(12.), mm(2.), &d, mm(0.2), &options).unwrap(),
        Solid::gear_dim(&teeth, &d / 10., mm(3.), None).unwrap(),
        Solid::gear_dim(&teeth, &d / 10., mm(3.), Some(&d / 3.)).unwrap(),
        Solid::compression_spring_dim(mm(2.), &d * 2., 3., &d / 2.).unwrap(),
    ];
    let parts = symbolic
        .iter()
        .enumerate()
        .map(|(i, s)| Part::new(&format!("item{i}"), s).unwrap())
        .collect();
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![])
        .unwrap()
        .with_parameters(&scope)
        .unwrap();
    let model = design.to_parametric().unwrap().into_complete().unwrap();
    for (length, n) in [(10., 24), (12., 24), (12., 28)] {
        use feruscad::{CompressionSpring, Gear, GearOptions, SpringRise, SpringWire, ThreadSize};
        let thread = ThreadSize {
            diameter: mm(12.),
            pitch: mm(2.),
            length: mm(length),
            clearance: mm(0.2),
        };
        let gear = GearOptions::new(n, mm(length / 10.), Z);
        let fresh = [
            Solid::threaded_rod(thread, &options).unwrap(),
            Solid::thread_cutter(thread, &options).unwrap(),
            Gear::external(&gear, mm(3.), None).unwrap().solid().clone(),
            Gear::ring(&gear, mm(3.), mm(length / 3.))
                .unwrap()
                .solid()
                .clone(),
            CompressionSpring::new(
                SpringWire::Round(mm(2.)),
                mm(length * 2.),
                3.,
                SpringRise::Pitch(mm(length / 2.)),
            )
            .wind()
            .unwrap()
            .solid()
            .unwrap(),
        ];
        let built = edit(&model, "length", length)
            .with_parameter(teeth.key(), Formula::number(n as f64))
            .unwrap()
            .rebuild()
            .unwrap();
        assert_eq!(built.parts().len(), fresh.len());
        for (actual, expected) in built.parts().iter().zip(&fresh) {
            same(&actual.single_body().unwrap().solid, expected);
        }
    }
}

#[test]
fn press_fit_stays_unchecked_with_a_requirement_omission() {
    let solid = Solid::block(mm(4.), mm(4.), mm(4.), Point3::ORIGIN).unwrap();
    let a = Part::new("a", &solid).unwrap();
    let b = Part::new("b", &solid)
        .unwrap()
        .with_place((mm(3.9), Z, Z))
        .unwrap();
    let press = PartFit::press(&a, &b).unwrap();
    let design = Design::new(&Printer::unmeasured(), vec![a, b], vec![press], vec![]).unwrap();
    let partial = design.to_parametric().unwrap().into_complete().unwrap_err();
    let [loss] = partial.omissions() else {
        panic!("expected only the press fit omission")
    };
    assert_eq!(loss.outcome, Outcome::Unsupported);
    assert_eq!(loss.what, IntentKind::Requirements);
    assert!(loss.why.contains("press"));
    let id = loss.of;
    let rebuilt = partial.into_partial_model().rebuild().unwrap();
    let (rule, status) = rebuilt.model().requirements().next().unwrap();
    assert_eq!(
        id,
        ItemId::Requirement(rebuilt.model().requirement_id(&rule.name).unwrap())
    );
    assert_eq!(rule.check, Check::Outside);
    assert_eq!(status, &Status::Unchecked);
}
