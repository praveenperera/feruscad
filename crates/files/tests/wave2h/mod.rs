use PlannedPart as P;
use feruscad_files::parametric::*;
use feruscad_kernel::{FaceName, LatticeSurface, v2};

pub fn key(name: &str) -> Key {
    name.parse().unwrap()
}
fn mm(x: f64) -> Formula {
    Formula::mm(x)
}
fn n(x: f64) -> Formula {
    Formula::number(x)
}
fn driver(name: &str) -> Formula {
    Formula::of(&key(name))
}
fn block(z: f64, height: Formula) -> Operand {
    let center = key("center");
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(4., 4.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: mm(4.),
            y: mm(4.),
        }],
        PlannedLoop::RoundedRectangle {
            center,
            width: mm(8.),
            height: mm(8.),
            radius: mm(0.),
        },
        vec![],
    )
    .unwrap();
    Operand::Prism {
        on: PlannedPlane::xy_offset(mm(z)),
        sketch,
        height,
    }
}
fn cube() -> Operand {
    block(0., mm(8.))
}
fn points(name: &str) -> Vec<[Formula; 3]> {
    vec![
        [0., 0., 0.].map(mm),
        [6., 0., 0.].map(mm),
        [0., 6., 0.].map(mm),
        [mm(0.), mm(0.), driver(name) * 5.],
    ]
}
fn heights(z: Formula) -> Vec<Vec<Formula>> {
    vec![vec![mm(0.), z], vec![mm(0.5), mm(0.)]]
}
pub fn model() -> ParametricModel {
    let cell = || P::sampling_cell(mm(0.4), None);
    let open = || vec![FaceName::feature("stock").end()];
    let mut parts = Vec::new();
    let mut add = |name: &str, shape, op: Option<_>| {
        parts.push(P::wave2e(
            key(name),
            key("stock"),
            shape,
            op.into_iter().map(|o| (key("edit"), o)).collect(),
        ));
    };
    add(
        "poly",
        P::polyhedron(
            points("poly"),
            vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![2, 0, 3]],
        ),
        None,
    );
    add("hull", P::point_hull(points("hull")), None);
    add(
        "terrain",
        P::relief(
            heights(driver("terrain")),
            None,
            Some(mm(3.)),
            n(2.),
            mm(1.),
        ),
        None,
    );
    add(
        "join",
        P::voxel_join(
            cube(),
            block(4., mm(8.)),
            P::sampling_cell(driver("join") * 0.5, Some(n(3.))),
        ),
        None,
    );
    add(
        "cut",
        P::voxel_cut(
            cube(),
            block(4., driver("cut") * 2.),
            P::sampling_across(n(16.), Some(n(2.))),
        ),
        None,
    );
    add(
        "common",
        P::voxel_common(cube(), block(4., driver("common") * 2.), cell()),
        None,
    );
    add(
        "lattice",
        P::lattice(
            cube(),
            LatticeSurface::Gyroid,
            driver("lattice") * 8.,
            mm(1.),
            cell(),
        ),
        None,
    );
    add(
        "infill",
        P::infill(
            cube(),
            LatticeSurface::Diamond,
            mm(8.),
            mm(1.),
            driver("infill"),
            cell(),
        ),
        None,
    );
    let stock = || P::stock(cube());
    add(
        "shell",
        stock(),
        Some(P::any_shell(open(), driver("shell"), Some(mm(0.25)))),
    );
    add(
        "hollow",
        stock(),
        Some(P::any_hollow(driver("hollow"), None)),
    );
    add(
        "around",
        stock(),
        Some(P::any_shell_around(open(), driver("around"), None)),
    );
    add(
        "offset",
        stock(),
        Some(P::any_offset(driver("offset") * -1., Some(mm(0.25)))),
    );
    add(
        "grow",
        stock(),
        Some(P::voxel_offset(driver("grow"), cell())),
    );
    add(
        "skin",
        stock(),
        Some(P::voxel_shell(driver("skin"), cell())),
    );
    add(
        "simplify",
        P::stock(block(0., driver("simplify") * 8.)),
        Some(P::simplify()),
    );
    add(
        "fewer",
        P::stock(Operand::Shape(PlannedShape::Sphere {
            center: [0.; 3].map(mm),
            radius: mm(5.),
        })),
        Some(P::fewer_triangles(
            driver("fewer") * 0.1,
            Formula::degrees(45.),
        )),
    );
    add(
        "carve",
        stock(),
        Some(P::relief_cut(
            Support::face_with_offset(open().remove(0), mm(-0.5)),
            heights(mm(1.)),
            Some(mm(3.)),
            Some(mm(4.)),
            n(1.),
            driver("carve"),
        )),
    );
    let parameters =
        Parameters::new(parts.iter().map(|p| (p.name.clone(), mm(1.))).collect()).unwrap();
    ParametricModel::new(
        key("design"),
        ModelParts {
            parts,
            parameters,
            ..Default::default()
        },
    )
    .unwrap()
}
