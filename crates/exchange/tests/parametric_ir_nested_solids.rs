//! Kernel losses must survive strict refusal and checked fixed export.
#[path = "shared/parametric.rs"]
#[allow(dead_code)]
mod common;
use PlannedPart as P;
use common::*;
use feruscad_exchange::{
    Format, Outcome, ParametricEditability, ParametricExportError, ParametricTarget as Writer,
    export_parametric,
};
use feruscad_files::parametric::freeform_topo::LatticeKind;
use feruscad_files::parametric::solid_op::{ReliefMap, Shaping};
use feruscad_files::parametric::surface_detail as detail;
use feruscad_files::parametric::terms::{
    Area, Cells, Distance, Face, Number, Outline, Planned, Point, Positive, Rest, Turn, Way,
};
use feruscad_files::parametric::*;
use feruscad_kernel::FaceName;

fn check(part: P, expected: &[(&str, &str)]) {
    check_with(WRITERS, part, expected);
}

fn check_with(writers: &[(Writer, Format)], part: P, expected: &[(&str, &str)]) {
    let built = model(ModelParts {
        parts: vec![part],
        ..Default::default()
    })
    .rebuild()
    .unwrap_or_else(|e| panic!("{expected:?}: {e}"));
    let solid = &built.parts()[0].single_body().unwrap().solid;
    for &(writer, format) in writers {
        let export = |mode| export_parametric(&built, &key("part"), writer, mode);
        let Err(ParametricExportError::StrictHistoryRefused {
            target, reasons, ..
        }) = export(HistoryMode::Strict)
        else {
            panic!("{writer:?} should refuse {expected:?}")
        };
        assert_eq!(target, writer);
        let file = export(HistoryMode::AllowFixed)
            .unwrap_or_else(|e| panic!("{writer:?} {expected:?}: {e:?}"));
        assert_eq!(file.editability, ParametricEditability::CheckedFixedSolid);
        for items in [&reasons, &file.transfers] {
            assert!(
                !items
                    .iter()
                    .any(|t| t.reason.starts_with("unknown_kernel_"))
            );
            for &(id, kind) in expected {
                let property = if kind == "path" {
                    "profile"
                } else {
                    "operation"
                };
                assert!(
                    items.iter().any(|t| t.item == id
                        && t.property == property
                        && t.reason == kind
                        && t.outcome == Outcome::Unsupported),
                    "{writer:?} missing {id} / {kind}"
                );
            }
        }
        readback(&file, format, solid).topology().unwrap();
    }
}

fn heights() -> Vec<Vec<Distance<Planned>>> {
    [[0., 1.], [0.5, 0.]]
        .map(|row| row.map(|z| Distance(mm(z))).to_vec())
        .to_vec()
}
fn cells() -> Cells<Planned> {
    Cells(PlannedSampling::Across {
        cells: Formula::number(8.),
        padding: None,
    })
}
fn square(size: f64) -> PlannedSketch {
    PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(PlannedProfile2d::Path {
            start: xy(0., 0.),
            segments: [xy(size, 0.), xy(size, size), xy(0., size)]
                .map(|[x, y]| PlannedSegment2d::LineTo { x, y })
                .to_vec(),
            closed: true,
        })),
        vec![],
    )
    .unwrap()
}
fn cube() -> PlannedSolid {
    PlannedSolid::stock(Operand::Prism {
        on: PlannedPlane::xy(),
        sketch: square(8.),
        height: mm(8.),
    })
}
fn voxel(base: PlannedSolid, op: Boolean, tool: PlannedSolid) -> PlannedSolid {
    SolidOp::Voxel {
        base: base.into(),
        op,
        tool: tool.into(),
        sampling: cells(),
    }
}
fn shift() -> PlannedTransform {
    PlannedTransform::Translate([5., 5., 5.].map(mm))
}

