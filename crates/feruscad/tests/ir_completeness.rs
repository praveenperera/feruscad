//! Construction replay in the SDK and capture in the shared IR are separate claims
use std::collections::HashSet;

use feruscad::{
    BodyConstruction, ConstructionClass, ConstructionNode, Design, Direction, Drill, FileUnit,
    MeshFile, OperationKind, Origin, Part, Point3, Printer, Solid, mm, write_stl_text,
};
use feruscad_files::{FixedReason, Step};

#[derive(Debug, PartialEq, Eq)]
enum SdkStatus {
    ReplayableInSharedIr,
    TrackedSdkGap { rank: u8, reason: &'static str },
    GenuineFixedInput,
}

fn status(kind: OperationKind) -> SdkStatus {
    use OperationKind::*;
    let (rank, reason) = match kind {
        Import => return SdkStatus::GenuineFixedInput,
        Block => (2, "block sizes replay in the SDK only"),
        Kernel | Cylinder | Cone | Sphere | Torus | Extrude | Polyhedron | PointHull
        | VoxelRepair => (2, "source stock lacks a shared parametric definition"),
        Join | Cut | Common | Pocket | Boss | Punch | ExtrudeTo | Hull | Minkowski | VoxelJoin
        | VoxelCut | VoxelCommon | Part | Split | Lap | Pin | Joint | Snap | PocketTool | Latch
        | BentJoint | JointJoin | JointCut | WithLatch => (
            2,
            "operands and named bodies need shared construction references",
        ),
        Move | Mirror | Resize | Stretch | MoveFaces | PushFaces | MoveFeature => {
            (3, "frame or displacement lacks a live reference")
        }
        Row | Grid | Circle => (4, "copies need a shared seed and spacing"),
        Raised | Engraved | Pierced | RaisedAlong | EngravedAlong | Texture | Inlay | Grip
        | Relief | ReliefCut => (8, "profile or surface detail lacks editable geometry"),
        ThreadedRod | ThreadCutter | ThreadRidge | Gear | GearDrive | StepDrive
        | PlanetaryGears | Spring => (9, "mechanical dimensions require a new source evaluation"),
        Revolve | ShapedExtrude | BeveledExtrude | Loft | Sweep | Pipe | RoundedPipe
        | FreeSurface | Roof | Bar | Frame | Implicit | Shell | ShellAround | Hollow | Offset
        | Thicken | Draft | AnyShell | AnyHollow | AnyOffset | AnyShellAround | TrimFrame
        | VoxelOffset | VoxelShell | Infill | Lattice | Blend => {
            (10, "sections, guides or walls need typed replay")
        }
        Drill => (11, "SDK drill records lack shared parameter bindings"),
        Simplify | FewerTriangles | Fillet | FilletEach | VaryingFillet | Chamfer
        | UnevenChamfer | RemoveFaces | ResizeFeature | ChangeEdge => (
            11,
            "face and edge selections need replay across topology changes",
        ),
    };
    SdkStatus::TrackedSdkGap { rank, reason }
}

#[test]
fn every_registered_operation_has_a_shared_ir_disposition() {
    let mut seen = HashSet::new();
    let mut gaps = 0;
    for &kind in OperationKind::ALL {
        assert!(seen.insert(kind), "duplicate {kind:?}");
        match status(kind) {
            SdkStatus::GenuineFixedInput => assert_eq!(kind, OperationKind::Import),
            SdkStatus::TrackedSdkGap { rank, reason } => {
                assert!(
                    (2..=11).contains(&rank) && !reason.trim().is_empty(),
                    "{kind:?}"
                );
                gaps += 1;
            }
            SdkStatus::ReplayableInSharedIr => {
                panic!("supply an edit and replay fixture for {kind:?}")
            }
        }
    }
    assert_eq!((seen.len(), gaps), (102, 101));
}

fn expect_gap(solid: &Solid, kind: OperationKind, class: ConstructionClass, rank: u8) {
    let design = Design::new(
        &Printer::unmeasured(),
        vec![Part::new("sample", solid).unwrap()],
        vec![],
        vec![],
    )
    .unwrap();
    let document = design.document();
    // make a new construction payload visible to this gate
    let [BodyConstruction { definition, node }] = document.construction() else {
        panic!("expected a single body definition")
    };
    assert_eq!(*definition, solid.definition_id());
    assert_eq!(node.operation(), Some(kind));
    assert_eq!(node.class(), class);
    assert!(
        matches!(status(kind), SdkStatus::TrackedSdkGap { rank: r, .. } if r == rank),
        "promote {kind:?} to a shared IR edit and replay test"
    );
}

#[test]
fn sdk_drill_replay_still_ends_in_numeric_history() {
    let plate = |height| Solid::block(mm(60.), mm(40.), mm(height), Point3::ORIGIN).unwrap();
    let drill = |height| {
        plate(height)
            .drill(Drill::through(
                Point3::new(mm(10.), mm(0.), mm(height / 2.)),
                -Direction::Z,
                mm(3.),
            ))
            .unwrap()
    };
    let original = drill(10.);
    let edited = original.with_plate_thickness(mm(16.)).unwrap();
    let rebuilt = drill(16.);
    assert_eq!(edited.bounds(), rebuilt.bounds());
    assert!((edited.volume().in_mm3() - rebuilt.volume().in_mm3()).abs() < 1e-5);
    assert_ne!(original.definition_id(), edited.definition_id());
    expect_gap(
        &plate(10.),
        OperationKind::Block,
        ConstructionClass::Replayable,
        2,
    );
    for solid in [&original, &edited] {
        expect_gap(
            solid,
            OperationKind::Drill,
            ConstructionClass::Replayable,
            11,
        );
        assert!(matches!(
            solid.construction().parent(),
            Some(ConstructionNode::Block(_))
        ));
        assert!(matches!(solid.history().step(), Step::Cut { base, .. }
            if matches!(base.step(), Step::Primitive(_))));
    }
}

#[test]
fn opaque_and_source_required_operations_cannot_pass_as_stock() {
    let post = Solid::cylinder(mm(4.), mm(10.), Point3::ORIGIN).unwrap();
    expect_gap(
        &post,
        OperationKind::Cylinder,
        ConstructionClass::SourceRequired,
        2,
    );
    let moved = post.moved(Point3::new(mm(2.), mm(0.), mm(0.))).unwrap();
    expect_gap(&moved, OperationKind::Move, ConstructionClass::Opaque, 3);
    let ConstructionNode::Operation(record) = moved.construction() else {
        panic!("lost parent")
    };
    assert_eq!(record.parents()[0].definition, post.definition_id());
    assert!(!record.reason.is_empty());
    assert_ne!(status(record.operation), SdkStatus::ReplayableInSharedIr);
    let common = post.common(&moved).unwrap();
    expect_gap(&common, OperationKind::Common, ConstructionClass::Opaque, 2);
    let inputs: Vec<_> = common
        .construction()
        .parents()
        .map(ConstructionNode::operation)
        .collect();
    assert_eq!(
        inputs,
        [Some(OperationKind::Cylinder), Some(OperationKind::Move)]
    );
}

#[test]
fn imported_mesh_retains_its_fixed_origin() {
    let stock = Solid::block(mm(2.), mm(3.), mm(4.), Point3::ORIGIN).unwrap();
    let text = write_stl_text(&[stock], "stock").unwrap();
    let imported = MeshFile::stl(text.as_bytes(), FileUnit::Millimeter)
        .unwrap()
        .solid()
        .unwrap();
    let node = imported.construction();
    assert_eq!(node.origin(), Origin::Imported);
    assert_eq!(node.class(), ConstructionClass::Imported);
    assert_eq!(
        status(node.operation().unwrap()),
        SdkStatus::GenuineFixedInput
    );
    assert!(matches!(
        imported.history().step(),
        Step::Fixed {
            why: FixedReason::Imported,
            ..
        }
    ));
}
