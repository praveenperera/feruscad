//! Kernel losses must survive strict refusal and checked fixed export.
#[path = "shared/parametric.rs"]
#[allow(dead_code)]
mod common;
use PlannedPart as P;
use common::*;
use feruscad_exchange::{Outcome, ParametricEditability, ParametricExportError, export_parametric};
use feruscad_files::parametric::freeform_topo as free;
use feruscad_files::parametric::joinery::Joinery;
use feruscad_files::parametric::surface_detail as detail;
use feruscad_files::parametric::*;
use feruscad_kernel::{FaceName, LatticeSurface};

fn check(part: P, expected: &[(&str, &str)]) {
    let built = model(ModelParts {
        parts: vec![part],
        ..Default::default()
    })
    .rebuild()
    .unwrap_or_else(|e| panic!("{expected:?}: {e}"));
    let solid = &built.parts()[0].single_body().unwrap().solid;
    for &(writer, format) in WRITERS {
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

fn heights() -> Vec<Vec<Formula>> {
    vec![vec![mm(0.), mm(1.)], vec![mm(0.5), mm(0.)]]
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
fn cube() -> Operand {
    Operand::Prism {
        on: PlannedPlane::xy(),
        sketch: square(8.),
        height: mm(8.),
    }
}
fn shift() -> PlannedTransform {
    PlannedTransform::Translate([5., 5., 5.].map(mm))
}

#[test]
fn meshes_and_relief() {
    let points = || {
        [[0., 0., 0.], [6., 0., 0.], [0., 6., 0.], [0., 0., 5.]]
            .map(|p| p.map(mm))
            .to_vec()
    };
    for (kind, shape) in [
        (
            "polyhedron",
            P::polyhedron(
                points(),
                vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![2, 0, 3]],
            ),
        ),
        ("point_hull", P::point_hull(points())),
        (
            "relief",
            P::relief(heights(), None, Some(mm(3.)), Formula::number(2.), mm(1.)),
        ),
    ] {
        check(
            P::wave2e(key("part"), key("base"), shape, vec![]),
            &[("base", kind)],
        );
    }
}

#[test]
fn voxel_operands() {
    let sample = || P::sampling_across(Formula::number(8.), None);
    let ball = || {
        Operand::Construction(Box::new(PlannedBody {
            name: key("tool"),
            first: FirstFeature {
                name: key("ball"),
                work: FirstWork::Shape(PlannedShape::Sphere {
                    center: [4.2, 3.7, 7.6].map(mm),
                    radius: mm(3.),
                }),
            },
            then: vec![],
        }))
    };
    for (kind, shape) in [
        ("voxel_join", P::voxel_join(ball(), cube(), sample())),
        ("voxel_cut", P::voxel_cut(cube(), ball(), sample())),
        ("voxel_common", P::voxel_common(cube(), ball(), sample())),
    ] {
        check(
            P::wave2e(key("part"), key("base"), shape, vec![]),
            &[("base", kind), ("ball", "sphere"), ("base", "path")],
        );
    }
}

#[test]
fn lattice_operands() {
    let sample = || P::sampling_across(Formula::number(8.), None);
    for (kind, shape) in [
        (
            "lattice",
            P::lattice(cube(), LatticeSurface::Gyroid, mm(8.), mm(2.), sample()),
        ),
        (
            "infill",
            P::infill(
                cube(),
                LatticeSurface::Diamond,
                mm(8.),
                mm(2.),
                mm(2.),
                sample(),
            ),
        ),
    ] {
        check(
            P::wave2e(key("part"), key("base"), shape, vec![]),
            &[("base", kind), ("base", "path")],
        );
    }
}

#[test]
fn stock_operations() {
    let sample = || P::sampling_across(Formula::number(8.), None);
    let end = || FaceName::feature("stock").end();
    for (kind, op) in [
        (
            "any_shell",
            P::any_shell(vec![end()], mm(1.), Some(mm(0.25))),
        ),
        ("any_hollow", P::any_hollow(mm(1.), None)),
        (
            "any_shell_around",
            P::any_shell_around(vec![end()], mm(1.), None),
        ),
        ("any_offset", P::any_offset(mm(-1.), Some(mm(0.25)))),
        ("voxel_offset", P::voxel_offset(mm(1.), sample())),
        ("voxel_shell", P::voxel_shell(mm(2.), sample())),
        ("simplify", P::simplify()),
        (
            "fewer_triangles",
            P::fewer_triangles(mm(0.1), Formula::degrees(45.)),
        ),
        (
            "relief_cut",
            P::relief_cut(
                Support::face_with_offset(end(), mm(-0.5)),
                heights(),
                Some(mm(3.)),
                Some(mm(4.)),
                Formula::number(1.),
                mm(1.),
            ),
        ),
    ] {
        check(
            P::wave2e(
                key("part"),
                key("stock"),
                P::stock(cube()),
                vec![(key("edit"), op)],
            ),
            &[("stock", "stock"), ("edit", kind)],
        );
    }
}

#[test]
fn nested_recipes_name_every_solid_and_detail() {
    let stock = || Box::new(SurfaceSolid::Stock(Box::new(cube())));
    let cut = SurfaceSolid::Boolean {
        base: stock(),
        op: Boolean::Cut,
        tool: Box::new(SurfaceSolid::Moved {
            base: stock(),
            by: shift(),
        }),
    };
    let window = detail::SurfaceDetail::Drawn {
        drawing: detail::PlannedDrawing::Sketch(Box::new(square(2.))),
        on: detail::PlannedSkin {
            of: detail::SkinSource::Current,
            at: [0., 4., 3.].map(mm),
            up: PlannedDirection::Cardinal(CardinalAxis::PosZ),
            reach: detail::SkinReach::Face,
        },
        side: detail::DetailSide::Engraved,
        depth: mm(1.),
    };
    check(
        P::wave2e(
            key("part"),
            key("base"),
            P::surface_solid(Box::new(cut)),
            vec![(key("window"), P::detail(Box::new(window)))],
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
fn joinery_and_freeform_bodies() {
    let stock = || Box::new(Joinery::Stock(Box::new(cube())));
    let joined = Joinery::Boolean {
        base: stock(),
        op: Boolean::Join,
        tool: Box::new(Joinery::Move {
            stock: stock(),
            by: shift(),
        }),
    };
    let tapered = free::FreeformBody::ShapedExtrude {
        section: free::Section(PlannedSection {
            on: PlannedPlane::xy(),
            sketch: square(8.),
        }),
        height: free::Positive(mm(6.)),
        twist: free::Turn(Formula::degrees(0.)),
        end_scale: free::Number(Formula::number(0.5)),
        eased: false,
        taper: free::Turn(Formula::degrees(0.)),
        back: free::Distance(mm(0.)),
    };
    let cases: [(_, &[(&str, &str)]); 2] = [
        (
            P::joinery(Box::new(joined)),
            &[
                ("base", "boolean"),
                ("base", "move"),
                ("base", "stock"),
                ("base", "path"),
            ],
        ),
        (
            P::freeform(Box::new(tapered)),
            &[("base", "shaped_extrude"), ("base", "path")],
        ),
    ];
    for (shape, expected) in cases {
        check(P::wave2e(key("part"), key("base"), shape, vec![]), expected);
    }
}

// Four slivers in this grid-aligned cut lack verified planar supports.
#[cfg(feature = "fusion")]
#[test]
fn fusion_refuses_unresolved_slivers() {
    let ball = Operand::Shape(PlannedShape::Sphere {
        center: [4., 4., 8.].map(mm),
        radius: mm(3.),
    });
    let cut = P::voxel_cut(cube(), ball, P::sampling_across(Formula::number(8.), None));
    let built = model(ModelParts {
        parts: vec![P::wave2e(key("part"), key("base"), cut, vec![])],
        ..Default::default()
    })
    .rebuild()
    .unwrap();
    assert!(matches!(
        export_parametric(&built, &key("part"), feruscad_exchange::ParametricTarget::Fusion, HistoryMode::AllowFixed),
        Err(ParametricExportError::Fusion(feruscad_exchange::FusionExportError::Unsupported(why))) if why.contains("missing exact face")
    ));
}