#[test]
fn meshes_and_relief() {
    let points = || {
        [[0., 0., 0.], [6., 0., 0.], [0., 6., 0.], [0., 0., 5.]]
            .map(|p| Point(p.map(mm)))
            .to_vec()
    };
    for (kind, shape) in [
        (
            "polyhedron",
            SolidOp::Polyhedron {
                points: points(),
                faces: vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![2, 0, 3]],
            },
        ),
        ("point_hull", SolidOp::PointHull { points: points() }),
        (
            "relief",
            SolidOp::Relief {
                map: ReliefMap {
                    heights: heights(),
                    width: None,
                    depth: Some(Positive(mm(3.))),
                    scale_z: Number(Formula::number(2.)),
                    base: Positive(mm(1.)),
                },
            },
        ),
    ] {
        check(
            P::from_steps(key("part"), key("base"), shape, vec![]),
            &[("base", kind)],
        );
    }
}

#[test]
fn voxel_operands() {
    let ball = || {
        PlannedSolid::stock(Operand::Construction(Box::new(PlannedBody {
            name: key("tool"),
            first: FirstFeature {
                name: key("ball"),
                work: FirstWork::Shape(PlannedShape::Sphere {
                    center: [4.2, 3.7, 7.6].map(mm),
                    radius: mm(3.),
                }),
            },
            then: vec![],
        })))
    };
    for (kind, shape) in [
        ("voxel_join", voxel(ball(), Boolean::Join, cube())),
        ("voxel_cut", voxel(cube(), Boolean::Cut, ball())),
        ("voxel_common", voxel(cube(), Boolean::Common, ball())),
    ] {
        check(
            P::from_steps(key("part"), key("base"), shape, vec![]),
            &[("base", kind), ("ball", "sphere"), ("base", "path")],
        );
    }
}

#[test]
fn lattice_operands() {
    for (kind, edit) in [
        (
            "lattice",
            SolidEdit::Lattice {
                kind: LatticeKind::Gyroid,
                period: Positive(mm(8.)),
                wall: Positive(mm(2.)),
                sampling: cells(),
            },
        ),
        (
            "infill",
            SolidEdit::Infill {
                kind: LatticeKind::Diamond,
                period: Positive(mm(8.)),
                lattice_wall: Positive(mm(2.)),
                shell_wall: Positive(mm(2.)),
                sampling: cells(),
            },
        ),
    ] {
        check(
            P::from_steps(key("part"), key("base"), cube().edited(edit), vec![]),
            &[("base", kind), ("base", "path")],
        );
    }
}

#[test]
fn stock_operations() {
    let end = || FaceName::feature("stock").end();
    for (kind, op) in [
        (
            "any_shell",
            SolidEdit::AnyShell {
                open: vec![Face(end())],
                thickness: Positive(mm(1.)),
                cell: Some(Positive(mm(0.25))),
            },
        ),
        (
            "any_hollow",
            SolidEdit::AnyHollow {
                thickness: Positive(mm(1.)),
                cell: None,
            },
        ),
        (
            "any_shell_around",
            SolidEdit::AnyShellAround {
                open: vec![Face(end())],
                thickness: Positive(mm(1.)),
                cell: None,
            },
        ),
        (
            "any_offset",
            SolidEdit::AnyOffset {
                distance: Distance(mm(-1.)),
                cell: Some(Positive(mm(0.25))),
            },
        ),
        (
            "voxel_offset",
            SolidEdit::VoxelOffset {
                distance: Distance(mm(1.)),
                sampling: cells(),
            },
        ),
        (
            "voxel_shell",
            SolidEdit::VoxelShell {
                wall: Positive(mm(2.)),
                sampling: cells(),
            },
        ),
        ("simplify", SolidEdit::Simplify {}),
        (
            "fewer_triangles",
            SolidEdit::FewerTriangles {
                within: Positive(mm(0.1)),
                sharp: Turn(Formula::degrees(45.)),
            },
        ),
        (
            "relief_cut",
            SolidEdit::ReliefCut {
                on: Rest(Support::face_with_offset(end(), mm(-0.5))),
                map: ReliefMap {
                    heights: heights(),
                    width: Some(Positive(mm(3.))),
                    depth: Some(Positive(mm(4.))),
                    scale_z: Number(Formula::number(1.)),
                    base: Positive(mm(1.)),
                },
            },
        ),
    ] {
        check(
            P::from_steps(key("part"), key("stock"), cube(), vec![(key("edit"), op)]),
            &[("stock", "stock"), ("edit", kind)],
        );
    }
}

