//! Compare rebuilt checks and features with independent SDK builds after edits.
use feruscad::{
    Assembly, AssemblyOrder, Check, Clearance, Design, Direction, Drill, Exceptions, FaceName,
    Fastener, FastenerInstall, FastenerKind, Fit, Formula, InsertStep, IntentKind, ItemId, Key,
    Length, Loop, Mate, Medium, MetricSize, Name, ParamScope, ParametricModel, Part, PartFit,
    Point3, Printer, Requirement, RestOptions, Seat, Sides, Solid, Status, Subject, Verdict,
    degrees, mm,
};
use feruscad_files::parametric::{
    Depth, FirstWork, PlannedDrillHead, PlannedLoop, RebuildError, Work,
};

const Z: Length = Length::ZERO;

fn key(s: &str) -> Key {
    s.parse().unwrap()
}

fn edit(model: &ParametricModel, name: &str, value: f64) -> ParametricModel {
    model
        .with_parameter(&key(name), Formula::mm(value))
        .unwrap()
}

fn capture(design: Design) -> ParametricModel {
    design.to_parametric().unwrap().into_complete().unwrap()
}

fn exact(gap: f64) -> Clearance {
    Clearance::new(mm(gap)).unwrap()
}

fn block(name: &str) -> Part {
    let stock = Solid::block(mm(10.), mm(10.), mm(4.), Point3::ORIGIN).unwrap();
    Part::new(name, &stock.named(name).unwrap()).unwrap()
}

