//! Assemblies and parts of several bodies as models: an edit has to give what the program gives when it
//! builds everything anew with the same sizes

use std::collections::BTreeSet;

use feruscad::{
    Angle, Assembly, Axis, Body, Color, Design, Dim, Direction, Drill, Exceptions, FaceName,
    FaultCode, Filament, Formula, IntentKind, ItemId, Key, Length, Mate, Mated, Move, ParamScope,
    ParametricCapture, ParametricError, ParametricModel, Part, Plane, Point3, PointIn, Printer,
    Rebuilt, Requirement, RigidGroup, ScopeError, Seat, Solid, Status, Transfer, Volume, degrees,
    edges, faces, mm,
};
use feruscad_files::parametric::{PlannedMateRule, RebuildError};

const ZERO: Length = Length::ZERO;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn face(feature: &str) -> FaceName {
    FaceName::feature(feature)
}

fn seat(part: &Part, face: FaceName) -> Seat {
    Seat::named_face(part, &face).unwrap()
}

fn block(name: &str, x: f64, y: f64, z: f64) -> Part {
    let solid = Solid::block(mm(x), mm(y), mm(z), Point3::ORIGIN).unwrap();
    Part::new(name, &solid.named(name).unwrap()).unwrap()
}

fn group(name: &str, parts: &[&Part]) -> Assembly {
    parts
        .iter()
        .fold(Assembly::group(name).unwrap(), |all, part| {
            all.with(Assembly::of(part).unwrap()).unwrap()
        })
}

fn design_of(mated: &Mated) -> Design {
    let parts = mated.assembly().parts().unwrap();
    Design::new(&Printer::unmeasured(), parts, vec![], vec![])
        .unwrap()
        .with_assembly(mated)
        .unwrap()
}

fn complete(design: &Design) -> ParametricModel {
    match design.to_parametric().unwrap() {
        ParametricCapture::Complete(model) => model,
        ParametricCapture::Partial(partial) => panic!("lost {:#?}", partial.omissions()),
    }
}

fn losses(design: &Design) -> (Vec<Transfer>, ParametricModel) {
    let partial = design.to_parametric().unwrap().into_complete().unwrap_err();
    (partial.omissions().to_vec(), partial.into_partial_model())
}

