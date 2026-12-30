use super::fixtures::{
    at,
    joinery::{block, fixture, hinge, snap},
};
use feruscad::{
    Design, Direction, FaceName, Lap, OperationKind, Part, Plane, Point3, Printer, Solid, mm,
};
use feruscad_files::parametric::{Formula, ParametricModel};

#[test]
fn joinery_outputs_share_one_width_after_an_incremental_edit() {
    let pair = snap(6.);
    let model = Design::new(
        &Printer::unmeasured(),
        vec![
            Part::new("seat", &pair.first()).unwrap(),
            Part::new("clip", &pair.second()).unwrap(),
        ],
        vec![],
        vec![],
    )
    .unwrap()
    .to_parametric()
    .unwrap()
    .into_complete()
    .unwrap();
    let keys = model
        .parameters()
        .formulas()
        .iter()
        .filter(|(key, _)| key.as_str().ends_with("_width"))
        .collect::<Vec<_>>();
    assert_eq!(keys.len(), 1);
    let key = &keys[0].0;
    assert!(model.with_parameter(key, Formula::degrees(7.)).is_err());
    let built = model.rebuild().unwrap();
    let edited = model.with_parameter(key, Formula::mm(7.)).unwrap();
    let (fresh, report) = edited.rebuild_from(&built).unwrap();
    assert_eq!(report.rebuilt_parts.len(), 2);
    let expected = snap(7.);
    assert!(fresh.parts()[0].matches_solid(expected.first().kernel()));
    assert!(fresh.parts()[1].matches_solid(expected.second().kernel()));
}

#[test]
fn joinery_rejects_an_imported_attachment() {
    let plate = block(30., 61., 2., at(46., 38.5, 1.));
    let imported = Solid::imported(plate.kernel().clone());
    let joined = hinge().join_second(&imported).unwrap().second();
    let error = joined
        .to_parametric(&feruscad::Name::new("leaf").unwrap())
        .unwrap_err();
    let [loss] = error.transfers() else {
        panic!("expected one loss for the attachment")
    };
    assert_eq!(
        loss.outcome,
        feruscad_files::parametric::Outcome::Unsupported
    );
    assert!(loss.why.contains("imported"));
}

#[test]
fn joinery_keeps_scoped_dimensions_and_rechecks_volume() {
    use feruscad::{ParamScope, Requirement, Volume};
    use feruscad_files::parametric::Status;
    let mut scope = ParamScope::new();
    let width = scope
        .declare("plate_width", mm(30.), mm(25.)..=mm(40.))
        .unwrap();
    let plate = Solid::block_dim(&width, mm(61.), mm(2.), at(46., 38.5, 1.)).unwrap();
    let joined = hinge().join_second(&plate).unwrap().second();
    let part = Part::new("leaf", &joined).unwrap();
    let limit = Requirement::volume_at_most(&part, joined.volume() + Volume::mm3(100.)).unwrap();
    let model = Design::new(&Printer::unmeasured(), vec![part], vec![], vec![limit])
        .unwrap()
        .with_parameters(&scope)
        .unwrap()
        .to_parametric()
        .unwrap()
        .into_complete()
        .unwrap();
    let before = model.rebuild().unwrap();
    let status = |model: &ParametricModel| {
        model
            .requirements()
            .find(|(r, _)| r.name.as_str().ends_with("volume_at_most"))
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(status(before.model()), Status::Measured);
    let edited = before
        .model()
        .with_parameter(&"plate_width".parse().unwrap(), Formula::mm(36.))
        .unwrap();
    assert!(matches!(status(&edited), Status::Invalidated { .. }));
    let (built, _) = edited.rebuild_from(&before).unwrap();
    assert!(matches!(status(built.model()), Status::Failed { .. }));
    assert!(built.parts()[0].matches_solid(fixture(OperationKind::JointJoin, true).0.kernel()));
}

#[test]
fn named_lap_front_tracks_clearance() {
    let wall = block(60., 20., 4., Point3::ORIGIN)
        .named("top-wall")
        .unwrap();
    let across = |x| Plane::facing(at(x, 0., 0.), Direction::X).unwrap();
    let front = |clearance| {
        wall.split_lap(&Lap {
            at: across(0.),
            end: across(8.),
            faces: wall
                .named_faces(&FaceName::feature("top-wall").end())
                .unwrap(),
            thickness: mm(2.),
            gaps: feruscad::LapGaps {
                clearance: mm(clearance),
                ..Default::default()
            },
        })
        .unwrap()
        .front
    };
    let stock = front(0.2);
    let model = super::fixtures::capture(&stock);
    let (key, _) = model
        .parameters()
        .formulas()
        .iter()
        .find(|(k, _)| k.as_str().ends_with("_clearance"))
        .unwrap();
    let expected = front(0.4);
    assert!(expected.volume() < stock.volume());
    let edited = model
        .with_parameter(key, Formula::mm(0.4))
        .unwrap()
        .rebuild()
        .unwrap();
    assert!(edited.parts()[0].matches_solid(expected.kernel()));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn placed_pocket_cutter_replays_as_a_boolean_tool() {
    let cut = |edited| {
        let cutter = fixture(OperationKind::PocketTool, edited)
            .0
            .moved(at(4., 2., 0.))
            .unwrap();
        block(40., 30., 30., Point3::ORIGIN).cut(&cutter).unwrap()
    };
    let stock = cut(false);
    let model = super::reopen(&super::fixtures::capture(&stock));
    let (key, _) = model
        .parameters()
        .formulas()
        .iter()
        .find(|(k, _)| k.as_str().ends_with("_length"))
        .unwrap();
    let expected = cut(true);
    assert!(expected.volume() < stock.volume());
    let edited = model
        .with_parameter(key, Formula::mm(6.7))
        .unwrap()
        .rebuild()
        .unwrap();
    assert!(edited.parts()[0].matches_solid(expected.kernel()));
}