#[track_caller]
fn compare(model: &ParametricModel, fresh: Design, subject: Subject, pass: bool) {
    let found = model
        .requirements()
        .find(|(r, _)| {
            matches!(
                (&r.check, subject),
                (Check::Clearance { .. }, Subject::Clearance)
                    | (Check::RestsOn { .. }, Subject::RestsOn)
                    | (Check::AssemblyOrder { .. }, Subject::AssemblyOrder)
            )
        })
        .unwrap()
        .0;
    assert_eq!(model.status(&found.name).unwrap(), &Status::Unchecked);
    let rebuilt = model.rebuild().unwrap();
    for name in match &found.check {
        Check::Clearance { between, .. } => between.to_vec(),
        Check::RestsOn { upper, lower, .. } => vec![upper.clone(), lower.clone()],
        Check::AssemblyOrder { base, steps } => base
            .iter()
            .chain(steps.iter().map(|s| &s.part))
            .cloned()
            .collect(),
        _ => unreachable!(),
    } {
        assert!(rebuilt.placed().iter().any(|p| p.name == name));
    }
    let status = rebuilt.model().status(&found.name).unwrap();
    let answers = match fresh.verify(&Exceptions::none()) {
        Ok(v) => v.report().answers.clone(),
        Err(e) => e.report.answers,
    };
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

fn pair() -> [Part; 2] {
    [
        block("base-plate"),
        block("cover").with_place((Z, Z, mm(4.3))).unwrap(),
    ]
}

fn design(parts: [Part; 2], fit: PartFit) -> Design {
    Design::new(&Printer::unmeasured(), parts.into(), vec![fit], vec![]).unwrap()
}

#[test]
fn clearance_and_pull_keep_their_formulas_even_from_zero() {
    let [a, b] = pair();
    let mut scope = ParamScope::new();
    let g = scope.declare("gap", mm(0.3), mm(0.03)..=mm(1.)).unwrap();
    let w = scope.declare("error", mm(0.04), Z..=mm(1.)).unwrap();
    let p = scope.declare("lift", Z, Z..=mm(1.)).unwrap();
    let fit = PartFit::clearance_dim(&a, &b, &g)
        .unwrap()
        .within_dim(&w)
        .unwrap()
        .pulled_dim((Z, Z, &p))
        .unwrap();
    let plain = design(pair(), fit);
    assert!(plain.to_parametric().is_err());
    let model = capture(plain.with_parameters(&scope).unwrap());
    for (gap, within, lift, pass) in [
        (0.3, 0.04, 0., true),
        (0.33, 0.04, 0., true),
        (0.33, 0.025, 0., false),
        (0.3, 0.04, 0.2, false),
        (0.5, 0.04, 0.2, true),
    ] {
        let fresh = PartFit::clearance(&a, &b, exact(gap))
            .unwrap()
            .within(exact(within))
            .unwrap()
            .pulled((Z, Z, mm(lift)))
            .unwrap();
        let changed = edit(
            &edit(&edit(&model, "gap", gap), "error", within),
            "lift",
            lift,
        );
        compare(&changed, design(pair(), fresh), Subject::Clearance, pass);
    }
    assert!(PartFit::clearance_dim(&a, &b, mm(0.01)).is_err());
    assert!(
        PartFit::clearance(&a, &b, exact(0.3))
            .unwrap()
            .within_dim(mm(0.3))
            .is_err()
    );
    for (name, value) in [("error", 0.), ("error", 0.3), ("gap", 0.01)] {
        let rebuilt = edit(&model, name, value).rebuild().unwrap();
        assert!(matches!(
            rebuilt
                .model()
                .status(&key("base_plate_cover_clearance"))
                .unwrap(),
            Status::Failed { .. }
        ));
    }
}

#[test]
fn class_gap_uses_the_printer_and_pulls_the_second_part() {
    let printer = Printer::unmeasured();
    let target = printer.gap(Fit::Loose);
    let make = |extra| {
        let mut scope = ParamScope::new();
        let rise = scope.declare("rise", mm(extra), Z..=mm(1.)).unwrap();
        let a = block("base");
        let cover = Solid::block_dim(mm(10.), mm(10.), mm(4.), (Z, Z, &rise + mm(4.))).unwrap();
        let b = Part::new("cover", &cover).unwrap();
        let fit = PartFit::of_class(&a, &b, Fit::Loose, (Z, Z, target)).unwrap();
        design([a, b], fit).with_parameters(&scope).unwrap()
    };
    let model = capture(make(0.));
    for rise in [0., 0.01, 0.1] {
        compare(
            &edit(&model, "rise", rise),
            make(rise),
            Subject::Clearance,
            rise <= 0.02,
        );
    }
}

#[test]
fn contact_checks_travel_along_the_requested_direction() {
    let mut scope = ParamScope::new();
    let limit = scope.declare("travel", mm(0.31), Z..=mm(1.)).unwrap();
    let parts = || {
        [
            block("right").with_place((mm(10.3), Z, Z)).unwrap(),
            block("left"),
        ]
    };
    let [a, b] = parts();
    let down = -Direction::X;
    let fit = PartFit::rests_on_dim(&a, &b, down, &limit).unwrap();
    let model = capture(design(parts(), fit).with_parameters(&scope).unwrap());
    for travel in [0.31, 0.3, 0.1, 0.5] {
        let fresh = PartFit::rests_on_with(
            &a,
            &b,
            RestOptions {
                down,
                within: mm(travel),
            },
        )
        .unwrap();
        compare(
            &edit(&model, "travel", travel),
            design(parts(), fresh),
            Subject::RestsOn,
            travel >= 0.3,
        );
    }
    assert!(PartFit::rests_on_dim(&a, &b, down, mm(-1.)).is_err());
    let invalid = edit(&model, "travel", -1.).rebuild().unwrap();
    assert!(matches!(
        invalid.model().status(&key("right_left_contact")).unwrap(),
        Status::Failed { .. }
    ));
}

fn mated(gap: f64, rest: bool) -> Design {
    let [a, b] = pair();
    let mut scope = ParamScope::new();
    let distance = scope.declare("separation", mm(gap), Z..=mm(1.)).unwrap();
    let top = Seat::named_face(&a, &FaceName::feature("base-plate").end()).unwrap();
    let under = Seat::named_face(&b, &FaceName::feature("cover").start()).unwrap();
    let mate = Mate::distance_dim(&top, &under, &distance).unwrap();
    let group = Assembly::group("box")
        .unwrap()
        .with(Assembly::of(&a).unwrap())
        .unwrap()
        .with(Assembly::of(&b).unwrap())
        .unwrap();
    let placed = group.mated(&["base-plate"], &[mate]).unwrap();
    let fit = if rest {
        PartFit::rests_on(&b, &a)
    } else {
        PartFit::clearance(&a, &b, exact(0.3))
    }
    .unwrap();
    Design::new(
        &Printer::unmeasured(),
        placed.assembly().parts().unwrap(),
        vec![fit],
        vec![],
    )
    .unwrap()
    .with_assembly(&placed)
    .unwrap()
    .with_parameters(&scope)
    .unwrap()
}

#[test]
fn fits_follow_solved_occurrences() {
    for rest in [false, true] {
        let model = capture(mated(0.3, rest));
        let subject = if rest {
            Subject::RestsOn
        } else {
            Subject::Clearance
        };
        for gap in [0.3, 0.31, 0.04, 0., 0.5] {
            let pass = if rest {
                gap <= 0.05
            } else {
                (0.28..=0.32).contains(&gap)
            };
            compare(
                &edit(&model, "separation", gap),
                mated(gap, rest),
                subject,
                pass,
            );
        }
    }
}

fn order(x: f64) -> Design {
    let mut scope = ParamScope::new();
    let offset = scope.declare("offset", mm(x), Z..=mm(30.)).unwrap();
    let base = block("base-plate");
    let bar = Solid::block_dim(mm(10.), mm(10.), mm(4.), (&offset, Z, mm(8.))).unwrap();
    let bar = Part::new("bar", &bar).unwrap();
    // From below, the bar can run into the base even though it finishes above it.
    let step = InsertStep::new(&bar, Direction::Z, mm(16.)).unwrap();
    let order = AssemblyOrder::new(&[&base], vec![step]).unwrap();
    Design::new(
        &Printer::unmeasured(),
        vec![base, bar],
        vec![],
        vec![order.into()],
    )
    .unwrap()
    .with_parameters(&scope)
    .unwrap()
}

#[test]
fn insertion_checks_the_whole_stroke() {
    let model = capture(order(12.));
    for x in [12., 15., 5., 0.] {
        compare(
            &edit(&model, "offset", x),
            order(x),
            Subject::AssemblyOrder,
            x > 10.,
        );
    }
}

fn outside(design: Design, why: &str) {
    let partial = design.to_parametric().unwrap().into_complete().unwrap_err();
    let losses = partial.omissions().to_vec();
    let model = partial.into_partial_model();
    let req = model
        .requirements()
        .find(|(r, _)| r.check == Check::Outside)
        .unwrap()
        .0;
    let id = ItemId::Requirement(model.requirement_id(&req.name).unwrap());
    assert!(
        losses
            .iter()
            .any(|t| t.of == id && t.what == IntentKind::Requirements && t.why.contains(why)),
        "{losses:?}"
    );
    assert_eq!(
        model.rebuild().unwrap().model().status(&req.name).unwrap(),
        &Status::Unchecked
    );
}

#[test]
fn a_gap_formula_can_shrink_below_the_default_tolerance() {
    let a = block("base");
    let b = block("cover").with_place((Z, Z, mm(4.02))).unwrap();
    let mut scope = ParamScope::new();
    let gap = scope.declare("gap", mm(0.3), mm(0.01)..=mm(1.)).unwrap();
    let tight = PartFit::clearance_dim(&a, &b, &gap)
        .unwrap()
        .within(exact(0.01))
        .unwrap();
    let original = design([a.clone(), b.clone()], tight);
    let model = capture(original.with_parameters(&scope).unwrap());
    let fresh = PartFit::clearance_within(&a, &b, exact(0.02), exact(0.01)).unwrap();
    compare(
        &edit(&model, "gap", 0.02),
        design([a, b], fresh),
        Subject::Clearance,
        true,
    );
}

#[test]
fn unsupported_rules_are_attached_to_the_unchecked_requirement() {
    let [a, b] = pair();
    let fit = || PartFit::clearance(&a, &b, Fit::Sliding).unwrap();
    for (rule, why) in [
        (fit().in_round_hole().unwrap(), "in_round_hole"),
        (
            fit().on_sides(Sides::Around(Direction::Z)).unwrap(),
            "on_sides",
        ),
    ] {
        outside(design(pair(), rule), why);
    }
    let body = a.body_at(Point3::ORIGIN).unwrap();
    outside(design(pair(), PartFit::rests_on(&b, body).unwrap()), "body");
    let bought = Part::reference("pin", b.bodies()[0].solid()).unwrap();
    let seat = PartFit::seats(&a, &bought).unwrap();
    outside(design([a.clone(), bought], seat), "seats");
}

#[test]
fn removal_replays_and_a_wrong_screw_cannot_pass() {
    let [a, b] = pair();
    let order = |step| AssemblyOrder::new(&[&a], vec![step]).unwrap();
    let removal = order(InsertStep::new(&b, -Direction::Z, mm(8.)).unwrap())
        .with_removal(&[&b])
        .unwrap();
    let screw = Fastener::new(FastenerKind::SocketHeadCap, MetricSize::M3, mm(16.)).unwrap();
    let install = FastenerInstall::new(
        screw,
        Point3::ORIGIN,
        -Direction::Z,
        &a,
        &a,
        Medium::Plastic,
    )
    .unwrap();
    let tool = order(InsertStep::driven(&b, install, mm(8.)).unwrap());
    for (order, pass) in [(removal, true), (tool, false)] {
        let model = capture(
            Design::new(
                &Printer::unmeasured(),
                pair().into(),
                vec![],
                vec![order.into()],
            )
            .unwrap(),
        );
        let built = model.rebuild().unwrap();
        let (_, status) = built.model().requirements().next().unwrap();
        assert_eq!(matches!(status, Status::Measured), pass, "{status:?}");
        if !pass {
            assert!(
                matches!(status, Status::Failed { reason, .. } if reason.contains("differs")),
                "{status:?}"
            );
        }
    }
}

fn geometry(model: &ParametricModel, fresh: &Solid) {
    let rebuilt = model.rebuild().unwrap();
    let body = rebuilt.parts()[0].single_body().unwrap();
    let bounds = fresh.bounds();
    assert!(body.solid.bounds().low.distance_to(bounds.low().into()) < 1e-7);
    assert!(body.solid.bounds().high.distance_to(bounds.high().into()) < 1e-7);
    assert!((body.solid.volume() - fresh.volume().in_mm3()).abs() < 1e-6);
    assert!(body.solid.centroid().distance_to(fresh.centroid().into()) < 1e-7);
}

fn solid_model(solid: Solid, scope: &ParamScope) -> ParametricModel {
    solid
        .to_parametric_in(&Name::new("plate").unwrap(), scope)
        .unwrap()
        .into_complete()
        .unwrap()
}

fn blank(height: f64) -> Solid {
    Solid::block(mm(30.), mm(20.), mm(height), (Z, Z, mm(height / 2.))).unwrap()
}

fn hole(sink: bool, blind: bool, z: f64, radius: f64, size: f64) -> Drill {
    let at = (mm(3.), Z, mm(z));
    let down = -Direction::Z;
    let tool = if blind {
        Drill::blind(at, down, mm(2.), mm(8.))
    } else {
        Drill::through(at, down, mm(2.))
    };
    if sink {
        tool.countersunk(mm(radius), degrees(size))
    } else {
        tool.counterbored(mm(radius), mm(size))
    }
}

fn headed(sink: bool, blind: bool, fixed: bool) -> ParametricModel {
    let mut scope = ParamScope::new();
    let h = scope.declare("height", mm(12.), mm(2.)..=mm(20.)).unwrap();
    let r = scope.declare("head", mm(4.), mm(1.)..=mm(8.)).unwrap();
    let blank = Solid::block_dim(mm(30.), mm(20.), &h, (Z, Z, &h / 2.)).unwrap();
    let z = if fixed {
        feruscad::Dim::from(mm(12.))
    } else {
        (&h).into()
    };
    let at = (mm(3.), Z, z);
    let tool = if blind {
        Drill::blind_dim(at, -Direction::Z, mm(2.), mm(8.))
    } else {
        Drill::through_dim(at, -Direction::Z, mm(2.))
    };
    let tool = if sink {
        tool.countersunk(
            &r,
            scope
                .declare("angle", degrees(90.), degrees(1.)..=degrees(170.))
                .unwrap(),
        )
    } else {
        tool.counterbored(&r, scope.declare("step", mm(2.), mm(1.)..=mm(10.)).unwrap())
    };
    solid_model(blank.drill_dim(tool).unwrap(), &scope)
}

#[test]
fn headed_drills_rebuild_from_the_authored_mouth_and_head() {
    for sink in [false, true] {
        let size = if sink { 90. } else { 2. };
        for blind in [false, true] {
            let model = headed(sink, blind, false);
            let body = model.parts()[0].single_body().unwrap();
            let Work::Pocket {
                depth: Depth::Drill { depth, head },
                ..
            } = &body.then[0].work
            else {
                panic!("lost drill")
            };
            assert_eq!(depth.is_some(), blind);
            assert!(matches!(
                (sink, head),
                (true, PlannedDrillHead::Countersink { .. })
                    | (false, PlannedDrillHead::Counterbore { .. })
            ));
            for (height, radius, dim) in [
                (12., 4., size),
                (15., 5., if sink { 100. } else { 3. }),
                (12., 1., size),
                (12., 4., if sink { 5. } else { -1. }),
            ] {
                let edited = edit(&edit(&model, "height", height), "head", radius);
                let edited = if sink {
                    edited
                        .with_parameter(&key("angle"), Formula::degrees(dim))
                        .unwrap()
                } else {
                    edit(&edited, "step", dim)
                };
                let fresh = blank(height).drill(hole(sink, blind, height, radius, dim));
                if radius <= 2. || dim < 0. || (sink && dim == 5.) {
                    assert!(fresh.is_err() && edited.rebuild().is_err());
                } else {
                    geometry(&edited, &fresh.unwrap());
                }
            }
            let fixed = headed(sink, blind, true);
            for height in [11.999, 11., 6.] {
                assert!(
                    blank(height)
                        .drill(hole(sink, blind, 12., 4., size))
                        .is_err()
                );
                assert!(matches!(
                    edit(&fixed, "height", height).rebuild(),
                    Err(RebuildError::LostHead { .. })
                ));
            }
        }
    }
}

#[test]
fn literal_heads_are_editable_and_off_center_cuts_cannot_move_a_face_sketch() {
    for sink in [false, true] {
        let size = if sink { 90. } else { 2. };
        let blank = blank(12.).named("plate").unwrap();
        let cut = blank.drill(hole(sink, false, 12., 4., size)).unwrap();
        let model = solid_model(cut.clone(), &ParamScope::new());
        let radius = model
            .parameters()
            .formulas()
            .iter()
            .find(|(k, _)| k.as_str().ends_with("_head_radius"))
            .unwrap();
        let wide = model.with_parameter(&radius.0, Formula::mm(5.)).unwrap();
        geometry(
            &wide,
            &blank.drill(hole(sink, false, 12., 5., size)).unwrap(),
        );
        let FirstWork::Pad { height, .. } = &model.parts()[0].single_body().unwrap().first.work
        else {
            panic!("lost plate")
        };
        let thicker = model
            .with_parameter(&height.parameters().pop_first().unwrap(), Formula::mm(16.))
            .unwrap();
        geometry(
            &thicker,
            &Solid::block(mm(30.), mm(20.), mm(16.), (Z, Z, mm(6.)))
                .unwrap()
                .drill(hole(sink, false, 14., 4., size))
                .unwrap(),
        );
        let face = cut.named_faces(&FaceName::feature("plate").end()).unwrap();
        let profile = Loop::rectangle(mm(18.), mm(14.)).unwrap();
        let boss = cut.boss(face, &profile.drawing(), mm(2.)).unwrap();
        assert!(boss.to_parametric(&Name::new("unsafe").unwrap()).is_err());
    }
}

#[test]
fn rounded_rectangles_keep_three_independent_dimensions() {
    let mut scope = ParamScope::new();
    let w = scope.declare("width", mm(30.), Z..=mm(50.)).unwrap();
    let h = scope.declare("height", mm(20.), Z..=mm(50.)).unwrap();
    let r = scope.declare("corner", mm(4.), Z..=mm(20.)).unwrap();
    let plate = Loop::rounded_rectangle_dim(&w, &h, &r)
        .unwrap()
        .extrude(mm(3.))
        .unwrap();
    let model = solid_model(plate, &scope);
    let FirstWork::Pad { sketch, .. } = &model.parts()[0].single_body().unwrap().first.work else {
        panic!("lost pad")
    };
    assert!(matches!(
        sketch.outline(),
        PlannedLoop::RoundedRectangle { .. }
    ));
    for (width, height, radius) in [
        (30., 20., 4.),
        (34., 20., 4.),
        (30., 16., 4.),
        (30., 20., 0.),
        (30., 20., 7.),
        (0., 20., 4.),
        (30., -1., 4.),
        (30., 20., -1.),
        (30., 20., -1e-10),
        (30., 20., 11.),
    ] {
        let edited = edit(
            &edit(&edit(&model, "width", width), "height", height),
            "corner",
            radius,
        );
        let fresh = Loop::rounded_rectangle(mm(width), mm(height), mm(radius))
            .and_then(|l| l.extrude(mm(3.)));
        if radius < 0. || radius * 2. >= width.min(height) {
            assert!(fresh.is_err() && edited.rebuild().is_err());
        } else {
            let fresh = fresh.unwrap();
            geometry(&edited, &fresh);
            geometry(&solid_model(fresh.clone(), &ParamScope::new()), &fresh);
        }
    }
    assert!(edit(&model, "corner", 10.).rebuild().is_err());
    let capsule = Loop::rounded_rectangle(mm(30.), mm(20.), mm(10.))
        .unwrap()
        .extrude(mm(3.))
        .unwrap();
    assert!(capsule.to_parametric(&Name::new("slot").unwrap()).is_err());
}

#[test]
fn sdk_independent_parts_captures_completely_with_its_authored_reason() {
    let [a, b] = pair();
    let design = Design::new(
        &Printer::unmeasured(),
        vec![a, b],
        vec![],
        vec![Requirement::independent_parts("spares on one plate").unwrap()],
    )
    .unwrap();
    let model = design
        .to_parametric()
        .unwrap()
        .into_complete()
        .expect("SDK independent_parts should capture completely");
    let reqs: Vec<_> = model.requirements().collect();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].0.check, Check::IndependentParts);
    assert_eq!(reqs[0].0.reason, "spares on one plate");
    let built = model.rebuild().unwrap();
    assert_eq!(
        built.model().status(&reqs[0].0.name).unwrap(),
        &Status::Declared
    );
    assert!(built.model().open_requirements().next().is_none());
}