/// Every part of the rebuilt model has the bodies of the design at the place of the design
#[track_caller]
fn same(rebuilt: &Rebuilt, design: &Design) {
    assert_eq!(rebuilt.placed().len(), design.parts().len());
    assert_eq!(rebuilt.parts().len(), design.parts().len());
    for part in design.parts() {
        let name = key(&part.name().as_str().replace('-', "_"));
        let own = rebuilt.part(&name).unwrap();
        let bodies = part.bodies();
        assert_eq!(own.body_count(), bodies.len(), "{name}");
        for (own, body) in own.bodies().zip(&bodies) {
            let solid = body.solid();
            assert_eq!(own.name.as_str(), body.name().as_str().replace('-', "_"));
            let volume = solid.volume().in_mm3();
            assert!((own.solid.volume() - volume).abs() < 1e-5, "{name}");
            let (bounds, wanted) = (own.solid.bounds(), solid.bounds());
            assert!(
                bounds.low.distance_to(wanted.low().into()) < 1e-5,
                "{name}: {bounds:?}"
            );
            assert!(
                bounds.high.distance_to(wanted.high().into()) < 1e-5,
                "{name}: {bounds:?}"
            );
            assert!(own.matches_solid(solid.kernel()), "{name} {}", own.name);
        }
        let place = rebuilt.place(&name).unwrap().map();
        let wanted = part.to_assembly_frame();
        for corner in [
            at(0.0, 0.0, 0.0),
            at(100.0, 0.0, 0.0),
            at(0.0, 100.0, 0.0),
            at(0.0, 0.0, 100.0),
        ] {
            let own = Point3::from(place.point(corner.into()));
            let wanted = wanted.apply_point(PointIn::new(corner)).point();
            assert!(
                own.distance_to(wanted) < mm(1e-5),
                "{name}: {own} instead of {wanted}"
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Sizes {
    width: f64,
    thick: f64,
    hole_x: f64,
    post: f64,
    gap: f64,
    lean: f64,
}

const USUAL: Sizes = Sizes {
    width: 60.0,
    thick: 4.0,
    hole_x: 10.0,
    post: 12.0,
    gap: 1.5,
    lean: 25.0,
};

/// A plate with a post in its hole, a lid over the post, a flap that leans, and a badge of two bodies
fn machine(sizes: Sizes) -> (Design, Mated) {
    let mut scope = ParamScope::new();
    let mut declare = |name: &str, value: f64, low: f64, high: f64| {
        let range = mm(low)..=mm(high);
        scope.declare(name, mm(value), range).unwrap()
    };
    let width = declare("width", sizes.width, 40.0, 100.0);
    let thick = declare("thick", sizes.thick, 2.0, 10.0);
    let hole_x = declare("hole_x", sizes.hole_x, -15.0, 15.0);
    let post_height = declare("post_height", sizes.post, 5.0, 30.0);
    let gap = declare("gap", sizes.gap, -2.0, 6.0);
    let lean = scope
        .declare("lean", degrees(sizes.lean), degrees(5.0)..=degrees(80.0))
        .unwrap();

    let middle = (ZERO, ZERO, &thick / 2.0);
    let blank = Solid::block_dim(&width, mm(40.0), &thick, middle).unwrap();
    let blank = blank.named("blank").unwrap();
    let hole = Drill::through_dim((&hole_x, mm(5.0), &thick), -Direction::Z, mm(3.0));
    let plate = blank.drill_dim(hole).unwrap();
    let plate = plate.with_new_faces_named("post-hole", &blank).unwrap();
    let plate = Part::new("base-plate", &plate).unwrap();

    let post = Solid::cylinder_dim(mm(2.8), &post_height, Point3::ORIGIN).unwrap();
    let tipped = Move::turn(degrees(12.0), Direction::X).then(at(3.0, 1.0, 40.0));
    let post = Part::new("post", &post.named("post").unwrap())
        .unwrap()
        .with_place(tipped)
        .unwrap();
    let lid = block("lid", 30.0, 20.0, 3.0)
        .with_place(at(2.0, 3.0, 60.0))
        .unwrap();
    let flap = block("flap", 20.0, 10.0, 2.0)
        .with_place(Move::turn(degrees(10.0), Direction::X).then(at(0.0, 70.0, 0.0)))
        .unwrap();
    let badge =
        |z: Dim<Length>| Solid::block_dim(&width / 3.0, mm(8.0), &thick, (ZERO, ZERO, z)).unwrap();
    let bodies = vec![
        Body::new("back", &badge(ZERO.into()).named("back").unwrap(), None).unwrap(),
        Body::new("front-side", &badge((&thick).into()), None).unwrap(),
    ];
    let badge = Part::of_bodies("badge", bodies)
        .unwrap()
        .with_place(Move::turn(degrees(90.0), Direction::Z).then(at(0.0, -60.0, 0.0)))
        .unwrap();

    let top = seat(&plate, face("blank").end());
    let mates = [
        Mate::coincident(&top, &seat(&post, face("post").start())),
        Mate::concentric(
            &seat(&plate, face("post-hole")),
            &seat(&post, face("post").side(0, 1)),
        ),
        Mate::distance_dim(
            &seat(&post, face("post").end()),
            &seat(&lid, face("lid").start()),
            &gap,
        ),
        Mate::coincident(
            &seat(&plate, face("blank").side(1, 4)),
            &seat(&lid, face("lid").side(1, 4)),
        ),
        Mate::distance(
            &seat(&plate, face("blank").side(0, 4)),
            &seat(&lid, face("lid").side(0, 4)),
            mm(-6.0),
        ),
        Mate::angle_dim(&top, &seat(&flap, face("flap").end()), &lean),
    ]
    .map(Result::unwrap);
    let tree = group("machine", &[&plate, &post, &lid, &flap, &badge]);
    let mated = tree.mated(&["base-plate"], &mates).unwrap();
    let requirements = vec![
        Requirement::fits_in(&plate, at(90.0, 90.0, 90.0)).unwrap(),
        Requirement::volume_at_most(&badge, Volume::mm3(2000.0)).unwrap(),
    ];
    let parts = mated.assembly().parts().unwrap();
    let design = Design::new(&Printer::unmeasured(), parts, vec![], requirements)
        .unwrap()
        .with_assembly(&mated)
        .unwrap()
        .with_parameters(&scope)
        .unwrap();
    (design, mated)
}

fn edited(model: &ParametricModel, sizes: Sizes) -> ParametricModel {
    let lengths = [
        ("width", sizes.width),
        ("thick", sizes.thick),
        ("hole_x", sizes.hole_x),
        ("post_height", sizes.post),
        ("gap", sizes.gap),
    ];
    let model = lengths.iter().fold(model.clone(), |model, (name, size)| {
        model
            .with_parameter(&key(name), Formula::mm(*size))
            .unwrap()
    });
    model
        .with_parameter(&key("lean"), Formula::degrees(sizes.lean))
        .unwrap()
}

fn all_measured(model: &ParametricModel) -> bool {
    model
        .requirements()
        .all(|(_, status)| *status == Status::Measured)
}

#[test]
fn an_assembly_rebuilds_where_the_mates_of_the_program_put_it() {
    let (design, mated) = machine(USUAL);
    let model = complete(&design);
    let names: Vec<String> = model
        .mates()
        .iter()
        .map(|own| own.name.to_string())
        .collect();
    assert_eq!(
        names,
        [
            "base_plate_post_coincident",
            "base_plate_post_concentric",
            "post_lid_distance",
            "base_plate_lid_coincident",
            "base_plate_lid_distance",
            "base_plate_flap_angle",
        ]
    );
    let held: Vec<(&str, bool)> = model
        .occurrences()
        .iter()
        .map(|own| (own.name.as_str(), own.is_held))
        .collect();
    assert_eq!(
        held,
        [
            ("base_plate", true),
            ("post", false),
            ("lid", false),
            ("flap", false),
            ("badge", true),
        ]
    );
    assert_eq!(model.mates()[0].stays.face, face("blank").end());
    assert_eq!(model.mates()[1].stays.face, face("post_hole"));
    assert_eq!(
        model.mates()[2].rule,
        PlannedMateRule::Distance(Formula::of(&key("gap")))
    );
    assert_eq!(mated.held(), ["base-plate"]);
    assert_eq!(mated.mates().len(), 6);

    let rebuilt = model.rebuild().unwrap();
    same(&rebuilt, &design);
    assert!(all_measured(rebuilt.model()));
    for own in rebuilt.placed() {
        let name = own.name.as_str().replace('_', "-");
        assert_eq!(own.freedom, mated.freedom_of(&name).unwrap(), "{name}");
    }
}

#[test]
fn every_edit_places_the_parts_like_a_fresh_build() {
    let model = complete(&machine(USUAL).0);
    let edits = [
        Sizes {
            width: 85.0,
            ..USUAL
        },
        Sizes {
            thick: 9.0,
            ..USUAL
        },
        Sizes {
            hole_x: -14.0,
            ..USUAL
        },
        Sizes {
            post: 28.0,
            ..USUAL
        },
        Sizes { gap: 6.0, ..USUAL },
        Sizes { gap: -2.0, ..USUAL },
        Sizes { gap: 0.0, ..USUAL },
        Sizes { lean: 5.0, ..USUAL },
        Sizes {
            lean: 80.0,
            ..USUAL
        },
        Sizes {
            width: 41.0,
            thick: 2.0,
            hole_x: 14.5,
            post: 5.0,
            gap: 3.25,
            lean: 61.0,
        },
    ];
    for sizes in edits {
        same(&edited(&model, sizes).rebuild().unwrap(), &machine(sizes).0);
    }
}

#[test]
fn literal_gaps_of_mates_can_be_edited_too() {
    let (design, _) = machine(USUAL);
    let model = complete(&design);
    let PlannedMateRule::Distance(gap) = &model.mates()[4].rule else {
        panic!("a distance")
    };
    let name = gap.parameters().into_iter().next().unwrap();
    assert_eq!(model.parameters().value(&name).unwrap().value, -6.0);
    let lid = key("lid");
    let place = |model: &ParametricModel| {
        let rebuilt = model.rebuild().unwrap();
        rebuilt.place(&lid).unwrap().map().origin
    };
    let next = model.with_parameter(&name, Formula::mm(-9.0)).unwrap();
    let by = place(&next) - place(&model);
    assert!((by.y - 3.0).abs() < 1e-9, "{by:?}");
    assert!(by.x.abs() < 1e-9 && by.z.abs() < 1e-9, "{by:?}");
}

#[test]
fn a_parameter_affects_the_mates_and_requirements_behind_it() {
    let (design, _) = machine(USUAL);
    let built = complete(&design).rebuild().unwrap();
    let model = built.model();
    let affected = |name: &str| model.affected_by(&key(name)).unwrap();
    let keys = |names: &[&str]| names.iter().map(|name| key(name)).collect::<BTreeSet<_>>();

    let gap = affected("gap");
    assert_eq!(gap.mates, keys(&["post_lid_distance"]));
    assert!(gap.features.is_empty());
    assert_eq!(affected("lean").mates, keys(&["base_plate_flap_angle"]));
    assert_eq!(
        affected("post_height").mates,
        keys(&[
            "base_plate_post_coincident",
            "base_plate_post_concentric",
            "post_lid_distance",
        ])
    );
    assert_eq!(
        affected("hole_x").mates,
        keys(&["base_plate_post_concentric"])
    );
    let thick = affected("thick");
    assert!(thick.mates.contains(&key("base_plate_flap_angle")));
    let steps: BTreeSet<[String; 3]> = thick
        .features
        .iter()
        .map(|(part, body, step)| [part, body, step].map(Key::to_string))
        .collect();
    let steps: Vec<[&str; 3]> = steps
        .iter()
        .map(|own| own.each_ref().map(String::as_str))
        .collect();
    assert_eq!(
        steps,
        [
            ["badge", "back", "back"],
            ["badge", "front_side", "step_1"],
            ["base_plate", "base_plate", "blank"],
            ["base_plate", "base_plate", "post_hole"],
        ]
    );
    assert_eq!(
        thick.requirements,
        keys(&[
            "thick_min",
            "thick_max",
            "base_plate_fits_in_x",
            "base_plate_fits_in_y",
            "base_plate_fits_in_z",
            "badge_volume_at_most",
        ])
    );

    // an edit takes every verdict back, and only a rebuild gives new ones
    let next = edited(
        model,
        Sizes {
            width: 95.0,
            thick: 9.0,
            ..USUAL
        },
    );
    assert!(next.requirements().all(|(_, own)| matches!(
        own,
        Status::Invalidated {
            held_before: true,
            ..
        }
    )));
    let judged = next.rebuild().unwrap();
    let failed: Vec<&str> = judged
        .model()
        .requirements()
        .filter(|(_, own)| matches!(own, Status::Failed { .. }))
        .map(|(own, _)| own.name.as_str())
        .collect();
    assert_eq!(failed, ["base_plate_fits_in_x", "badge_volume_at_most"]);
}

#[test]
fn an_edit_out_of_range_fails_its_check() {
    let model = complete(&machine(USUAL).0);
    let sizes = Sizes {
        gap: 7.0,
        lean: 85.0,
        ..USUAL
    };
    let rebuilt = edited(&model, sizes).rebuild().unwrap();
    let failed: Vec<&str> = rebuilt
        .model()
        .requirements()
        .filter(|(_, own)| matches!(own, Status::Failed { .. }))
        .map(|(own, _)| own.name.as_str())
        .collect();
    assert_eq!(failed, ["gap_max", "lean_max"]);
}

/// Two blocks with a gap from each of these pairs of sizes between their floors
fn two_gaps(gaps: [f64; 2]) -> (Assembly, Vec<Mate>, ParamScope) {
    let mut scope = ParamScope::new();
    let (base, lid) = (
        block("base", 10.0, 10.0, 2.0),
        block("lid", 10.0, 10.0, 2.0),
    );
    let mates = ["one", "two"]
        .into_iter()
        .zip(gaps)
        .map(|(name, gap)| {
            let gap = scope.declare(name, mm(gap), mm(0.0)..=mm(9.0)).unwrap();
            Mate::distance_dim(
                &seat(&base, face("base").end()),
                &seat(&lid, face("lid").start()),
                &gap,
            )
            .unwrap()
        })
        .collect();
    (group("pair", &[&base, &lid]), mates, scope)
}

#[test]
fn an_edit_that_no_places_meet_fails_the_rebuild() {
    let (tree, mates, scope) = two_gaps([3.0, 3.0]);
    let mated = tree.mated(&["base"], &mates).unwrap();
    let model = complete(&design_of(&mated).with_parameters(&scope).unwrap());
    let one = model.with_parameter(&key("one"), Formula::mm(4.0)).unwrap();
    let error = one.rebuild().unwrap_err();
    assert!(
        matches!(&error, RebuildError::Unsolved(why) if why.contains("base") && why.contains("lid")),
        "{error}"
    );
    let (tree, mates, _) = two_gaps([4.0, 3.0]);
    let fault = tree.mated(&["base"], &mates).unwrap_err();
    assert_eq!(fault.code, FaultCode::Conflict);
    let both = one.with_parameter(&key("two"), Formula::mm(4.0)).unwrap();
    let (tree, mates, _) = two_gaps([4.0, 4.0]);
    let fresh = design_of(&tree.mated(&["base"], &mates).unwrap());
    same(&both.rebuild().unwrap(), &fresh);
}

#[test]
fn a_gap_between_axes_cannot_become_negative() {
    let mut scope = ParamScope::new();
    let gap = scope.declare("gap", mm(5.0), mm(1.0)..=mm(9.0)).unwrap();
    let pin = |name: &str| {
        let solid = Solid::cylinder(mm(2.0), mm(9.0), Point3::ORIGIN).unwrap();
        Part::new(name, &solid.named(name).unwrap()).unwrap()
    };
    let (one, two) = (
        pin("one"),
        pin("two").with_place(at(20.0, 0.0, 0.0)).unwrap(),
    );
    let mate = Mate::distance_dim(
        &seat(&one, face("one").side(0, 1)),
        &seat(&two, face("two").side(0, 1)),
        &gap,
    )
    .unwrap();
    let mated = group("pins", &[&one, &two])
        .mated(&["one"], &[mate])
        .unwrap();
    let design = design_of(&mated).with_parameters(&scope).unwrap();
    let model = complete(&design);
    same(&model.rebuild().unwrap(), &design);
    let behind = model.with_parameter(gap.key(), Formula::mm(-5.0)).unwrap();
    let error = behind.rebuild().unwrap_err();
    assert!(
        matches!(&error, RebuildError::Mate { of, .. } if *of == key("one_two_distance")),
        "{error}"
    );
}

#[test]
fn parts_of_a_design_can_have_another_order_and_company() {
    let (_, mated) = machine(USUAL);
    let mut parts = mated.assembly().parts().unwrap();
    parts.reverse();
    parts.push(
        block("shelf", 5.0, 5.0, 5.0)
            .with_place(at(0.0, 0.0, 90.0))
            .unwrap(),
    );
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![])
        .unwrap()
        .with_assembly(&mated)
        .unwrap();
    let error = design.to_parametric().unwrap_err();
    assert!(
        matches!(error, ParametricError::Scope(ScopeError::Unattached)),
        "{error}"
    );

    let (tree, mates, scope) = two_gaps([3.0, 3.0]);
    let mated = tree.mated(&["base"], &mates).unwrap();
    let mut parts = mated.assembly().parts().unwrap();
    parts.reverse();
    parts.push(
        block("shelf", 5.0, 5.0, 5.0)
            .with_place(at(0.0, 0.0, 90.0))
            .unwrap(),
    );
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![])
        .unwrap()
        .with_assembly(&mated)
        .unwrap()
        .with_parameters(&scope)
        .unwrap();
    let model = complete(&design);
    same(&model.rebuild().unwrap(), &design);
    let order: Vec<&str> = model
        .occurrences()
        .iter()
        .map(|own| own.name.as_str())
        .collect();
    assert_eq!(order, ["base", "lid", "shelf"]);
}

#[test]
fn groups_that_stand_still_change_nothing() {
    let (base, lid) = (
        block("base", 20.0, 20.0, 4.0),
        block("lid", 20.0, 20.0, 2.0),
    );
    let sit = |gap: f64| {
        Mate::distance(
            &seat(&base, face("base").end()),
            &seat(&lid, face("lid").start()),
            mm(gap),
        )
        .unwrap()
    };
    let inner = group("inner", &[&base, &lid])
        .with_place(Move::turn(degrees(30.0), Direction::Y).then(at(0.0, 0.0, 50.0)))
        .unwrap();
    let nested = Assembly::group("outer").unwrap().with(inner).unwrap();
    let on_base = Assembly::of(&base)
        .unwrap()
        .with(Assembly::of(&lid).unwrap())
        .unwrap();
    for (tree, held) in [
        (nested.clone(), &["base"][..]),
        (nested.clone(), &["inner"]),
        (nested, &["outer"]),
        (on_base.clone(), &["base"]),
        (on_base, &[]),
    ] {
        let design = design_of(&tree.mated(held, &[sit(3.0)]).unwrap());
        let model = complete(&design);
        same(&model.rebuild().unwrap(), &design);
        let PlannedMateRule::Distance(gap) = &model.mates()[0].rule else {
            panic!("a distance")
        };
        let name = gap.parameters().into_iter().next().unwrap();
        let next = model.with_parameter(&name, Formula::mm(8.0)).unwrap();
        let fresh = design_of(&tree.mated(held, &[sit(8.0)]).unwrap());
        same(&next.rebuild().unwrap(), &fresh);
    }
}

fn plate_and_lid() -> [Part; 2] {
    let lid = block("lid", 20.0, 20.0, 2.0);
    [
        block("plate", 20.0, 20.0, 4.0),
        lid.with_place(at(1.0, 2.0, 30.0)).unwrap(),
    ]
}

/// The places stay, and each mate is one of the losses
#[track_caller]
fn frozen(mated: &Mated, reasons: &[&str]) {
    let design = design_of(mated);
    let (lost, model) = losses(&design);
    assert_eq!(lost.len(), reasons.len(), "{lost:#?}");
    for (own, reason) in lost.iter().zip(reasons) {
        assert_eq!(own.what, IntentKind::Mates, "{own:?}");
        assert!(own.why.contains(reason), "{own:?} has no {reason:?}");
    }
    assert!(model.mates().is_empty());
    same(&model.rebuild().unwrap(), &design);
}

#[test]
fn seats_without_a_name_are_losses() {
    let [plate, lid] = plate_and_lid();
    let named = seat(&lid, face("lid").start());
    let solid = |part: &Part| part.bodies()[0].solid().clone();
    let top = solid(&plate)
        .find_face(&faces().facing(Direction::Z))
        .unwrap();
    let flat = Plane::facing(at(0.0, 0.0, 2.0), Direction::Z).unwrap();
    let front = Plane::facing(at(0.0, -10.0, 0.0), -Direction::Y).unwrap();
    let rim = edges().along(Direction::X).on_plane(flat).on_plane(front);
    let rim = solid(&plate).find_edge(&rim).unwrap();
    let line = Axis::from(Direction::X);
    let side = Mate::distance(
        &seat(&plate, face("plate").side(1, 4)),
        &seat(&lid, face("lid").side(1, 4)),
        mm(-1.0),
    )
    .unwrap();
    let on_axis = |seat: Seat| Mate::coincident(&seat, &Seat::axis("lid", line)).unwrap();
    for (mate, kind) in [
        (
            Mate::coincident(&Seat::face(&plate, &top).unwrap(), &named).unwrap(),
            "on plate is a face without a name",
        ),
        (
            Mate::coincident(&Seat::plane("plate", flat), &named).unwrap(),
            "on plate is a plane in numbers",
        ),
        (
            Mate::distance(&Seat::point("plate", Point3::ORIGIN), &named, mm(2.0)).unwrap(),
            "on plate is a point in numbers",
        ),
        (
            on_axis(Seat::edge(&plate, &rim).unwrap()),
            "on plate is an edge",
        ),
        (
            on_axis(Seat::axis("plate", line)),
            "on plate is an axis in numbers",
        ),
    ] {
        let mated = group("all", &[&plate, &lid]).mated(&["plate"], &[side.clone(), mate]);
        let reasons = ["the model needs all mates of an assembly", kind];
        frozen(&mated.unwrap(), &reasons);
    }
}

fn on_top(plate: &Part, lid: &Part) -> Mate {
    let [stays, moves] = [plate, lid].map(|part| part.name().to_string());
    Mate::coincident(
        &seat(plate, face(&stays).end()),
        &seat(lid, face(&moves).start()),
    )
    .unwrap()
}

#[test]
fn groups_that_move_as_one_are_losses() {
    let [plate, lid] = plate_and_lid();
    let knob = block("knob", 4.0, 4.0, 4.0)
        .with_place(at(1.0, 2.0, 33.0))
        .unwrap();
    let cover = RigidGroup::of("cover", [&lid, &knob], []).unwrap();
    let tree = group("all", &[&plate]).with_rigid_group(&cover).unwrap();
    let mated = tree.mated(&["plate"], &[on_top(&plate, &lid)]).unwrap();
    let carried = [
        "rigid group cover",
        "part lid: it moves along with cover",
        "part knob: it moves along with cover",
        "coincident mate of plate and lid",
    ];
    frozen(&mated, &carried);
    let bound = design_of(&mated)
        .with_rigid_group(&mated.assembly().rigid_group("cover").unwrap())
        .unwrap();
    assert_eq!(losses(&bound).0.len(), carried.len() + 1);

    let on_lid = Assembly::of(&lid)
        .unwrap()
        .with(Assembly::of(&block("knob", 4.0, 4.0, 4.0)).unwrap())
        .unwrap();
    let tree = group("all", &[&plate]).with(on_lid).unwrap();
    let mated = tree.mated(&["plate"], &[on_top(&plate, &lid)]).unwrap();
    frozen(
        &mated,
        &[
            "part knob: it moves along with lid",
            "coincident mate of plate and lid",
        ],
    );
}

#[test]
fn mates_that_nobody_gave_to_the_design_are_losses() {
    let [plate, lid] = plate_and_lid();
    let tree = group("all", &[&plate, &lid]);
    let first = tree.mated(&["plate"], &[on_top(&plate, &lid)]).unwrap();
    let parts = first.assembly().parts().unwrap();
    let printer = Printer::unmeasured();
    let without = Design::new(&printer, parts.clone(), vec![], vec![]).unwrap();
    let (lost, model) = losses(&without);
    assert_eq!(lost.len(), 1, "{lost:#?}");
    let own = ItemId::Occurrence(model.occurrence_id(&key("lid")).unwrap());
    assert_eq!((lost[0].of, lost[0].what), (own, IntentKind::Mates));
    assert!(lost[0].why.contains("Design::with_assembly"));
    same(&model.rebuild().unwrap(), &without);

    // somebody who chooses the place again needs no mates for it
    let lid_place = first.assembly().place_of("lid").unwrap();
    let chosen = vec![parts[0].clone(), parts[1].with_place(lid_place).unwrap()];
    complete(&Design::new(&printer, chosen, vec![], vec![]).unwrap());

    // a second solution starts from the places of the first one
    let side = Mate::coincident(
        &seat(&plate, face("plate").side(0, 4)),
        &seat(&lid, face("lid").side(0, 4)),
    )
    .unwrap();
    let again = first.assembly().mated(&["plate"], &[side]).unwrap();
    let design = design_of(&again);
    let (lost, model) = losses(&design);
    assert_eq!(lost.len(), 1, "{lost:#?}");
    assert!(lost[0].why.contains("other mates had placed it before"));
    assert_eq!(model.mates().len(), 1);
    same(&model.rebuild().unwrap(), &design);
}

#[test]
fn a_seat_from_another_shape_of_a_part_is_a_loss() {
    let [plate, lid] = plate_and_lid();
    let taller = block("plate", 20.0, 20.0, 9.0);
    let mated = group("all", &[&plate, &lid]).mated(&["plate"], &[on_top(&taller, &lid)]);
    frozen(
        &mated.unwrap(),
        &["from a part of that name with another shape"],
    );
}

#[test]
fn a_design_takes_the_mates_of_its_own_parts() {
    let [plate, lid] = plate_and_lid();
    let mated = group("all", &[&plate, &lid])
        .mated(&["plate"], &[on_top(&plate, &lid)])
        .unwrap();
    let design =
        |parts: Vec<Part>| Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap();
    let parts = mated.assembly().parts().unwrap();
    for (parts, code) in [
        (vec![plate.clone()], FaultCode::UnknownPart),
        (vec![plate.clone(), lid], FaultCode::WrongSolid),
        (
            vec![block("plate", 21.0, 20.0, 4.0), parts[1].clone()],
            FaultCode::WrongSolid,
        ),
    ] {
        let fault = design(parts).with_assembly(&mated).unwrap_err();
        assert_eq!(fault.code, code, "{fault}");
    }
    let whole = design(parts.clone()).with_assembly(&mated).unwrap();
    assert_ne!(whole.digest(), design(parts).digest());
    let fault = whole.with_assembly(&mated).unwrap_err();
    assert_eq!(fault.code, FaultCode::BadOptions);
}

#[test]
fn a_named_seat_needs_one_face() {
    let [plate, _] = plate_and_lid();
    let fault = Seat::named_face(&plate, &face("lid").end()).unwrap_err();
    assert_eq!(
        (fault.code, &*fault.subject),
        (FaultCode::UnknownFaceName, "part plate")
    );
    let body = |name: &str, x: f64| {
        let solid = Solid::block(mm(2.0), mm(2.0), mm(2.0), at(x, 0.0, 0.0)).unwrap();
        Body::new(name, &solid.named("cube").unwrap(), None).unwrap()
    };
    let twins = Part::of_bodies("twins", vec![body("one", 0.0), body("two", 5.0)]).unwrap();
    let fault = Seat::named_face(&twins, &face("cube").end()).unwrap_err();
    assert_eq!(fault.code, FaultCode::BadMate, "{fault}");
}

fn scoped(name: &str) -> (ParamScope, Dim<Length>, Dim<Angle>) {
    let mut scope = ParamScope::new();
    let gap = scope.declare(name, mm(3.0), mm(1.0)..=mm(9.0)).unwrap();
    let turn = scope
        .declare("turn", degrees(5.0), degrees(1.0)..=degrees(90.0))
        .unwrap();
    (scope, gap.dim(), turn.dim())
}

#[test]
fn parameters_of_another_scope_are_refused_in_mates() {
    let [plate, lid] = plate_and_lid();
    let (stays, moves) = (
        seat(&plate, face("plate").end()),
        seat(&lid, face("lid").start()),
    );
    let (scope, gap, turn) = scoped("gap");
    let (other, far, tilt) = scoped("far");
    for mixed in [
        Mate::distance_dim(&stays, &moves, &gap + &far),
        Mate::angle_dim(&stays, &moves, &turn + &tilt),
    ] {
        let fault = mixed.unwrap_err();
        assert_eq!(fault.code, FaultCode::BadOptions);
        assert_eq!(fault.subject, "mate of plate and lid");
    }

    let tree = group("all", &[&plate, &lid]);
    let near = Mate::distance_dim(&stays, &moves, &gap).unwrap();
    let leaning = Mate::angle_dim(&stays, &moves, 180.0 / 5.0 * &tilt).unwrap();
    let fault = tree
        .mated(&["plate"], &[near.clone(), leaning])
        .unwrap_err();
    assert_eq!(
        (fault.code, &*fault.subject),
        (FaultCode::BadOptions, "mates")
    );

    let mated = tree.mated(&["plate"], std::slice::from_ref(&near)).unwrap();
    let design = design_of(&mated);
    let fault = design.clone().with_parameters(&other).unwrap_err();
    assert_eq!(
        (fault.code, &*fault.subject),
        (FaultCode::BadOptions, "mates")
    );
    let error = design.to_parametric().unwrap_err();
    assert!(matches!(
        error,
        ParametricError::Scope(ScopeError::Unattached)
    ));
    let parts = mated.assembly().parts().unwrap();
    let foreign = Design::new(&Printer::unmeasured(), parts, vec![], vec![])
        .unwrap()
        .with_parameters(&other)
        .unwrap();
    let fault = foreign.with_assembly(&mated).unwrap_err();
    assert_eq!(
        (fault.code, &*fault.subject),
        (FaultCode::BadOptions, "mates")
    );
    complete(&design.with_parameters(&scope).unwrap());

    // a part of the other scope cannot go with the mate either
    let wide = Solid::block_dim(mm(20.0), mm(20.0), 4.0 / 3.0 * &far, Point3::ORIGIN).unwrap();
    let wide = Part::new("plate", &wide.named("plate").unwrap()).unwrap();
    let tree = group("all", &[&wide, &lid]);
    let fault = tree.mated(&["plate"], &[near]).unwrap_err();
    assert_eq!(
        (fault.code, &*fault.subject),
        (FaultCode::BadOptions, "mates")
    );
}

/// A tray of three bodies whose sizes share their parameters
fn tray(width: f64, wall: f64, filament: Option<&Filament>) -> Design {
    let mut scope = ParamScope::new();
    let width = scope
        .declare("width", mm(width), mm(20.0)..=mm(90.0))
        .unwrap();
    let wall = scope.declare("wall", mm(wall), mm(1.0)..=mm(6.0)).unwrap();
    let floor = Solid::block_dim(&width, mm(30.0), &wall, (ZERO, ZERO, &wall / 2.0))
        .unwrap()
        .named("slab")
        .unwrap();
    let drain = Drill::through_dim((&width / 4.0, ZERO, &wall), -Direction::Z, &wall / 2.0);
    let floor = floor.drill_dim(drain).unwrap();
    let side = |name: &str, sign: f64| {
        let middle = (sign * (&width + &wall) / 2.0, ZERO, mm(10.0));
        let solid = Solid::block_dim(&wall, mm(30.0), mm(20.0), middle).unwrap();
        Body::new(name, &solid.named("slab").unwrap(), filament).unwrap()
    };
    let bodies = vec![
        Body::new("floor", &floor, None).unwrap(),
        side("left-side", -1.0),
        side("right-side", 1.0),
    ];
    let tray = Part::of_bodies("tray", bodies)
        .unwrap()
        .with_place(Move::turn(degrees(33.0), Direction::Y).then(at(5.0, 6.0, 7.0)))
        .unwrap();
    let requirements = vec![
        Requirement::fits_in(&tray, at(80.0, 40.0, 40.0)).unwrap(),
        Requirement::volume_at_most(&tray, Volume::mm3(9000.0)).unwrap(),
    ];
    Design::new(&Printer::unmeasured(), vec![tray], vec![], requirements)
        .unwrap()
        .with_parameters(&scope)
        .unwrap()
}

#[test]
fn every_body_of_a_part_follows_the_shared_parameters() {
    let design = tray(50.0, 2.0, None);
    let model = complete(&design);
    let names: Vec<&str> = model.parts()[0].body_names().map(Key::as_str).collect();
    assert_eq!(names, ["floor", "left_side", "right_side"]);
    let rebuilt = model.rebuild().unwrap();
    same(&rebuilt, &design);
    assert!(all_measured(rebuilt.model()));
    for (width, wall) in [(70.0, 2.0), (50.0, 5.5), (21.0, 1.0), (88.0, 6.0)] {
        let next = model
            .with_parameter(&key("width"), Formula::mm(width))
            .unwrap()
            .with_parameter(&key("wall"), Formula::mm(wall))
            .unwrap();
        let fresh = tray(width, wall, None);
        let rebuilt = next.rebuild().unwrap();
        same(&rebuilt, &fresh);
        let is_met = |name: &str| rebuilt.model().status(&key(name)).unwrap() == &Status::Measured;
        assert_eq!(is_met("tray_fits_in_x"), width + 2.0 * wall <= 80.0);
        let volume = fresh.parts()[0].volume();
        assert_eq!(
            is_met("tray_volume_at_most"),
            volume <= Volume::mm3(9000.0),
            "{volume}"
        );
    }
    let steps: Vec<String> = model
        .affected_by(&key("width"))
        .unwrap()
        .features
        .iter()
        .map(|(_, body, step)| format!("{body}.{step}"))
        .collect();
    assert_eq!(
        steps,
        [
            "floor.slab",
            "floor.step_1",
            "left_side.slab",
            "right_side.slab"
        ]
    );
}

#[test]
fn what_a_body_has_beside_its_shape_is_a_loss() {
    let red = Filament::new(1, "PLA", Color::rgb(200, 1, 2)).unwrap();
    let design = tray(50.0, 2.0, Some(&red));
    let (lost, model) = losses(&design);
    let body = |name: &str| ItemId::Body(model.body_id(&key("tray"), &key(name)).unwrap());
    let found: Vec<(ItemId, &str)> = lost.iter().map(|own| (own.of, &*own.why)).collect();
    assert_eq!(
        found,
        [
            (
                body("left_side"),
                "part tray, body left-side: the model has no filament for it"
            ),
            (
                body("right_side"),
                "part tray, body right-side: the model has no filament for it"
            ),
        ]
    );
    same(&model.rebuild().unwrap(), &design);

    let pair = |second: &Solid| {
        let first = block("one", 5.0, 5.0, 5.0).bodies()[0].solid().clone();
        let bodies = vec![
            Body::new("one", &first, None).unwrap(),
            Body::new("two", second, None).unwrap(),
        ];
        Part::of_bodies("pair", bodies).unwrap()
    };
    let cube = Solid::block(mm(3.0), mm(3.0), mm(3.0), at(20.0, 0.0, 0.0)).unwrap();
    let chosen = pair(&cube).with_plate(2).unwrap();
    let chosen = Design::new(&Printer::unmeasured(), vec![chosen], vec![], vec![]).unwrap();
    let (lost, model) = losses(&chosen);
    let whole = ItemId::Occurrence(model.occurrence_id(&key("pair")).unwrap());
    assert_eq!(lost.len(), 1, "{lost:#?}");
    assert_eq!(
        (lost[0].of, &*lost[0].why),
        (whole, "part pair: the model has no option `plate`")
    );

    // a part never comes without one of its bodies
    let ball = Solid::sphere(mm(3.0), at(20.0, 0.0, 0.0))
        .unwrap()
        .simplified()
        .unwrap();
    let round = Requirement::volume_at_most(&pair(&ball), Volume::mm3(900.0)).unwrap();
    let parts = vec![pair(&ball), block("other", 5.0, 5.0, 5.0)];
    let mixed = Design::new(&Printer::unmeasured(), parts, vec![], vec![round]).unwrap();
    let (lost, model) = losses(&mixed);
    assert_eq!(lost.len(), 2, "{lost:#?}");
    assert!(lost[0].why.contains("part pair, body two: "), "{lost:?}");
    assert_eq!(model.parts().len(), 1);
    assert!(model.requirement_id(&key("pair_volume_at_most")).is_some());
}

#[test]
fn mates_need_parts_that_the_model_has_in_one_body() {
    let [plate, _] = plate_and_lid();
    let named = |name: &str, x: f64| {
        let solid = Solid::block(mm(3.0), mm(3.0), mm(3.0), at(x, 0.0, 9.0)).unwrap();
        Body::new(name, &solid.named(name).unwrap(), None).unwrap()
    };
    let pair = Part::of_bodies("pair", vec![named("one", 0.0), named("two", 3.0)]).unwrap();
    let sits = Mate::coincident(
        &seat(&plate, face("plate").end()),
        &seat(&pair, face("two").start()),
    )
    .unwrap();
    let mated = group("all", &[&plate, &pair]).mated(&["plate"], &[sits]);
    frozen(&mated.unwrap(), &["pair has 2 bodies"]);

    let ball = Solid::sphere(mm(3.0), at(0.0, 0.0, 9.0))
        .unwrap()
        .simplified()
        .unwrap();
    let foot = Solid::block(mm(9.0), mm(9.0), mm(9.0), at(0.0, 0.0, 4.5)).unwrap();
    let knob = foot.named("knob").unwrap().join(&ball).unwrap();
    let knob = Part::new("knob", &knob).unwrap();
    let mated = group("all", &[&plate, &knob]).mated(&["plate"], &[on_top(&plate, &knob)]);
    let (lost, model) = losses(&design_of(&mated.unwrap()));
    assert_eq!(lost.len(), 2, "{lost:#?}");
    assert_eq!(lost[0].what, IntentKind::Features);
    assert!(lost[1].why.contains("the part knob is not in the model"));
    assert_eq!(model.parts().len(), 1);
}

#[test]
fn a_name_of_two_features_finds_no_seat() {
    let [plate, lid] = plate_and_lid();
    let base = plate.bodies()[0].solid().clone();
    let slot = |x: f64| {
        let slot = Solid::block(mm(2.0), mm(2.0), mm(6.0), at(x, 0.0, 4.0)).unwrap();
        slot.named("slot").unwrap()
    };
    let slots = base.cut_all(&[slot(-5.0), slot(5.0)]).unwrap();
    let twice = Part::new("plate", &slots).unwrap();
    // the floors of both slots are in one plane
    let mate = Mate::coincident(
        &seat(&twice, face("slot").start()),
        &seat(&lid, face("lid").start()),
    )
    .unwrap();
    let mated = group("all", &[&twice, &lid])
        .mated(&["plate"], &[mate])
        .unwrap();
    let (lost, model) = losses(&design_of(&mated));
    assert!(
        lost.iter()
            .any(|own| own.why.contains("refers to more than one feature")),
        "{lost:#?}"
    );
    assert!(model.mates().is_empty());
}

/// The limits on volume that a check of the design itself finds broken
fn volumes_refused(design: &Design) -> Vec<String> {
    let Err(refused) = design.clone().verify(&Exceptions::none()) else {
        return Vec::new();
    };
    let open = refused.report.open().map(|own| own.id());
    open.filter(|id| id.starts_with("volume-")).collect()
}

#[test]
fn volume_of_printed_bodies_is_judged_like_in_a_check_of_the_design() {
    let build = |height: f64| {
        let mut scope = ParamScope::new();
        let height = scope
            .declare("height", mm(height), mm(2.0)..=mm(9.0))
            .unwrap();
        let body = |name: &str, side: f64| {
            let middle = (ZERO, ZERO, side * &height / 2.0);
            let solid = Solid::block_dim(mm(10.0), mm(10.0), &height, middle).unwrap();
            Body::new(name, &solid, None).unwrap()
        };
        let pair = Part::of_bodies("pair", vec![body("low", -1.0), body("high", 1.0)]).unwrap();
        let limits = vec![
            Requirement::volume_at_most(&pair, Volume::mm3(900.0)).unwrap(),
            Requirement::volume_at_least(&pair, Volume::mm3(700.0)).unwrap(),
        ];
        Design::new(&Printer::unmeasured(), vec![pair], vec![], limits)
            .unwrap()
            .with_parameters(&scope)
            .unwrap()
    };
    let model = complete(&build(4.0));
    for (height, broken) in [
        (4.0, None),
        (5.0, Some("volume-at-most:pair")),
        (3.0, Some("volume-at-least:pair")),
    ] {
        let fresh = build(height);
        assert_eq!(volumes_refused(&fresh), Vec::from_iter(broken));
        let next = model.with_parameter(&key("height"), Formula::mm(height));
        let rebuilt = next.unwrap().rebuild().unwrap();
        same(&rebuilt, &fresh);
        for (name, id) in [
            ("pair_volume_at_most", "volume-at-most:pair"),
            ("pair_volume_at_least", "volume-at-least:pair"),
        ] {
            let status = rebuilt.model().status(&key(name)).unwrap();
            if broken == Some(id) {
                assert!(matches!(status, Status::Failed { .. }), "{status:?}");
            } else {
                assert_eq!(status, &Status::Measured, "{name} at {height}");
            }
        }
    }
}

#[test]
fn volume_that_bought_bodies_share_leaves_the_limits_on_it_open() {
    let build = |depth: f64| {
        let mut scope = ParamScope::new();
        let depth = scope
            .declare("depth", mm(depth), mm(2.0)..=mm(9.0))
            .unwrap();
        let body = |name: &str, solid: Solid| Body::new(name, &solid, None).unwrap();
        let outer = Solid::block(mm(10.0), mm(10.0), mm(10.0), Point3::ORIGIN).unwrap();
        let inner = Solid::block_dim(mm(5.0), mm(5.0), &depth, Point3::ORIGIN).unwrap();
        let single = Part::new("single", &inner).unwrap();
        let single = single.with_place(at(30.0, 0.0, 0.0)).unwrap();
        let single = single.as_reference().unwrap();
        let nested = vec![body("outer", outer), body("inner", inner)];
        let nested = Part::of_bodies("nested", nested).unwrap();
        let nested = nested.as_reference().unwrap();
        let mut limits = vec![Requirement::fits_in(&nested, at(11.0, 11.0, 11.0)).unwrap()];
        for part in [&nested, &single] {
            limits.push(Requirement::volume_at_least(part, Volume::mm3(1050.0)).unwrap());
            limits.push(Requirement::volume_at_most(part, Volume::mm3(1050.0)).unwrap());
        }
        let stand = block("stand", 9.0, 9.0, 9.0);
        let stand = stand.with_place(at(60.0, 0.0, 0.0)).unwrap();
        let parts = vec![nested, single, stand];
        Design::new(&Printer::unmeasured(), parts, vec![], limits)
            .unwrap()
            .with_parameters(&scope)
            .unwrap()
    };
    // a check of the design counts the shared room once, and finds too little
    let design = build(5.0);
    assert_eq!(
        volumes_refused(&design),
        ["volume-at-least:nested", "volume-at-least:single"]
    );

    let open = ["nested_volume_at_least", "nested_volume_at_most"];
    let (lost, model) = losses(&design);
    let (roles, lost): (Vec<_>, Vec<_>) = lost
        .into_iter()
        .partition(|own| own.why.contains("nobody prints it"));
    assert_eq!((roles.len(), lost.len()), (2, open.len()), "{lost:#?}");
    for (own, name) in lost.iter().zip(open) {
        let of = ItemId::Requirement(model.requirement_id(&key(name)).unwrap());
        assert_eq!((own.of, own.what), (of, IntentKind::Requirements));
        assert!(own.why.contains("its 2 bodies can share"), "{own:?}");
    }
    for depth in [5.0, 8.0] {
        let next = model.with_parameter(&key("depth"), Formula::mm(depth));
        let rebuilt = next.unwrap().rebuild().unwrap();
        same(&rebuilt, &build(depth));
        let sum = rebuilt.part(&key("nested")).unwrap().volume();
        assert!((sum - 1000.0 - 25.0 * depth).abs() < 1e-9, "{sum}");
        let status = |name: &str| rebuilt.model().status(&key(name)).unwrap();
        for name in open {
            assert_eq!(status(name), &Status::Unchecked, "{name}");
        }
        assert_eq!(status("nested_fits_in_x"), &Status::Measured);
        assert_eq!(status("single_volume_at_most"), &Status::Measured);
        let least = status("single_volume_at_least");
        assert!(matches!(least, Status::Failed { .. }), "{least:?}");
    }
}

/// The only loss of a design is that it lacks the mates that placed these
#[track_caller]
fn lacks_mates(design: &Design, names: &[&str]) {
    let (lost, model) = losses(design);
    assert_eq!(lost.len(), names.len(), "{lost:#?}");
    for (own, name) in lost.iter().zip(names) {
        let of = ItemId::Occurrence(model.occurrence_id(&key(name)).unwrap());
        assert_eq!((own.of, own.what), (of, IntentKind::Mates), "{own:?}");
        assert!(own.why.contains("Design::with_assembly"), "{own:?}");
    }
    same(&model.rebuild().unwrap(), design);
}

#[test]
fn mates_of_another_assembly_do_not_stand_in_for_those_of_a_part() {
    let [plate, lid] = plate_and_lid();
    let mut scope = ParamScope::new();
    let gap = scope.declare("gap", mm(3.0), mm(1.0)..=mm(9.0)).unwrap();
    let above = Mate::distance_dim(
        &seat(&plate, face("plate").end()),
        &seat(&lid, face("lid").start()),
        &gap,
    )
    .unwrap();
    let first = group("first", &[&plate, &lid])
        .mated(&["plate"], &[above])
        .unwrap();
    let there = first.assembly().place_of("lid").unwrap();
    let copy = lid.with_place(there).unwrap();
    let knob = block("knob", 4.0, 4.0, 4.0)
        .with_place(at(1.0, 2.0, 40.0))
        .unwrap();
    let second = group("second", &[&copy, &knob])
        .mated(&["lid"], &[on_top(&copy, &knob)])
        .unwrap();
    let moved = first.assembly().parts().unwrap().remove(1);
    let knob = second.assembly().parts().unwrap().remove(1);
    let design = |lid: &Part, mated: &Mated| {
        let parts = vec![lid.clone(), knob.clone()];
        Design::new(&Printer::unmeasured(), parts, vec![], vec![])
            .unwrap()
            .with_assembly(mated)
            .unwrap()
    };
    lacks_mates(&design(&moved, &second), &["lid"]);
    let model = complete(&design(&copy, &second));
    assert_eq!(model.mates().len(), 1);

    // the same mates solved anew are those of another assembly, and a clone has the same ones
    let again = group("second", &[&copy, &knob_at_start()])
        .mated(&["lid"], &[on_top(&copy, &knob_at_start())])
        .unwrap();
    lacks_mates(&design(&copy, &again), &["knob"]);
    complete(&design(&copy, &second.clone()));
    complete(&design_of(&first).with_parameters(&scope).unwrap());
}

fn knob_at_start() -> Part {
    let knob = block("knob", 4.0, 4.0, 4.0);
    knob.with_place(at(1.0, 2.0, 40.0)).unwrap()
}

#[test]
fn parts_of_a_group_know_that_mates_placed_it() {
    let [plate, lid] = plate_and_lid();
    let knob = knob_at_start();
    let pin = block("pin", 1.0, 1.0, 1.0);
    let handle = RigidGroup::of("handle", [&knob, &pin], []).unwrap();
    let cover = RigidGroup::of("cover", [&lid], [&handle]).unwrap();
    let base = RigidGroup::of("base", [&plate], []).unwrap();
    let mated = Assembly::group("all")
        .unwrap()
        .with_rigid_group(&base)
        .unwrap()
        .with_rigid_group(&cover)
        .unwrap()
        .mated(&["plate"], &[on_top(&plate, &lid)])
        .unwrap();
    let design = |group: &RigidGroup| {
        let parts = group.parts().unwrap();
        Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap()
    };
    let find = |name: &str| mated.assembly().rigid_group(name).unwrap();
    let all = ["lid", "knob", "pin"];
    lacks_mates(&design(&find("cover")), &all);
    lacks_mates(&design(&find("handle")), &["knob", "pin"]);
    complete(&design(&find("base")));

    // a move from there still depends on the mates
    let moved = find("cover").moved(at(1.0, 0.0, 0.0)).unwrap();
    lacks_mates(&design(&moved), &all);
    let within = RigidGroup::of("within", [&plate], [&find("cover")]).unwrap();
    lacks_mates(&design(&within), &all);
    let tree = within.to_assembly().unwrap();
    lacks_mates(
        &design(&tree.rigid_group("handle").unwrap()),
        &["knob", "pin"],
    );
    let parts = tree.parts().unwrap();
    let loose = Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap();
    lacks_mates(&loose, &all);

    // somebody who chooses the place again needs no mates for it
    let place = find("cover").place();
    complete(&design(&find("cover").with_place(place).unwrap()));
}

#[test]
fn a_part_that_joins_a_placed_group_is_not_one_of_the_mates() {
    let [plate, lid] = plate_and_lid();
    let cover = RigidGroup::of("cover", [&lid], []).unwrap();
    let mated = group("all", &[&plate])
        .with_rigid_group(&cover)
        .unwrap()
        .mated(&["plate"], &[on_top(&plate, &lid)])
        .unwrap();
    let cover = mated.assembly().rigid_group("cover").unwrap();
    let solved = [
        "rigid group cover",
        "part lid: it moves along with cover",
        "coincident mate of plate and lid",
    ];
    frozen(&mated, &solved);

    let latch = block("latch", 2.0, 2.0, 2.0)
        .with_place(at(1.0, 14.0, 30.0))
        .unwrap();
    // the mates took the cover down by 27 mm, so this lands on the plate that they hold there
    let plate_too = plate.with_place(at(0.0, 0.0, 27.0)).unwrap();
    for (joins, other) in [(&latch, Some(&plate)), (&plate_too, None)] {
        let name = joins.name().as_str();
        let parts = cover.clone().with_part(joins).unwrap().parts().unwrap();
        let parts = other.into_iter().cloned().chain(parts).collect();
        let without = Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap();
        lacks_mates(&without, &["lid", name]);

        let with = without.with_assembly(&mated).unwrap();
        let (lost, model) = losses(&with);
        assert_eq!(lost.len(), solved.len() + 1, "{lost:#?}");
        for (own, reason) in lost.iter().zip(solved) {
            assert!(own.why.contains(reason), "{own:?} has no {reason:?}");
        }
        let own = &lost[solved.len()];
        let of = ItemId::Occurrence(model.occurrence_id(&key(name)).unwrap());
        assert_eq!((own.of, own.what), (of, IntentKind::Mates));
        assert!(own.why.contains("Design::with_assembly"), "{own:?}");
        same(&model.rebuild().unwrap(), &with);
    }
}
