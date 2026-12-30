//! Springs planned by their length, and first layers relieved by the printer
use feruscad_files::parametric::*;
use feruscad_kernel as k;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn var(name: &str) -> Formula {
    Formula::parameter(key(name))
}

const WIRE: f64 = 1.2;
const COIL: f64 = 11.;

fn parameters(length: f64, turns: f64) -> Parameters {
    let mm = Formula::mm;
    let pitch = PlannedMechanical::spring_pitch(&var("wire"), &var("turns"), var("length"));
    let solid = PlannedMechanical::spring_solid_length(
        &var("wire"),
        &var("coil"),
        &var("turns"),
        &var("pitch"),
    );
    let free = PlannedMechanical::spring_free_length(&var("wire"), &var("turns"), &var("pitch"));
    Parameters::new(vec![
        (key("wire"), mm(WIRE)),
        (key("coil"), mm(COIL)),
        (key("turns"), Formula::number(turns)),
        (key("length"), mm(length)),
        (key("pitch"), pitch),
        (key("solid"), solid),
        (key("free"), free),
    ])
    .unwrap()
}

fn spring(length: f64, turns: f64) -> Result<ParametricModel, ModelError> {
    let part = PlannedPart::single(
        key("spring"),
        FirstFeature {
            name: key("coil"),
            work: FirstWork::Mechanical(PlannedMechanical::Spring {
                on: PlannedPlane::xy(),
                wire_diameter: var("wire"),
                coil_diameter: var("coil"),
                turns: var("turns"),
                pitch: var("pitch"),
            }),
        },
        vec![],
    );
    ParametricModel::new(
        key("design"),
        ModelParts {
            parts: vec![part],
            parameters: parameters(length, turns),
            ..Default::default()
        },
    )
}

fn wound(length: f64, turns: f64) -> Result<k::Spring, k::SweepError> {
    k::compression_spring(&k::CompressionSpec {
        wire: k::SpringWire::Round(WIRE),
        coil: COIL,
        turns,
        rise: k::SpringRise::Length(length),
        shape: k::SpringShape::Even,
        ends: k::SpringEnds::ClosedGround,
        hand: k::Hand::Right,
        tolerance: Default::default(),
    })
}

#[test]
fn a_spring_keeps_its_length_as_other_sizes_change() {
    let plan = spring(24., 5.).unwrap();
    for (length, turns) in [(24., 5.), (31., 5.), (24., 7.), (15.5, 3.5)] {
        let edited = plan
            .with_parameter(&key("length"), Formula::mm(length))
            .unwrap()
            .with_parameter(&key("turns"), Formula::number(turns))
            .unwrap();
        let expected = wound(length, turns).unwrap();
        let of = |name| edited.parameters().value(&key(name)).unwrap().value;
        assert!((of("pitch") - expected.pitch()).abs() < 1e-9);
        assert!((of("free") - length).abs() < 1e-9);
        assert!((of("solid") - expected.solid_length()).abs() < 1e-9);

        let rebuilt = edited.rebuild().unwrap();
        let body = rebuilt.parts()[0].single_body().unwrap();
        assert!((body.solid.bounds().size().z - length).abs() < 1e-6);
        assert!(body.matches_solid(&expected.solid().unwrap()));
    }
}

#[test]
fn a_spring_shorter_than_its_coils_is_refused_as_by_the_kernel() {
    // five turns and two closed ends of a 1.2 mm wire, ground flat
    let solid = wound(24., 5.).unwrap().solid_length();
    assert!((solid - 7.683).abs() < 1e-3, "{solid}");
    for (length, is_wound) in [(solid + 0.01, true), (solid - 0.01, false)] {
        assert_eq!(wound(length, 5.).is_ok(), is_wound, "{length}");
        let is_rebuilt = spring(length, 5.).is_ok_and(|plan| plan.rebuild().is_ok());
        assert_eq!(is_rebuilt, is_wound, "{length}");
    }
}

fn relieved(by: Option<Formula>) -> Result<ParametricModel, ModelError> {
    let model = spring(24., 5.).unwrap();
    let mut part = model.parts()[0].clone();
    part.manufacturing.auto_relief = true;
    part.print_settings = Some(PlannedPrintSettings {
        first_layer_relief: by,
        ..Default::default()
    });
    ParametricModel::new(
        key("design"),
        ModelParts {
            parts: vec![part],
            parameters: parameters(24., 5.),
            ..Default::default()
        },
    )
}

#[test]
fn the_printer_or_a_size_relieves_the_first_layer() {
    let plain = spring(24., 5.).unwrap();
    assert!(!plain.parts()[0].manufacturing.auto_relief);
    let edited = relieved(None)
        .unwrap()
        .with_parameter(&key("length"), Formula::mm(30.))
        .unwrap();
    assert!(edited.parts()[0].manufacturing.auto_relief);
    assert!(matches!(
        relieved(Some(Formula::mm(0.2))),
        Err(ModelError::InvalidSize { of, label: "conflicting relief policies", .. }) if of == "spring"
    ));
}