#[test]
fn a_handle_dimension_changes_the_middle_of_the_swing_after_capture() {
    let make = |reach| {
        let mut scope = ParamScope::new();
        let arm = scope.declare("reach", mm(reach), mm(3.)..=mm(16.)).unwrap();
        let handle = Solid::block_dim(&arm, mm(2.), mm(2.), (&arm / 2., Z, mm(11.))).unwrap();
        let post = Solid::block(mm(3.), mm(3.), mm(8.), (mm(8.), mm(8.), mm(11.))).unwrap();
        let post = Part::reference("post", &post).unwrap();
        let stock = Solid::block(mm(28.), mm(28.), mm(10.), (Z, Z, mm(-5.))).unwrap();
        let hole = Solid::cylinder(mm(1.25), mm(14.), (Z, Z, mm(-12.))).unwrap();
        let base = Part::new("base", &stock.cut(&hole).unwrap()).unwrap();
        let screw = Fastener::new(FastenerKind::SocketHeadCap, MetricSize::M3, mm(12.)).unwrap();
        let bolt = Part::reference("screw", &screw.solid().unwrap()).unwrap();
        let install = FastenerInstall::new(
            screw,
            Point3::ORIGIN,
            -Direction::Z,
            &base,
            &base,
            Medium::Plastic,
        )
        .unwrap();
        let (step, fit) = InsertStep::threaded(&bolt, install, mm(1.)).unwrap();
        let step = step.with_handle(&handle, degrees(90.)).unwrap();
        let order = AssemblyOrder::new(&[&base, &post], vec![step])
            .unwrap()
            .with_removal(&[&bolt])
            .unwrap();
        Design::new(
            &Printer::unmeasured(),
            vec![base, post, bolt],
            vec![fit],
            vec![order.into()],
        )
        .unwrap()
        .with_parameters(&scope)
        .unwrap()
    };
    let plan = capture(make(5.));
    for (reach, pass) in [(5., true), (15., false)] {
        let rebuilt = edit(&plan, "reach", reach).rebuild().unwrap();
        let (req, state) = rebuilt
            .model()
            .requirements()
            .find(|(r, _)| {
                matches!(r.check, Check::Motion(_)) && r.check.parameters().contains(&key("reach"))
            })
            .unwrap();
        assert_eq!(
            matches!(state, Status::Measured),
            pass,
            "{} {state:?}",
            req.reason
        );
        let report = match make(reach).verify(&Exceptions::none()) {
            Ok(v) => v.report().clone(),
            Err(refused) => refused.report,
        };
        let answer = report
            .answers
            .iter()
            .find(|a| a.subject == Subject::AssemblyOrder)
            .unwrap();
        assert_eq!(answer.verdict.is_holds(), pass, "{answer:?}");
        if !pass {
            assert!(answer.text.contains("handle swing"));
        }
    }
}