#[test]
fn nested_recipes_name_every_solid_and_detail() {
    let window = detail::SurfaceDetail::Drawn {
        drawing: Outline(square(2.).into()),
        on: detail::PlannedSkin {
            of: detail::SkinSource::Current {},
            at: Point([0., 4., 3.].map(mm)),
            up: Way(PlannedDirection::Cardinal(CardinalAxis::PosZ)),
            reach: detail::SkinReach::Face,
        },
        side: detail::DetailSide::Engraved,
        depth: Positive(mm(1.)),
    };
    check(
        P::from_steps(
            key("part"),
            key("base"),
            cube().with(Boolean::Cut, cube().moved(shift())),
            vec![(key("window"), SolidEdit::Detail { detail: window })],
        ),
        &[
            ("base", "surface_boolean"),
            ("base", "surface_motion"),
            ("base", "surface_stock"),
            ("base", "path"),
            ("window", "engraved"),
            ("window", "path"),
        ],
    );
}

#[test]
fn tapered_extrusions() {
    let section = PlannedSection {
        on: PlannedPlane::xy(),
        sketch: square(8.),
    };
    let tapered = SolidOp::Extrude {
        area: Area(section.into()),
        height: Distance(mm(6.)),
        shaping: Some(Shaping {
            twist: Turn(Formula::degrees(0.)),
            end_scale: Number(Formula::number(0.5)),
            eased: false,
            taper: Turn(Formula::degrees(0.)),
            back: Distance(mm(0.)),
        }),
    };
    check(
        P::from_steps(key("part"), key("base"), tapered, vec![]),
        &[("base", "shaped_extrude"), ("base", "path")],
    );
}

#[test]
fn only_fusion_keeps_the_steps_of_joined_solids() {
    let joined = || {
        let solid = cube().with(Boolean::Join, cube().moved(shift()));
        P::from_steps(key("part"), key("base"), solid, vec![])
    };
    let others: Vec<_> = WRITERS
        .iter()
        .copied()
        .filter(|(_, format)| *format != Format::F3d)
        .collect();
    check_with(
        &others,
        joined(),
        &[
            ("base", "surface_boolean"),
            ("base", "surface_motion"),
            ("base", "surface_stock"),
            ("base", "path"),
        ],
    );
    #[cfg(feature = "fusion")]
    {
        let built = model(ModelParts {
            parts: vec![joined()],
            ..Default::default()
        })
        .rebuild()
        .unwrap();
        let file = export_parametric(&built, &key("part"), Writer::Fusion, HistoryMode::Strict);
        let file = file.unwrap();
        assert_eq!(file.editability, ParametricEditability::EditableHistory);
        let lost: Vec<_> = file
            .transfers
            .iter()
            .filter(|t| t.outcome == Outcome::Unsupported && t.reason != "fusion_encoder_notice")
            .collect();
        assert!(lost.is_empty(), "{lost:?}");
    }
}

#[test]
fn seams_of_a_whole_solid_are_a_loss() {
    let seam = PlannedSeam {
        plane: PlannedPlane::xy_offset(mm(4.)),
        joint: Picked::always(SeamJoint::Flat),
    };
    let split = PlannedSplit::new(PlannedSeams::Listed(vec![seam])).unwrap();
    check(
        P::from_steps(key("part"), key("base"), cube(), vec![]).with_split(split),
        &[("part", "split_seams"), ("base", "stock"), ("base", "path")],
    );
}

// Four slivers in this grid-aligned cut lack verified planar supports.
#[cfg(feature = "fusion")]
#[test]
fn fusion_refuses_unresolved_slivers() {
    let ball = PlannedSolid::stock(Operand::Shape(PlannedShape::Sphere {
        center: [4., 4., 8.].map(mm),
        radius: mm(3.),
    }));
    let cut = voxel(cube(), Boolean::Cut, ball);
    let built = model(ModelParts {
        parts: vec![P::from_steps(key("part"), key("base"), cut, vec![])],
        ..Default::default()
    })
    .rebuild()
    .unwrap();
    assert!(matches!(
        export_parametric(&built, &key("part"), feruscad_exchange::ParametricTarget::Fusion, HistoryMode::AllowFixed),
        Err(ParametricExportError::Fusion(feruscad_exchange::FusionExportError::Unsupported(why))) if why.contains("missing exact face")
    ));
}
