//! Offline verification of native coils and refusal of missing end turns.
#![cfg(feature = "fusion")]
#[path = "shared/fusion_replay.rs"]
mod fusion_replay;

use feruscad_exchange::{
    FusionEditability, FusionExportError, Outcome, write_fusion, write_fusion_spring,
};
use feruscad_files::parametric::*;
use feruscad_kernel::{
    CompressionSpec, Hand, Solid, SpringEnds, SpringRise, SpringShape, SpringWire, Tolerance, V3,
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

fn end_faces(solid: &Solid) -> Vec<(V3, f64)> {
    let mut flats = Vec::new();
    for face in solid.topology().unwrap().faces() {
        if let feruscad_kernel::Surface::Flat { outward, .. } = face.surface() {
            flats.push((outward.vector(), face.area()));
        }
    }
    flats.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
    flats
}

#[test]
fn replay_open_coils_after_independent_edits() {
    for ends in [SpringEnds::Open, SpringEnds::OpenGround] {
        let original = spec(ends);
        let out = write_fusion_spring(&original, HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, FusionEditability::EditableHistory);
        assert!(
            out.transfers
                .iter()
                .any(|t| t.consequence.as_deref() == Some("Coil"))
        );
        for (reason, words) in [
            ("coil_limits", "pitch <= wire_diameter"),
            ("coil_limits", "solid height"),
            (
                "coil_native_validation",
                "pending live Autodesk Fusion validation",
            ),
        ] {
            assert!(out.transfers.iter().any(|t| t.reason == reason
                && t.consequence.as_deref().is_some_and(|s| s.contains(words))));
        }
        let file = fusion_replay::Archive::read(&out.bytes);
        for (edits, edited) in [
            (vec![], original),
            (
                vec![("pitch", 4.)],
                CompressionSpec {
                    rise: SpringRise::Pitch(4.),
                    ..original
                },
            ),
            (
                vec![("wire_diameter", 1.3)],
                CompressionSpec {
                    wire: SpringWire::Round(1.3),
                    ..original
                },
            ),
            (
                vec![("coil_diameter", 11.)],
                CompressionSpec {
                    coil: 11.,
                    ..original
                },
            ),
            (
                vec![("turns", 4.5)],
                CompressionSpec {
                    turns: 4.5,
                    ..original
                },
            ),
        ] {
            let expected = feruscad_kernel::compression_spring(&edited)
                .unwrap()
                .solid()
                .unwrap();
            let actual = file.solid(&edits);
            let label = format!("{ends:?} {edits:?}");
            assert!(
                (expected.volume() - actual.volume()).abs() < 1e-6,
                "{label}"
            );
            let (a, b) = (expected.bounds(), actual.bounds());
            assert!(
                a.low.distance_to(b.low) < 1e-6 && a.high.distance_to(b.high) < 1e-6,
                "{label}"
            );
            let (a, b) = (end_faces(&expected), end_faces(&actual));
            assert_eq!(a.len(), b.len(), "{label}");
            for ((n, area), (m, other)) in a.into_iter().zip(b) {
                assert!(
                    n.distance_to(m) < 1e-6 && (area - other).abs() < 1e-6,
                    "{label}"
                );
            }
        }
    }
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
