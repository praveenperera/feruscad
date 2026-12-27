//! What survives when the stock or a hole changes

use std::f64::consts::PI;
use std::io::{Cursor, Read};

use feruscad::{
    ConstructionNode, DepthPolicy, Design, Direction, Drill, DrillHead, DrillRecord, Exceptions,
    FaultCode, FcstdForm, FeatureKind, Move, Origin, Part, Point3, Printer, ReferenceChange,
    Requirement, Solid, Supports, Volume, degrees, faces, features, mm, write_fcstd,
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
            let mut zip = ZipArchive::new(Cursor::new(file.bytes())).unwrap();
            let mut xml = String::new();
            zip.by_name("Document.xml")
                .unwrap()
                .read_to_string(&mut xml)
                .unwrap();
            assert!(xml.contains("Part::Cut") && xml.contains("Part::Cylinder"));
            assert!(
                xml.split("name=\"Radius\"")
                    .nth(1)
                    .unwrap()
                    .split("</Property>")
                    .next()
                    .unwrap()
                    .contains("value=\"4.5\"")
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
        assert_eq!(record(&edit.parent).id, record(&cut).id);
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
    assert_eq!(record(&edit.parent).id, record(&both).id);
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
    assert_eq!(record(&edit.parent).id, record(&cut).id);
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
    let part = Part::new("plate", &s)
        .unwrap()
        .with_supports(Supports::Everywhere)
        .unwrap();
    for (angle, expected) in [(0., false), (90., true), (180., false)] {
        let facing = part
            .with_print(Move::turn(degrees(angle), Direction::Y))
            .unwrap();
        let design = Design::new(&printer, vec![facing], vec![], vec![]).unwrap();
        let verified = design.verify(&Exceptions::none()).unwrap();
        let notes = &verified.report().notes;
        assert_eq!(
            notes
                .iter()
                .any(|n| n.text.contains("upright holes only")
                    && n.part.as_ref() == Some(part.name())),
            expected
        );
    }
}
