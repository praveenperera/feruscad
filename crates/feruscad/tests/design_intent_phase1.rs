//! What survives when the stock or a hole changes

use std::f64::consts::PI;
use std::io::{Cursor, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use feruscad::{
    Budget, ConstructionNode, DepthPolicy, Design, Direction, Drill, DrillHead, DrillRecord,
    Exceptions, FaultCode, FcstdForm, FeatureKind, FileUnit, MeshFile, Move, Origin, Part, Point3,
    Printer, ReferenceChange, Requirement, Solid, Supports, Volume, degrees, edges, faces,
    features, mm, write_fcstd, write_history, write_stl_text,
};
use zip::ZipArchive;

fn plate() -> Solid {
    Solid::block(mm(60.), mm(40.), mm(10.), Point3::ORIGIN).unwrap()
}

fn top(x: f64) -> Point3 {
    Point3::new(mm(x), mm(0.), mm(5.))
}

fn through(x: f64) -> Drill {
    Drill::through(top(x), -Direction::Z, mm(3.))
}

fn blind(depth: f64) -> Drill {
    Drill::blind(top(10.), -Direction::Z, mm(3.), mm(depth))
}

fn record(solid: &Solid) -> &DrillRecord {
    let ConstructionNode::Replayable(drill) = solid.construction() else {
        panic!("expected a replayable drill");
    };
    drill
}

fn resized(s: &Solid, r: f64) -> Solid {
    let feature = s.find_feature(&features().holes()).unwrap();
    s.resize_feature(&feature, mm(r)).unwrap()
}

fn design(s: &Solid) -> Design {
    let part = Part::new("plate", s).unwrap();
    Design::new(&Printer::unmeasured(), vec![part], vec![], vec![]).unwrap()
}

fn cylinder_radii(bytes: &[u8]) -> Vec<f64> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(xml.contains("Part::Cut") && xml.contains("Part::Cylinder"));
    xml.split("name=\"Radius\"")
        .skip(1)
        .map(|property| {
            let value = property.split("</Property>").next().unwrap();
            value
                .split("value=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect()
}

#[test]
fn replay_preserves_depth_policy_and_editable_tools() {
    for (drill, policy, depth) in [
        (through(10.), DepthPolicy::Through, 16.),
        (blind(5.), DepthPolicy::Blind(mm(5.)), 5.),
        (blind(10.), DepthPolicy::Blind(mm(10.)), 10.),
    ] {
        let original = plate().drill(drill).unwrap();
        let id = record(&original).id;
        let wide = resized(&original, 4.5);
        let thick = wide.with_plate_thickness(mm(16.)).unwrap();
        for s in [&wide, &thick] {
            let d = record(s);
            assert_eq!(d.origin, Origin::Authored);
            assert_eq!((d.id, d.radius, d.depth), (id, mm(4.5), policy));
            assert_eq!(
                s.construction().reference(),
                Some(ReferenceChange::Preserved(id))
            );
            assert!(matches!(
                s.construction().parent(),
                Some(ConstructionNode::Block(_))
            ));
            let file = write_fcstd("plate", s).unwrap();
            let body = &file.bodies()[0];
            assert_eq!((body.form(), body.features), (FcstdForm::Parametric, 3));
            assert_eq!(cylinder_radii(file.bytes()), [4.5]);
            let history = write_history("plate", s).unwrap();
            let cut = history.graph().parts[0].features.last().unwrap();
            let depth_note = cut.note.as_deref().unwrap();
            assert_eq!(
                depth_note.contains("through all of the part"),
                policy == DepthPolicy::Through
            );
        }
        assert_eq!(record(&thick).axis.through.z, mm(8.));
        let hole = thick.find_feature(&features().holes()).unwrap();
        assert_eq!(hole.goes_through(), Some(policy == DepthPolicy::Through));
        assert_eq!(hole.radius(), Some(mm(4.5)));
        let FeatureKind::Hole { depth: length, .. } = hole.kind() else {
            unreachable!()
        };
        assert!((length.in_mm() - depth).abs() < 1e-8);
        let exact = 60. * 40. * 16. - PI * 4.5 * 4.5 * depth;
        assert_eq!(thick.exact_drilled_volume().unwrap().in_mm3(), exact);
        assert!((thick.volume().in_mm3() - exact).abs() < 5.);
    }
}

#[test]
fn headed_holes_keep_the_seat_on_the_new_face() {
    for (drill, head) in [
        (
            through(10.).counterbored(mm(6.), mm(2.)),
            DrillHead::Counterbore {
                radius: mm(6.),
                depth: mm(2.),
            },
        ),
        (
            through(10.).countersunk(mm(6.), degrees(90.)),
            DrillHead::Countersink {
                radius: mm(6.),
                angle: degrees(90.),
            },
        ),
    ] {
        let cut = plate().drill(drill).unwrap();
        let wide = resized(&cut, 4.5);
        let thick = wide.with_plate_thickness(mm(16.)).unwrap();
        assert_eq!(record(&thick).id, record(&cut).id);
        assert_eq!(record(&thick).head, head);
        assert_eq!(
            thick.find_feature(&features().holes()).unwrap().radius(),
            Some(mm(4.5))
        );
        assert_eq!(
            write_fcstd("plate", &thick).unwrap().bodies()[0].form(),
            FcstdForm::Parametric
        );
        assert_eq!(thick.exact_drilled_volume(), None);
    }
}

#[test]
fn equal_radii_do_not_link_independent_drills() {
    let first = plate().drill(through(10.)).unwrap();
    let both = first.drill(through(-10.)).unwrap();
    let id = record(&first).id;
    assert_ne!(record(&both).id, id);
    let hole = both
        .find_features(&features().holes())
        .unwrap()
        .into_iter()
        .find(|f| f.at().x == mm(10.))
        .unwrap();
    let edited = both.resize_feature(&hole, mm(4.5)).unwrap();
    let file = write_fcstd("two", &edited).unwrap();
    assert_eq!(file.bodies()[0].form(), FcstdForm::Parametric);
    assert_eq!(cylinder_radii(file.bytes()), [4.5, 3.]);
    assert_eq!(edited.find_features(&features().holes()).unwrap().len(), 2);
    let thick = edited.with_plate_thickness(mm(16.)).unwrap();
    assert_eq!(record(&thick).id, record(&both).id);
    assert_eq!(record(&thick).radius, mm(3.));
    assert_eq!(
        thick.construction().parent().unwrap().reference(),
        Some(ReferenceChange::Preserved(id))
    );
    let changed = thick
        .find_feature(&features().holes().with_radius(mm(4.5)))
        .unwrap();
    assert_eq!(changed.at().x, mm(10.));
    assert_eq!(
        thick
            .find_feature(&features().holes().with_radius(mm(3.)))
            .unwrap()
            .at()
            .x,
        mm(-10.)
    );
}

#[test]
fn opaque_edits_keep_the_source_and_stop_rebuild() {
    let cut = plate().drill(through(10.)).unwrap();
    let hole = cut.find_feature(&features().holes()).unwrap();
    let moved = cut.move_feature(&hole, (mm(-10.), mm(0.), mm(0.))).unwrap();
    let top = cut.find_face(&faces().facing(Direction::Z)).unwrap();
    let pushed = cut.push_faces(&top, mm(2.)).unwrap();
    for s in [&moved, &pushed] {
        let ConstructionNode::Opaque(edit) = s.construction() else {
            panic!("missing edit")
        };
        assert!(!edit.reason.is_empty());
        assert_eq!(edit.parent.reference(), cut.construction().reference());
        assert_eq!(
            s.construction().reference(),
            Some(ReferenceChange::Unresolved)
        );
        assert_eq!(
            s.with_plate_thickness(mm(16.)).unwrap_err().code,
            FaultCode::BadOptions
        );
    }
    let wider = resized(&moved, 4.5);
    assert!(matches!(
        wider.construction().parent(),
        Some(ConstructionNode::Opaque(_))
    ));
    assert_eq!(
        write_fcstd("plate", &wider).unwrap().bodies()[0].form(),
        FcstdForm::Fixed
    );
}

#[test]
fn resizing_one_exit_of_a_split_drill_does_not_edit_the_other() {
    let stock = plate()
        .join(&plate().moved((mm(0.), mm(0.), mm(15.))).unwrap())
        .unwrap();
    let both = stock.drill(through(10.)).unwrap();
    let holes = both.find_features(&features().holes()).unwrap();
    assert_eq!(holes.len(), 2);
    let edited = both.resize_feature(&holes[0], mm(4.5)).unwrap();
    let ConstructionNode::Opaque(edit) = edited.construction() else {
        panic!("ambiguous drill")
    };
    assert_eq!(edit.parent.reference(), both.construction().reference());
    assert_eq!(
        edited
            .find_feature(&features().holes().with_radius(mm(3.)))
            .unwrap()
            .at(),
        holes[1].at()
    );
}

#[test]
fn shrinking_a_hole_cannot_restore_a_removed_seat_in_the_export() {
    let seat = Drill::blind(top(10.), -Direction::Z, mm(2.), mm(3.));
    let cut = plate().drill(seat).unwrap().drill(through(10.)).unwrap();
    let narrow = resized(&cut, 1.5);
    let ConstructionNode::Opaque(edit) = narrow.construction() else {
        panic!("replaying both drills would leave a counterbore");
    };
    assert_eq!(edit.parent.reference(), cut.construction().reference());
    assert_eq!(
        write_fcstd("plate", &narrow).unwrap().bodies()[0].form(),
        FcstdForm::Fixed
    );
}

#[test]
fn verified_exports_only_the_design_it_consumed() {
    let s = plate().drill(through(10.)).unwrap();
    let old = design(&s);
    // a through tool extends 1 mm past the stock. An exactly flush cutter can triangulate
    // the bottom face differently, so match both tool extents for a byte-identical mesh
    let same_size = plate().drill(blind(11.)).unwrap();
    assert_eq!(s.kernel().points(), same_size.kernel().points());
    assert_eq!(s.kernel().corners(), same_size.kernel().corners());
    assert_eq!(old.digest(), design(&same_size).digest());
    assert_ne!(s.definition_id(), same_size.definition_id());
    assert_ne!(old.definition_id(), design(&same_size).definition_id());
    let id = old.definition_id();
    let verified = old.verify(&Exceptions::none()).unwrap();
    let wide = resized(&s, 4.5);
    let edited = design(&wide);
    assert_eq!(record(&resized(&wide, 2.5)).id, record(&s).id);
    assert_ne!(
        edited.definition_id(),
        design(&wide.with_plate_thickness(mm(16.)).unwrap()).definition_id()
    );
    assert_eq!(verified.definition_id(), id);
    assert_ne!(verified.definition_id(), edited.definition_id());
    assert_ne!(verified.report().digest, edited.digest());
    assert_eq!(
        verified.fcstd().unwrap().bodies()[0].volume,
        s.volume().in_mm3()
    );
    let checked = edited.verify(&Exceptions::none()).unwrap();
    assert_eq!(
        checked.fcstd().unwrap().bodies()[0].volume,
        wide.volume().in_mm3()
    );

    let required = |solid| {
        let part = Part::new("plate", solid).unwrap();
        let rule = Requirement::volume_at_least(&part, Volume::mm3(23500.)).unwrap();
        Design::new(&Printer::unmeasured(), vec![part], vec![], vec![rule]).unwrap()
    };
    let passed = required(&s).verify(&Exceptions::none()).unwrap();
    let refused = required(&wide).verify(&Exceptions::none()).unwrap_err();
    assert_ne!(passed.definition_id(), refused.design.definition_id());
    assert_eq!(refused.report.open().count(), 1);
}

#[test]
fn allowance_coverage_uses_the_print_axis() {
    let printer = Printer::unmeasured();
    let diameter = printer.hole(mm(3.4));
    assert_eq!(diameter, mm(3.6));
    assert_eq!(printer.hole_along(mm(3.4), -Direction::Z), Some(diameter));
    assert_eq!(printer.hole_along(mm(3.4), Direction::X), None);
    let s = plate()
        .drill(Drill::through(top(10.), -Direction::Z, diameter * 0.5))
        .unwrap();
    for (angle, expected) in [(0., false), (90., true), (180., false)] {
        assert_eq!(has_hole_note(&s, angle), expected);
    }
}

fn has_hole_note(s: &Solid, angle: f64) -> bool {
    let part = Part::new("plate", s)
        .unwrap()
        .with_supports(Supports::Everywhere)
        .unwrap()
        .with_print(Move::turn(degrees(angle), Direction::Y))
        .unwrap();
    let design = Design::new(&Printer::unmeasured(), vec![part.clone()], vec![], vec![]).unwrap();
    let verified = design.verify(&Exceptions::none()).unwrap();
    verified
        .report()
        .notes
        .iter()
        .any(|n| n.text.contains("upright holes only") && n.part.as_ref() == Some(part.name()))
}

#[test]
fn a_smaller_shaft_must_not_uncover_a_swallowed_hole() {
    let tiny = Drill::through(top(1.9), -Direction::Z, mm(0.5));
    let cut = plate().drill(tiny).unwrap().drill(through(0.)).unwrap();
    // the same pair of cuts is safe when the smaller bore stays covered
    let covered = resized(&cut, 2.6);
    assert_eq!(record(&covered).id, record(&cut).id);
    assert_eq!(
        cylinder_radii(write_fcstd("covered", &covered).unwrap().bytes()),
        [0.5, 2.6]
    );
    let narrow = resized(&cut, 1.);
    assert_eq!(narrow.find_features(&features().holes()).unwrap().len(), 1);
    assert!((narrow.volume().in_mm3() - 23968.67).abs() < 0.01);
    let ConstructionNode::Opaque(edit) = narrow.construction() else {
        panic!("the two cuts would restore a second hole");
    };
    assert!(edit.reason.contains("replay"));
    assert_eq!(edit.parent.reference(), cut.construction().reference());
    assert_eq!(
        write_fcstd("one", &narrow).unwrap().bodies()[0].form(),
        FcstdForm::Fixed
    );
    assert_eq!(
        narrow.with_plate_thickness(mm(16.)).unwrap_err().code,
        FaultCode::BadOptions
    );
}

#[test]
fn rebuilding_refuses_to_discard_face_names() {
    let cut = plate().drill(through(10.)).unwrap();
    let named = cut.named("plate").unwrap();
    assert_eq!(named.face_names(), ["plate"]);
    let refusal = named.with_plate_thickness(mm(16.)).unwrap_err();
    assert_eq!(refusal.code, FaultCode::BadOptions);
    assert!(refusal.reason.contains("face names"));
    assert_eq!(
        record(&cut.with_plate_thickness(mm(16.)).unwrap()).id,
        record(&cut).id
    );
}

#[test]
fn decimal_roundoff_at_the_plane_is_not_a_gap() {
    let stock = Solid::block(mm(60.), mm(40.), mm(0.1), (mm(0.), mm(0.), mm(0.25))).unwrap();
    let at = |z| {
        stock
            .drill(Drill::blind(
                (mm(0.), mm(0.), mm(z)),
                -Direction::Z,
                mm(3.),
                mm(0.05),
            ))
            .unwrap()
    };
    let flush = at(0.2 + 0.1);
    let expected = 240. - PI * 9. * 0.05;
    assert!((flush.exact_drilled_volume().unwrap().in_mm3() - expected).abs() < 1e-9);
    assert_eq!(
        record(&flush.with_plate_thickness(mm(0.2)).unwrap())
            .axis
            .through
            .z,
        mm(0.35)
    );
    let offset = at(0.31);
    assert!(offset.exact_drilled_volume().is_none());
    assert_eq!(
        offset.with_plate_thickness(mm(0.2)).unwrap_err().code,
        FaultCode::BadPlace
    );
}

#[test]
fn imported_holes_use_the_print_axis_and_inner_rounds_are_not_holes() {
    let cut = plate().drill(through(10.)).unwrap();
    let text = write_stl_text(&[cut], "plate").unwrap();
    let imported = MeshFile::stl(text.as_bytes(), FileUnit::Millimeter)
        .unwrap()
        .solid()
        .unwrap();
    assert_eq!(
        imported.find_features(&features().holes()).unwrap().len(),
        1
    );
    let wall = Solid::block(mm(60.), mm(10.), mm(20.), (mm(0.), mm(15.), mm(5.))).unwrap();
    let angle = plate().join(&wall).unwrap();
    let round = angle
        .fillet(&angle.find_edges(&edges().concave()).unwrap(), mm(2.))
        .unwrap();
    assert!(
        round
            .features()
            .unwrap()
            .iter()
            .any(|f| matches!(f.kind(), FeatureKind::Round { inner: true, .. }))
    );
    assert!(!has_hole_note(&imported, 0.));
    assert!(has_hole_note(&imported, 90.));
    assert!(!has_hole_note(&round, 0.));
}

fn with_hidden_drills(stock: Solid) -> Solid {
    let mut s = stock.drill(through(10.)).unwrap();
    // the final large hole removes all of this detail from the opposite end
    for x in [-13., -11., -9., -7.] {
        for y in [-3., -1., 1., 3.] {
            s = s
                .drill(Drill::through(
                    (mm(x), mm(y), mm(5.)),
                    -Direction::Z,
                    mm(0.5),
                ))
                .unwrap();
        }
    }
    assert!(s.triangle_count() > 1500);
    s.drill(Drill::through(top(-10.), -Direction::Z, mm(6.)))
        .unwrap()
}

#[test]
fn a_local_resize_does_not_charge_for_unrelated_intermediate_solids() {
    let budget = Budget::new().triangles(1500);
    let plate = with_hidden_drills(plate());
    let wall = plate
        .find_feature(&features().holes().with_radius(mm(3.)))
        .unwrap();
    let edited = budget.run(|| plate.resize_feature(&wall, mm(4.5))).unwrap();
    assert_eq!(edited.find_features(&features().holes()).unwrap().len(), 2);
    assert_eq!(
        edited
            .find_feature(&features().holes().with_radius(mm(4.5)))
            .unwrap()
            .at()
            .x,
        mm(10.)
    );
    assert_eq!(
        write_fcstd("plate", &edited).unwrap().bodies()[0].form(),
        FcstdForm::Parametric
    );
    let thick = edited.with_plate_thickness(mm(16.)).unwrap();
    assert_eq!(
        thick
            .find_feature(&features().holes().with_radius(mm(4.5)))
            .unwrap()
            .at()
            .x,
        mm(10.)
    );
}

#[test]
fn a_hidden_drill_must_not_reappear_as_a_groove() {
    for (small, x, radius) in [(1., 1.98, 2.8), (0.5, 2.48, 2.8), (0.3, 2.68, 2.7)] {
        let first = Drill::through(top(x), -Direction::Z, mm(small));
        let cut = plate().drill(first).unwrap().drill(through(0.)).unwrap();
        let edited = resized(&cut, radius);
        let plain = resized(&plate().drill(through(0.)).unwrap(), radius);
        assert!((edited.volume().in_mm3() - plain.volume().in_mm3()).abs() < 1e-6);
        assert!(
            matches!(edited.construction(), ConstructionNode::Opaque(_)),
            "R{small} at {x}"
        );
        let file = write_fcstd("groove", &edited).unwrap();
        assert_eq!(file.bodies()[0].form(), FcstdForm::Fixed);
        assert_eq!(file.bodies()[0].volume, edited.volume().in_mm3());
        assert_eq!(
            edited.with_plate_thickness(mm(10.)).unwrap_err().code,
            FaultCode::BadOptions
        );
    }
}

#[test]
fn a_round_wall_keeps_the_same_drill_after_two_resizes() {
    let cylinder = Solid::cylinder(mm(20.), mm(30.), Point3::ORIGIN).unwrap();
    let mut cut = cylinder
        .drill(Drill::through(
            (mm(0.), mm(0.), mm(15.)),
            Direction::X,
            mm(3.),
        ))
        .unwrap();
    let id = record(&cut).id;
    for r in [4., 5.] {
        cut = resized(&cut, r);
        assert_eq!(record(&cut).id, id);
        assert_eq!(record(&cut).radius, mm(r));
        let file = write_fcstd("cross", &cut).unwrap();
        assert_eq!(file.bodies()[0].form(), FcstdForm::Parametric);
        assert_eq!(cylinder_radii(file.bytes()), [20., r]);
    }
}

#[test]
fn translating_stock_preserves_the_block_and_a_local_edits_budget() {
    let stock = plate().moved((mm(1.), mm(0.), mm(0.))).unwrap();
    let cut = with_hidden_drills(stock);
    let wall = cut
        .find_feature(&features().holes().with_radius(mm(3.)))
        .unwrap();
    let edited = Budget::new()
        .triangles(1500)
        .run(|| cut.resize_feature(&wall, mm(4.5)))
        .unwrap();
    assert_eq!(edited.find_features(&features().holes()).unwrap().len(), 2);
    let thick = edited.with_plate_thickness(mm(16.)).unwrap();
    assert_eq!(thick.bounds().center().x, mm(1.));
    assert_eq!(
        thick
            .find_feature(&features().holes().with_radius(mm(4.5)))
            .unwrap()
            .at()
            .x,
        mm(10.)
    );
}

#[test]
fn only_optional_replay_can_run_out_of_triangles() {
    let stock = plate()
        .moved(Move::turn(degrees(180.), Direction::Z))
        .unwrap();
    let cut = with_hidden_drills(stock);
    let wall = cut
        .find_feature(&features().holes().with_radius(mm(6.)))
        .unwrap();
    let edit = || cut.resize_feature(&wall, mm(5.5));
    let edited = Budget::new()
        .triangles(1500)
        .run(|| Budget::new().run(edit))
        .unwrap();
    let ConstructionNode::Opaque(opaque) = edited.construction() else {
        panic!("the intermediate stock exceeds the triangle budget");
    };
    assert_eq!(
        opaque.reason,
        "replaying the drill history exceeded the triangle budget"
    );
    assert_eq!(
        write_fcstd("plate", &edited).unwrap().bodies()[0].form(),
        FcstdForm::Fixed
    );
    assert_eq!(
        edited
            .find_feature(&features().holes().with_radius(mm(5.5)))
            .unwrap()
            .at()
            .x,
        mm(-10.)
    );
    assert_eq!(
        Budget::new().triangles(10).run(edit).unwrap_err().code,
        FaultCode::OverBudget
    );
}

#[test]
fn cancellation_still_stops_a_resize() {
    let cut = plate().drill(through(0.)).unwrap();
    let wall = cut.find_feature(&features().holes()).unwrap();
    let edit = || cut.resize_feature(&wall, mm(4.5));
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Budget::new()
        .stop_with(Arc::clone(&stop))
        .run(|| {
            stop.store(true, Ordering::Relaxed);
            edit()
        })
        .unwrap_err();
    assert_eq!(stopped.code, FaultCode::OverBudget);
    assert!(stopped.reason.contains("asked to stop"));
    assert_eq!(
        Budget::new()
            .time(Duration::ZERO)
            .run(edit)
            .unwrap_err()
            .code,
        FaultCode::OverBudget
    );
}

#[test]
fn an_isolated_drill_on_rounded_stock_has_a_local_resize_cost() {
    let stock = Solid::block(mm(100.), mm(100.), mm(10.), Point3::ORIGIN).unwrap();
    let corners = stock.find_edges(&edges().along(Direction::Z)).unwrap();
    let mut grid = stock.fillet(&corners, mm(3.)).unwrap();
    for i in 0..196 {
        let at = (
            mm(7. * f64::from(i % 14) - 45.5),
            mm(7. * f64::from(i / 14) - 45.5),
            mm(5.),
        );
        grid = grid
            .drill(Drill::through(at, -Direction::Z, mm(1.)))
            .unwrap();
    }
    let hole = grid
        .find_features(&features().holes())
        .unwrap()
        .into_iter()
        .find(|f| f.at().x == mm(-45.5) && f.at().y == mm(-45.5))
        .unwrap();
    // a full replay rebuilds all 196 holes and exhausts this editing budget
    let sized = Budget::new()
        .time(Duration::from_secs(2))
        .run(|| grid.resize_feature(&hole, mm(1.4)))
        .unwrap();
    assert_eq!(record(&sized).id, record(&grid).id);
    let holes = sized.find_features(&features().holes()).unwrap();
    assert_eq!(holes.len(), 196);
    assert_eq!(
        holes.iter().filter(|f| f.radius() == Some(mm(1.4))).count(),
        1
    );
    assert_eq!(
        write_fcstd("plate", &sized).unwrap().bodies()[0].form(),
        FcstdForm::Parametric
    );
}

#[test]
fn a_void_in_the_stock_must_not_reappear_after_an_isolated_resize() {
    let tiny = Solid::cylinder(mm(1.), mm(12.), (mm(1.98), mm(0.), mm(-6.))).unwrap();
    let stock = plate().cut(&tiny).unwrap();
    let cut = stock.drill(through(0.)).unwrap();
    let edited = resized(&cut, 2.8);
    assert!(matches!(edited.construction(), ConstructionNode::Opaque(_)));
    assert_eq!(
        write_fcstd("plate", &edited).unwrap().bodies()[0].form(),
        FcstdForm::Fixed
    );
}

#[test]
fn an_imported_round_wall_keeps_a_replayable_drill() {
    let base = Solid::cylinder(mm(20.), mm(30.), Point3::ORIGIN).unwrap();
    let text = write_stl_text(&[base], "bar").unwrap();
    let stock = MeshFile::stl(text.as_bytes(), FileUnit::Millimeter)
        .unwrap()
        .solid()
        .unwrap();
    let drilled = stock
        .drill(Drill::through(Point3::ORIGIN, Direction::Z, mm(3.)))
        .unwrap();
    let edited = resized(&drilled, 4.);
    assert_eq!(record(&edited).id, record(&drilled).id);
    assert_eq!(record(&edited).radius, mm(4.));
}

#[test]
fn long_push_sequences_keep_a_bounded_history_and_distinct_definitions() {
    let push = |s: &Solid, by| {
        let top = s.find_face(&faces().facing(Direction::Z)).unwrap();
        s.push_faces(&top, mm(by)).unwrap()
    };
    let mut first = push(&push(&plate(), 1.), -1.);
    let mut second = push(&push(&plate(), 2.), -2.);
    for _ in 0..210 {
        first = push(&first, 1.);
        second = push(&second, 1.);
    }
    assert_eq!(design(&first).digest(), design(&second).digest());
    assert_ne!(first.definition_id(), second.definition_id());
    let chain: Vec<_> = std::iter::successors(Some(first.construction()), |n| n.parent()).collect();
    assert!(chain.len() <= 201);
    assert!(matches!(
        chain.last(),
        Some(ConstructionNode::Checkpoint(_))
    ));
}
