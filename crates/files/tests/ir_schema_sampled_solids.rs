//! Sampled solids, shells and reliefs against the kernel, and what an edit rebuilds.
mod sampled_solids;
use feruscad_files::parametric::freeform_topo::LatticeKind;
use feruscad_files::parametric::solid_op::ReliefMap;
use feruscad_files::parametric::terms::{Cells, Distance, Number, Positive, Rest, Turn};
use feruscad_files::parametric::*;
use feruscad_kernel::{self as k, FaceName, Id, LatticeSurface, Sampling, Solid, v2, v3};
use sampled_solids::{key, model};
const T: k::Tolerance = k::Tolerance::STANDARD;

fn block(z: f64, h: f64) -> Solid {
    let profile = k::Profile::new(
        k::Loop::rectangle(8., 8., k::RectanglePosition::Corner(v2(0., 0.))).unwrap(),
    )
    .unwrap();
    k::extrude(&profile, h, T)
        .unwrap()
        .moved(k::Affine::onto(
            k::Plane::named(k::PlaneName::Xy, z).unwrap(),
        ))
        .unwrap()
}
fn direct(name: &str, x: f64) -> Solid {
    let cube = || block(0., 8.).named("stock").unwrap();
    let open = |s: &Solid| s.choose_named(&FaceName::feature("stock").end()).unwrap();
    let cell = Sampling::cell(0.4).unwrap();
    let lattice = |kind, p| {
        k::Implicit::lattice(
            kind,
            &k::Graded::constant(p).unwrap(),
            &k::LatticeWall::mm(1.).unwrap(),
        )
        .unwrap()
    };
    let points = [
        k::ORIGIN,
        v3(6., 0., 0.),
        v3(0., 6., 0.),
        v3(0., 0., 5. * x),
    ];
    match name {
        "poly" => {
            let faces = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]]
                .map(|f| f.map(k::PointId::new).to_vec());
            Solid::polyhedron(&points.into_iter().collect(), &faces, 0.001).unwrap()
        }
        "hull" => Solid::hull_of_points(&points).unwrap(),
        "terrain" => k::relief(
            &[vec![0., x], vec![0.5, 0.]],
            k::ReliefOptions {
                depth: Some(3.),
                scale_z: 2.,
                ..Default::default()
            },
        )
        .unwrap(),
        "join" => k::voxel_union(
            &cube(),
            &block(4., 8.),
            Sampling::cell(x * 0.5).unwrap().padded(3).unwrap(),
        )
        .unwrap(),
        "cut" => k::voxel_cut(
            &cube(),
            &block(4., x * 2.),
            Sampling::across(16).unwrap().padded(2).unwrap(),
        )
        .unwrap(),
        "common" => k::voxel_intersect(&cube(), &block(4., x * 2.), cell).unwrap(),
        "lattice" => cube()
            .latticed(&lattice(LatticeSurface::Gyroid, x * 8.), cell)
            .unwrap(),
        "infill" => cube()
            .infilled(&lattice(LatticeSurface::Diamond, 8.), x, cell)
            .unwrap(),
        "shell" => {
            let s = cube();
            s.any_shell(&open(&s), x, T, Some(0.25)).unwrap().solid
        }
        "hollow" => cube().any_hollow(x, T, None).unwrap().solid,
        "around" => {
            let s = cube();
            s.any_shell_around(&open(&s), x, T, None).unwrap().solid
        }
        "offset" => cube().any_offset(-x, T, Some(0.25)).unwrap().solid,
        "grow" => cube().voxel_offset(x, cell).unwrap(),
        "skin" => cube().voxel_shell(x, cell).unwrap(),
        "simplify" => block(0., x * 8.).simplified().unwrap(),
        "fewer" => {
            k::sphere(5., Default::default())
                .unwrap()
                .with_fewer_triangles(x * 0.1, &k::FewerOptions { sharp: 45. })
                .unwrap()
                .solid
        }
        "carve" => {
            let tool = k::relief(
                &[vec![0., 1.], vec![0.5, 0.]],
                k::ReliefOptions {
                    width: Some(3.),
                    depth: Some(4.),
                    scale_z: 1.,
                    base: x,
                },
            )
            .unwrap()
            .moved(k::Affine::onto(
                k::Plane::named(k::PlaneName::Xy, 7.5).unwrap(),
            ))
            .unwrap();
            cube().cut(&tool).unwrap()
        }
        _ => panic!("{name}"),
    }
}

