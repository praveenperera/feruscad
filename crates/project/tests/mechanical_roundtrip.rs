//! Mechanical project text, editable after reopening, including Boolean tools.
#[path = "project/zipped.rs"]
mod zipped;

use feruscad_files::parametric::*;
use feruscad_kernel as k;
use feruscad_project::{
    ModelReadError, OpenError, Project, ProjectParts, Sources, open_project_bytes,
    save_project_bytes,
};
use serde_json::{Value, json};
use zipped::{relist, swap, unzipped, zipped};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn project() -> Project {
    use PlannedMechanical::*;
    let on = PlannedPlane::xy;
    let mm = Formula::mm;
    let num = Formula::number;
    let length = || Formula::parameter(key("length"));
    let teeth = || Formula::parameter(key("teeth"));
    let spur = |kind| {
        Gear(Box::new(PlannedGear {
            on: on(),
            thickness: mm(4.),
            tooth: PlannedTooth {
                undercut: PlannedUndercut::Allowed,
                ..PlannedTooth::new(mm(2.))
            },
            kind,
        }))
    };
    let member = |member| {
        Gear(Box::new(PlannedGear {
            on: on(),
            thickness: length(),
            tooth: PlannedTooth {
                module: mm(1.5),
                pressure_angle: Formula::degrees(25.),
                backlash: length() / num(40.),
                clearance: num(0.25),
                tip_cut: num(0.05),
                lean: PlannedLean::Herringbone {
                    by: Formula::degrees(10.),
                    hand: k::GearHand::Left,
                },
                measured: k::ToothPlane::Transverse,
                undercut: PlannedUndercut::Refused,
            },
            kind: PlannedGearKind::Planetary {
                train: PlannedTrain {
                    sun_teeth: teeth() * num(2.),
                    planet_teeth: num(18.),
                    planets: num(3.),
                    sun_shift: num(0.1),
                    planet_shift: num(-0.05),
                    gives_way: k::GivesWay::InnerFeet,
                },
                member,
            },
        }))
    };
    let cutter = ThreadCutter {
        on: on(),
        diameter: mm(8.),
        pitch: mm(1.5),
        length: length(),
        clearance: mm(0.2),
        left_hand: true,
        profile: Default::default(),
    };
    let features = [
        (
            "rod",
            ThreadedRod {
                on: PlannedPlane::xy_offset(mm(-2.)),
                diameter: mm(8.),
                pitch: mm(1.5),
                length: length(),
                clearance: mm(0.2),
                left_hand: true,
                profile: Default::default(),
            },
        ),
        ("tool", cutter.clone()),
        (
            "screw",
            ThreadedRod {
                on: on(),
                diameter: mm(16.),
                pitch: mm(4.),
                length: length() * 2.,
                clearance: mm(0.3),
                left_hand: false,
                profile: PlannedThreadProfile {
                    crest: num(0.18),
                    root: (length() / mm(4.)).floor() * num(0.2),
                    depth: Some(length() / num(5.)),
                    lead_in: false,
                },
            },
        ),
        (
            "pinion",
            spur(PlannedGearKind::External {
                teeth: teeth(),
                shift: num(0.),
            }),
        ),
        (
            "ring",
            spur(PlannedGearKind::Internal {
                teeth: teeth(),
                shift: num(0.),
                rim: mm(5.),
            }),
        ),
        (
            "sun",
            member(PlannedTrainMember::Sun {
                bore: Some(length()),
            }),
        ),
        ("planet", member(PlannedTrainMember::Planet { bore: None })),
        ("annulus", member(PlannedTrainMember::Ring { rim: mm(3.) })),
        (
            "coil",
            Spring {
                on: on(),
                wire_diameter: mm(2.),
                coil_diameter: mm(20.),
                turns: num(2.),
                pitch: length(),
            },
        ),
    ];
    let bodies = features
        .into_iter()
        .map(|(name, m)| PlannedBody {
            name: key(name),
            first: FirstFeature {
                name: key(name),
                work: FirstWork::Mechanical(m),
            },
            then: if name == "pinion" {
                vec![PlannedFeature {
                    name: key("bore"),
                    origin: StepOrigin::Authored,
                    work: Work::Boolean {
                        op: Boolean::Cut,
                        tool: Operand::Mechanical(cutter.clone()),
                    },
                }]
            } else {
                vec![]
            },
        })
        .collect();
    let mut part = PlannedPart::new_bodies(key("set"), bodies).unwrap();
    part.print_settings = Some(PlannedPrintSettings {
        supports: Some(PlannedSupports::Off),
        pieces: Some(Formula::parameter(key("copies"))),
        brim: Some(length() / num(2.)),
        first_layer_relief: Some(mm(0.15)),
        walls: Some(num(7.)),
        infill: Some(num(35.)),
    });
    let model = ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(vec![
                (key("length"), mm(6.)),
                (key("teeth"), num(12.)),
                (key("copies"), num(2.)),
            ])
            .unwrap(),
            parts: vec![part],
            ..Default::default()
        },
    )
    .unwrap();
    let sources = Sources::new(
        "main.fcad".parse().unwrap(),
        [("main.fcad".parse().unwrap(), vec![])],
    )
    .unwrap();
    Project::new(ProjectParts {
        model,
        sources,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap()
}

#[test]
fn reopen_edit_and_rebuild_every_body() {
    let original = project();
    let bytes = save_project_bytes(&original).unwrap().bytes;
    let back = open_project_bytes(&bytes).unwrap();
    assert!(back.report.is_clean());
    assert_eq!(back.project.model().parts(), original.model().parts());
    assert_eq!(save_project_bytes(&back.project).unwrap().bytes, bytes);
    let nominal = back.project.model().rebuild().unwrap();
    let edited = back
        .project
        .model()
        .with_parameter(&key("length"), Formula::mm(8.))
        .unwrap()
        .with_parameter(&key("teeth"), Formula::number(18.))
        .unwrap()
        .with_parameter(&key("copies"), Formula::number(3.))
        .unwrap();
    let rebuilt = edited.rebuild().unwrap();
    for (built, teeth, length) in [(&nominal, 12, 6.), (&rebuilt, 18, 8.)] {
        let gear = k::external_gear(k::GearSpec::new(teeth, 2.), 4., Default::default()).unwrap();
        let tool = k::thread_cutter(
            k::ThreadSize {
                diameter: 8.,
                pitch: 1.5,
                length,
                clearance: 0.2,
            },
            &k::ThreadOptions {
                hand: k::Hand::Left,
                ..Default::default()
            },
        )
        .unwrap();
        let expected = gear.solid.cut(&tool).unwrap();
        let pinion = &built.parts()[0].body(&key("pinion")).unwrap().solid;
        assert!((expected.volume() - pinion.volume()).abs() < 1e-6);
        assert!(expected.centroid().distance_to(pinion.centroid()) < 1e-7);
        assert_eq!(expected.bounds(), pinion.bounds());
    }
    let settings = edited.parts()[0].print_settings.as_ref().unwrap();
    assert_eq!(
        edited
            .parameters()
            .value_of(settings.pieces.as_ref().unwrap())
            .unwrap()
            .value,
        3.
    );
    assert_eq!(
        edited
            .parameters()
            .value_of(settings.brim.as_ref().unwrap())
            .unwrap()
            .value,
        4.
    );
    for (built, sun_teeth, thickness) in [(&nominal, 24, 6.), (&rebuilt, 36, 8.)] {
        let train = k::planetary_gear(k::PlanetaryGearOptions {
            train: k::PlanetarySpec {
                pressure_angle: 25.,
                plane: k::ToothPlane::Transverse,
                sun_shift: 0.1,
                planet_shift: -0.05,
                tip_cut: 0.05,
                lean: k::Teeth::Herringbone {
                    degrees: 10.,
                    hand: k::GearHand::Left,
                },
                ..k::PlanetarySpec::new(1.5, sun_teeth, 18, 3)
            },
            backlash: thickness / 40.,
            ring_shift: 0.,
            sun_bore: Some(thickness),
            ring_wall: Some(k::RingWall::Rim(3.)),
            gives_way: k::GivesWay::InnerFeet,
            ..k::PlanetaryGearOptions::new(k::PlanetarySpec::new(1.5, sun_teeth, 18, 3), thickness)
        })
        .unwrap();
        for (name, gear) in [
            ("sun", train.sun),
            ("planet", train.planet),
            ("annulus", train.ring),
        ] {
            let body = built.parts()[0].body(&key(name)).unwrap();
            assert!(
                (body.solid.volume() - gear.solid.volume()).abs() < 1e-6,
                "{name}"
            );
            assert!(
                body.solid
                    .bounds()
                    .high
                    .distance_to(gear.solid.bounds().high)
                    < 1e-7
            );
        }
    }
    for body in rebuilt.parts()[0].bodies() {
        let old = nominal.parts()[0].body(&body.name).unwrap();
        assert!(
            (body.solid.volume() - old.solid.volume()).abs() > 1e-4,
            "{}",
            body.name
        );
    }
}

#[test]
fn only_custom_threads_store_a_profile() {
    let bytes = save_project_bytes(&project()).unwrap().bytes;
    let model = String::from_utf8(unzipped(&bytes)["model.json"].clone()).unwrap();
    assert_eq!(model.matches("\"left_hand\"").count(), 4);
    assert_eq!(model.matches("\"profile\"").count(), 1);
    assert_eq!(model.matches("\"floor\"").count(), 1);
}

#[test]
fn altered_values_fail_even_with_a_new_digest() {
    let bytes = save_project_bytes(&project()).unwrap().bytes;
    for (before, after) in [
        ("12.0", "12.5"),
        ("12.0", "3.0"),
        ("6.0", "0.0"),
        ("7.0", "0.0"),
        ("35.0", "101.0"),
        ("0.15", "-0.1"),
    ] {
        let mut files = unzipped(&bytes);
        swap(
            &mut files,
            "model.json",
            &format!("\"amount\": {before}"),
            &format!("\"amount\": {after}"),
        );
        relist(&mut files, "model.json");
        assert!(matches!(
            open_project_bytes(&zipped(&files)),
            Err(OpenError::Model(ModelReadError::Model(
                ModelError::InvalidSize { .. }
            )))
        ));
    }
}

#[test]
fn only_a_sun_and_a_planet_have_a_bore() {
    let bytes = save_project_bytes(&project()).unwrap().bytes;
    let with_bore = |name: &str| {
        let mut files = unzipped(&bytes);
        let mut json: Value = serde_json::from_slice(&files["model.json"]).unwrap();
        let bodies = json["parts"][0]["bodies"].as_array_mut().unwrap();
        let body = bodies.iter_mut().find(|own| own["name"] == name).unwrap();
        let gear = body.pointer_mut("/first/work/mechanical/gear/kind/planetary");
        gear.unwrap()["bore"] = json!([{"value": {"amount": 4.0, "length": 1}}]);
        files.insert("model.json".into(), serde_json::to_vec(&json).unwrap());
        relist(&mut files, "model.json");
        let opened = open_project_bytes(&zipped(&files));
        opened.map(drop).map_err(|why| why.to_string())
    };
    for name in ["sun", "planet"] {
        assert_eq!(with_bore(name), Ok(()), "{name}");
    }
    let told = with_bore("annulus").unwrap_err();
    assert!(told.contains("a ring gear has no bore"), "{told}");
}

#[test]
fn a_spring_and_the_relief_of_its_part_survive_a_file() {
    let make = |auto_relief: bool| {
        let [wire, turns] = [Formula::mm(1.), Formula::number(5.)];
        let room = Formula::parameter(key("room"));
        let mut part = PlannedPart::single(
            key("spring"),
            FirstFeature {
                name: key("coil"),
                work: FirstWork::Mechanical(PlannedMechanical::Spring {
                    on: PlannedPlane::xy(),
                    pitch: PlannedMechanical::spring_pitch(&wire, &turns, room),
                    wire_diameter: wire,
                    coil_diameter: Formula::mm(9.),
                    turns,
                }),
            },
            vec![],
        );
        part.manufacturing.auto_relief = auto_relief;
        let model = ParametricModel::new(
            key("design"),
            ModelParts {
                parts: vec![part],
                parameters: Parameters::new(vec![(key("room"), Formula::mm(20.))]).unwrap(),
                ..Default::default()
            },
        )
        .unwrap();
        let entry = "main.fcad".parse().unwrap();
        let files = [("main.fcad".parse().unwrap(), vec![])];
        Project::new(ProjectParts {
            model,
            sources: Sources::new(entry, files).unwrap(),
            imports: Default::default(),
            metadata: Default::default(),
        })
        .unwrap()
    };

    for auto_relief in [false, true] {
        let original = make(auto_relief);
        let bytes = save_project_bytes(&original).unwrap().bytes;
        let back = open_project_bytes(&bytes).unwrap().project;
        assert_eq!(back.model().parts(), original.model().parts());
        assert_eq!(
            back.model().parts()[0].manufacturing.auto_relief,
            auto_relief
        );
        assert_eq!(save_project_bytes(&back).unwrap().bytes, bytes);
        for room in [20., 26.5] {
            let edited = back
                .model()
                .with_parameter(&key("room"), Formula::mm(room))
                .unwrap();
            let rebuilt = edited.rebuild().unwrap();
            let solid = &rebuilt.parts()[0].single_body().unwrap().solid;
            assert!((solid.bounds().size().z - room).abs() < 1e-6);
        }
    }
}
