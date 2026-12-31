//! Nested mechanisms in project archives.

use bracket::{SOURCE, bracket, key, of, sources};
use feruscad_files::parametric::*;
use feruscad_project::{
    ModelReadError, OpenError, Project, ProjectParts, open_project_bytes, save_project_bytes,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[path = "project/bracket.rs"]
#[allow(dead_code)]
mod bracket;
#[path = "project/zipped.rs"]
#[allow(dead_code)]
mod zipped;

fn project(model: ParametricModel) -> Project {
    Project::new(ProjectParts {
        sources: sources(SOURCE),
        model,
        imports: BTreeMap::new(),
        metadata: BTreeMap::new(),
    })
    .unwrap()
}
fn path(s: &str) -> OccurrencePath {
    s.parse().unwrap()
}
fn coupling(name: &str, rule: CouplingRule) -> PlannedCoupling {
    PlannedCoupling {
        name: key(name),
        rule,
    }
}

fn mechanism() -> ParametricModel {
    let model = bracket();
    let stage = Subassembly {
        name: key("Stage"),
        occurrences: model
            .occurrences()
            .iter()
            .map(|o| NestedOccurrence {
                name: o.name.clone(),
                target: OccurrenceTarget::Part(o.part.clone()),
                place: PlannedPlacement::Static(o.place),
                is_held: o.is_held,
            })
            .collect(),
        mates: model.mates().to_vec(),
        couplings: vec![
            coupling(
                "gears",
                CouplingRule::GearRatio {
                    driver: path("ground"),
                    driven: path("left_pin"),
                    ratio: of("width") / of("thick"),
                    reversed: true,
                },
            ),
            coupling(
                "slide",
                CouplingRule::RackAndPinion {
                    pinion: path("left_pin"),
                    rack: path("ground"),
                    pitch_radius: of("bore") / 2.,
                    reversed: false,
                },
            ),
            coupling(
                "screw",
                CouplingRule::Screw {
                    shaft: path("left_pin"),
                    nut: path("ground"),
                    lead: of("thick"),
                    left_handed: false,
                },
            ),
        ],
    };
    model
        .with_assembly(AssemblyPlan {
            occurrences: vec![NestedOccurrence {
                name: key("drive"),
                target: OccurrenceTarget::Subassembly(key("Stage")),
                place: PlannedPlacement::Driven {
                    translation: [of("width"), Formula::mm(0.), Formula::mm(0.)],
                    rotation: Some((CardinalAxis::PosZ, Formula::degrees(90.))),
                },
                is_held: true,
            }],
            subassemblies: vec![stage],
            couplings: vec![
                coupling(
                    "fixed",
                    CouplingRule::RigidGroup {
                        members: vec![path("ground"), path("drive/ground")],
                    },
                ),
                coupling(
                    "travel",
                    CouplingRule::MotionLimit {
                        occurrence: path("drive/left_pin"),
                        kind: MotionLimitKind::Linear,
                        min: Formula::mm(0.),
                        max: of("width"),
                    },
                ),
            ],
        })
        .unwrap()
}

#[test]
fn reopens_and_replays_with_local_mates() {
    let own = project(mechanism());
    let bytes = save_project_bytes(&own).unwrap().bytes;
    let back = open_project_bytes(&bytes).unwrap().project;
    assert_eq!(back.model().assembly(), own.model().assembly());
    assert_eq!(back.model().ids_snapshot(), own.model().ids_snapshot());
    assert_eq!(save_project_bytes(&back).unwrap().bytes, bytes);
    let before = back.model().rebuild().unwrap();
    let first = before.resolved_assembly().unwrap();
    assert_eq!(first.couplings.len(), 5);
    assert_eq!(first.occurrences[3].path, path("drive/left_pin"));
    let pin = before.place(&key("left_pin")).unwrap();
    for (local, flat) in first.occurrences[3]
        .local
        .numbers()
        .into_iter()
        .zip(pin.numbers())
    {
        assert!((local - flat).abs() < 1e-6);
    }
    assert_eq!(first.occurrences[2].world.map().origin.x, 60.);
    assert_eq!(first.couplings[0].driven_displacement(10.).unwrap(), -60.);
    assert!(!first.couplings[4].within_limit(65.));
    let check = key("strong_wall");
    assert_eq!(before.model().status(&check).unwrap(), &Status::Measured);
    let edited = before
        .model()
        .with_parameter(&key("width"), Formula::mm(70.))
        .unwrap();
    assert!(matches!(
        edited.status(&check).unwrap(),
        Status::Invalidated { .. }
    ));
    let after = edited.rebuild().unwrap();
    let resolved = after.resolved_assembly().unwrap();
    assert_eq!(resolved.occurrences[2].world.map().origin.x, 70.);
    assert_eq!(
        resolved.couplings[0].driven_displacement(10.).unwrap(),
        -70.
    );
    assert!(resolved.couplings[4].within_limit(65.));
    assert_eq!(after.model().status(&check).unwrap(), &Status::Measured);
}

#[test]
fn legacy_archive_omits_extensions() {
    let bytes = save_project_bytes(&project(bracket())).unwrap().bytes;
    let files = zipped::unzipped(&bytes);
    let model: Value = serde_json::from_slice(&files["model.json"]).unwrap();
    for field in ["subassemblies", "nested_occurrences", "couplings"] {
        assert!(model.get(field).is_none())
    }
    let back = open_project_bytes(&bytes).unwrap().project;
    assert_eq!(back.model().assembly(), &AssemblyPlan::default());
    assert_eq!(back.model().rebuild().unwrap().placed().len(), 2);
}

fn rejected(change: impl FnOnce(&mut Value)) -> ModelReadError {
    let bytes = save_project_bytes(&project(mechanism())).unwrap().bytes;
    let mut files = zipped::unzipped(&bytes);
    let mut model: Value = serde_json::from_slice(&files["model.json"]).unwrap();
    change(&mut model);
    let mut text = serde_json::to_vec_pretty(&model).unwrap();
    text.push(b'\n');
    files.insert("model.json".into(), text);
    zipped::relist(&mut files, "model.json");
    match open_project_bytes(&zipped::zipped(&files)) {
        Err(OpenError::Model(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn graph_and_rule_errors_are_rejected_on_read() {
    let missing =
        rejected(|model| model["subassemblies"][0]["mates"][0]["moves"]["of"] = json!("absent"));
    assert!(matches!(
        missing,
        ModelReadError::Model(ModelError::Assembly(SubassemblyError::Path(_)))
    ));
    let cycle = rejected(|model| {
        model["subassemblies"][0]["occurrences"][0]["target"] = json!({"subassembly":"Stage"})
    });
    assert!(matches!(
        cycle,
        ModelReadError::Model(ModelError::Assembly(SubassemblyError::Cycle(_)))
    ));
    let empty =
        rejected(|model| model["couplings"][1]["rule"]["motion_limit"]["occurrence"] = json!(""));
    assert!(matches!(
        empty,
        ModelReadError::Model(ModelError::Assembly(SubassemblyError::EmptyPath))
    ));
    let repeated = rejected(|model| {
        model["couplings"][0]["rule"]["rigid_group"]["members"] = json!(["ground", "ground"])
    });
    assert!(matches!(
        repeated,
        ModelReadError::Model(ModelError::Assembly(SubassemblyError::Coupling(
            CouplingError::Members(_)
        )))
    ));
}

#[test]
fn a_mate_cannot_move_one_rigid_member_alone() {
    let model = mechanism();
    let mut plan = model.assembly().clone();
    plan.subassemblies[0].couplings.push(coupling(
        "lock",
        CouplingRule::RigidGroup {
            members: vec![path("ground"), path("left_pin")],
        },
    ));
    assert!(matches!(
        model.with_assembly(plan).unwrap().rebuild(),
        Err(RebuildError::Assembly(SubassemblyError::Coupling(
            CouplingError::NotRigid(_)
        )))
    ));
}
