//! Offline verification of native coils and refusal of missing end turns.
#![cfg(feature = "fusion")]
use feruscad_exchange::{
    FusionEditability, FusionExportError, Outcome, write_fusion, write_fusion_spring,
};
use feruscad_files::parametric::*;
use feruscad_kernel::{
    CompressionSpec, Hand, SpringEnds, SpringRise, SpringShape, SpringWire, Tolerance,
};
fn spec(ends: SpringEnds) -> CompressionSpec {
    CompressionSpec {
        wire: SpringWire::Round(1.),
        coil: 9.,
        shape: SpringShape::Even,
        turns: 4.,
        rise: SpringRise::Pitch(3.),
        ends,
        hand: Hand::Right,
        tolerance: Tolerance::STANDARD,
    }
}
#[test]
fn open_ground_coil() {
    let out = write_fusion_spring(&spec(SpringEnds::OpenGround), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, FusionEditability::EditableHistory);
    assert!(
        out.transfers
            .iter()
            .any(|t| t.consequence.as_deref() == Some("Coil"))
    );
}
#[test]
fn open_coil() {
    let out = write_fusion_spring(&spec(SpringEnds::Open), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, FusionEditability::EditableHistory);
}
#[test]
fn refuses_missing_dead_turns() {
    for ends in [SpringEnds::Closed, SpringEnds::ClosedGround] {
        assert!(
            matches!(write_fusion_spring(&spec(ends),HistoryMode::Strict),Err(FusionExportError::Unsupported(reason)) if reason.contains("dead turns"))
        );
    }
    let key = |s: &str| s.parse::<Key>().unwrap();
    let first = FirstFeature {
        name: key("coil"),
        work: FirstWork::Mechanical(PlannedMechanical::Spring {
            on: PlannedPlane::xy(),
            wire_diameter: Formula::mm(1.),
            coil_diameter: Formula::mm(9.),
            turns: Formula::number(4.),
            pitch: Formula::mm(3.),
        }),
    };
    let model = ParametricModel::new(
        key("design"),
        ModelParts {
            parts: vec![PlannedPart::single(key("part"), first, vec![])],
            ..Default::default()
        },
    )
    .unwrap();
    let rebuilt = model.rebuild().unwrap();
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) =
        write_fusion(&rebuilt, &key("part"), HistoryMode::Strict)
    else {
        panic!("closed spring must be refused")
    };
    assert!(
        reasons
            .iter()
            .any(|r| r.reason == "closed_spring_dead_turns" && r.outcome == Outcome::Unsupported)
    );
}