fn verify(part: &RebuiltPart, x: f64) -> f64 {
    let actual = &part.single_body().unwrap().solid;
    let expected = direct(part.name.as_str(), x);
    let (a, b) = (actual.bounds(), expected.bounds());
    assert!(
        (actual.volume() - expected.volume()).abs() < 1e-7,
        "{} {} vs {}",
        part.name,
        actual.volume(),
        expected.volume()
    );
    assert!(
        a.low.distance_to(b.low) < 1e-8 && a.high.distance_to(b.high) < 1e-8,
        "{}",
        part.name
    );
    actual.volume()
}

#[test]
fn each_edit_matches_the_kernel_and_only_rebuilds_its_part() {
    let m = model();
    assert_eq!(m.parts().len(), 17);
    let initial = m.rebuild().unwrap();
    for (i, plan) in m.parts().iter().enumerate() {
        let name = &plan.name;
        let before = verify(&initial.parts()[i], 1.);
        let edited = m.with_parameter(name, Formula::mm(1.4)).unwrap();
        let (built, report) = edited.rebuild_from(&initial).unwrap();
        assert_eq!(report.rebuilt_parts, std::slice::from_ref(name));
        assert_eq!(report.reused_parts.len(), 16);
        let after = verify(&built.parts()[i], 1.4);
        assert!((before - after).abs() > 1e-7, "{name} unchanged");
    }
}

#[test]
fn invalid_dimensions_and_grids_are_errors() {
    let m = model();
    assert!(m.with_parameter(&key("join"), Formula::mm(0.)).is_err());
    assert!(
        m.with_parameter(&key("terrain"), Formula::number(1.))
            .is_err()
    );
    let mm = Formula::mm;
    let bad = SolidOp::Relief {
        map: ReliefMap {
            heights: vec![
                vec![Distance(mm(0.)), Distance(mm(1.))],
                vec![Distance(mm(0.))],
            ],
            width: None,
            depth: None,
            scale_z: Number(Formula::number(1.)),
            base: Positive(mm(1.)),
        },
    };
    let part = PlannedPart::from_steps(key("bad"), key("stock"), bad, vec![]);
    assert!(
        ParametricModel::new(
            key("design"),
            ModelParts {
                parts: vec![part],
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn nested_formulas_follow_renames_and_operand_constraints_survive() {
    let m = model();
    for (name, count) in [
        ("join", 2),
        ("cut", 2),
        ("common", 2),
        ("lattice", 1),
        ("infill", 1),
    ] {
        let part = m.parts().iter().find(|p| p.name == key(name)).unwrap();
        assert_eq!(part.constraints().count(), count);
    }
    let value = |s: &str| Formula::of(&key(s));
    let base = Operand::Shape(PlannedShape::Sphere {
        center: [0.; 3].map(Formula::mm),
        radius: value("radius"),
    });
    let infill = SolidEdit::Infill {
        kind: LatticeKind::SchwarzP,
        period: Positive(value("pitch")),
        lattice_wall: Positive(value("wall")),
        shell_wall: Positive(value("skin")),
        sampling: Cells(PlannedSampling::Across {
            cells: value("cells"),
            padding: Some(value("padding")),
        }),
    };
    let cut = SolidEdit::ReliefCut {
        on: Rest(Support::Plane(PlannedPlane::xy_offset(value("offset")))),
        map: ReliefMap {
            heights: vec![vec![Distance(value("height")); 2]; 2],
            width: Some(Positive(value("width"))),
            depth: Some(Positive(value("depth"))),
            scale_z: Number(value("scale")),
            base: Positive(value("base")),
        },
    };
    let part = PlannedPart::from_steps(
        key("part"),
        key("start"),
        PlannedSolid::stock(base).edited(infill),
        vec![
            (key("cut"), cut),
            (
                key("shell"),
                SolidEdit::AnyHollow {
                    thickness: Positive(value("thickness")),
                    cell: Some(Positive(value("cell"))),
                },
            ),
            (
                key("reduce"),
                SolidEdit::FewerTriangles {
                    within: Positive(value("within")),
                    sharp: Turn(value("sharp")),
                },
            ),
        ],
    );
    let names = [
        "radius",
        "cells",
        "padding",
        "pitch",
        "wall",
        "skin",
        "offset",
        "height",
        "width",
        "depth",
        "scale",
        "base",
        "thickness",
        "cell",
        "within",
        "sharp",
    ]
    .map(key);
    assert_eq!(part.parameters(), names.into_iter().collect());
    let renamed = m
        .with_parameter_renamed(&key("terrain"), &key("rise"))
        .unwrap();
    assert!(renamed.parts()[2].parameters().contains(&key("rise")));
}
