//! The Fusion writer refuses compression springs, and says why
#![cfg(feature = "fusion")]

use feruscad_exchange::{FusionExportError, write_fusion};
use feruscad_files::parametric::{
    Boolean, FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Operand, Parameters,
    ParametricModel, PlannedFeature, PlannedMechanical, PlannedPart, PlannedPlane,
    PlannedThreadProfile, StepOrigin, Work,
};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

const SIZES: [(&str, f64); 4] = [("wire", 1.4), ("coil", 10.), ("turns", 3.5), ("rise", 3.8)];

fn spring(on: PlannedPlane) -> PlannedMechanical {
    PlannedMechanical::Spring {
        on,
        wire_diameter: of("wire"),
        coil_diameter: of("coil"),
        turns: of("turns"),
        pitch: of("rise"),
    }
}

fn model(first: PlannedMechanical, then: Vec<PlannedFeature>) -> ParametricModel {
    let sizes = SIZES.map(|(name, value)| {
        let value = match name {
            "turns" => Formula::number(value),
            _ => Formula::mm(value),
        };
        (key(name), value)
    });
    let first = FirstFeature {
        name: key("coil"),
        work: FirstWork::Mechanical(first),
    };
    ParametricModel::new(
        key("design"),
        ModelParts {
            parts: vec![PlannedPart::single(key("spring"), first, then)],
            parameters: Parameters::new(sizes.to_vec()).unwrap(),
            ..Default::default()
        },
    )
    .unwrap()
}

fn refused(model: &ParametricModel, mode: HistoryMode) -> FusionExportError {
    let rebuilt = model.rebuild().unwrap();
    write_fusion(&rebuilt, &key("spring"), mode).unwrap_err()
}

/// The steps that a strict export refuses, with the reasons
fn reasons(model: &ParametricModel) -> Vec<(String, &'static str)> {
    let FusionExportError::StrictHistoryRefused { reasons, .. } =
        refused(model, HistoryMode::Strict)
    else {
        panic!("expected a refusal of the history")
    };
    let all = reasons.into_iter();
    all.map(|own| (own.item, own.reason)).collect()
}

#[test]
fn strict_export_names_the_spring_that_it_refuses() {
    let offset = PlannedPlane::xy_offset(of("rise"));
    for on in [PlannedPlane::xy(), offset] {
        let all = reasons(&model(spring(on), vec![]));
        assert!(all.contains(&("coil".to_owned(), "spring")), "{all:?}");
    }
}

#[test]
fn strict_export_names_the_tool_that_is_a_spring() {
    let rod = PlannedMechanical::ThreadedRod {
        on: PlannedPlane::xy(),
        diameter: Formula::mm(9.),
        pitch: Formula::mm(2.),
        length: Formula::mm(8.),
        clearance: Formula::mm(0.),
        left_hand: false,
        profile: PlannedThreadProfile {
            crest: Formula::number(0.125),
            root: Formula::number(0.25),
            depth: None,
            lead_in: false,
        },
    };
    let join = PlannedFeature {
        name: key("wound"),
        origin: StepOrigin::Authored,
        work: Work::Boolean {
            op: Boolean::Join,
            tool: Operand::Mechanical(spring(PlannedPlane::xy())),
        },
    };
    let all = reasons(&model(rod, vec![join]));
    assert!(all.contains(&("wound".to_owned(), "spring")), "{all:?}");
    assert!(all.iter().all(|(item, _)| item == "wound"), "{all:?}");
}

#[test]
fn a_spring_is_not_stored_as_facets_or_in_a_form_that_fusion_cannot_open() {
    let why = refused(
        &model(spring(PlannedPlane::xy()), vec![]),
        HistoryMode::AllowFixed,
    );
    let FusionExportError::Encoding(why) = why else {
        panic!("{why:?}")
    };
    assert!(why.contains("free-form surface"), "{why}");
}

#[test]
fn sizes_that_make_no_spring_stop_before_the_export() {
    for (name, value, expected) in [
        ("rise", Formula::mm(1.2), "the coils are 1.2 mm apart"),
        ("turns", Formula::number(0.), "turns of coil has invalid"),
        ("coil", Formula::mm(0.), "coil_diameter of coil has invalid"),
        ("coil", Formula::mm(1.), "the path bends with a radius"),
        ("wire", Formula::mm(-1.), "wire_diameter of coil has"),
    ] {
        let model = model(spring(PlannedPlane::xy()), vec![]);
        let why = match model.with_parameter(&key(name), value) {
            Ok(edited) => edited.rebuild().unwrap_err().to_string(),
            Err(why) => why.to_string(),
        };
        assert!(why.contains(expected), "{name}: {why}");
    }
}
