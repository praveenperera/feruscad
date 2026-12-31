use feruscad_files::parametric::freeform_topo::LatticeKind;
use feruscad_files::parametric::solid_op::ReliefMap;
use feruscad_files::parametric::terms::{
    Cells, Distance, Face, Number, Planned, Point, Positive, Rest, Turn,
};
use feruscad_files::parametric::*;
use feruscad_kernel::{FaceName, v2};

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
fn cube() -> PlannedSolid {
    PlannedSolid::stock(block(0., mm(8.)))
}
fn points(name: &str) -> Vec<Point<Planned>> {
    [
        [0., 0., 0.].map(mm),
        [6., 0., 0.].map(mm),
        [0., 6., 0.].map(mm),
        [mm(0.), mm(0.), driver(name) * 5.],
    ]
    .map(Point)
    .into()
}
fn heights(z: Formula) -> Vec<Vec<Distance<Planned>>> {
    [[mm(0.), z], [mm(0.5), mm(0.)]]
        .map(|row| row.map(Distance).into())
        .into()
}
fn cells(size: Formula, padding: Option<Formula>) -> Cells<Planned> {
    Cells(PlannedSampling::Cell { size, padding })
}
fn voxel(op: Boolean, height: Formula, sampling: Cells<Planned>) -> PlannedSolid {
    SolidOp::Voxel {
        base: cube().into(),
        op,
        tool: PlannedSolid::stock(block(4., height)).into(),
        sampling,
    }
}
pub fn model() -> ParametricModel {
    let cell = || cells(mm(0.4), None);
    let open = || vec![Face(FaceName::feature("stock").end())];
    let mut parts = Vec::new();
    let mut add = |name: &str, shape, op: Option<_>| {
        parts.push(PlannedPart::from_steps(
            key(name),
            key("stock"),
            shape,
            op.into_iter().map(|o| (key("edit"), o)).collect(),
        ));
    };
    add(
        "poly",
        SolidOp::Polyhedron {
            points: points("poly"),
            faces: vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![2, 0, 3]],
        },
        None,
    );
    add(
        "hull",
        SolidOp::PointHull {
            points: points("hull"),
        },
        None,
    );
    add(
        "terrain",
        SolidOp::Relief {
            map: ReliefMap {
                heights: heights(driver("terrain")),
                width: None,
                depth: Some(Positive(mm(3.))),
                scale_z: Number(n(2.)),
                base: Positive(mm(1.)),
            },
        },
        None,
    );
    add(
        "join",
        voxel(
            Boolean::Join,
            mm(8.),
            cells(driver("join") * 0.5, Some(n(3.))),
        ),
        None,
    );
    add(
        "cut",
        voxel(
            Boolean::Cut,
            driver("cut") * 2.,
            Cells(PlannedSampling::Across {
                cells: n(16.),
                padding: Some(n(2.)),
            }),
        ),
        None,
    );
    add(
        "common",
        voxel(Boolean::Common, driver("common") * 2., cell()),
        None,
    );
    add(
        "lattice",
        cube(),
        Some(SolidEdit::Lattice {
            kind: LatticeKind::Gyroid,
            period: Positive(driver("lattice") * 8.),
            wall: Positive(mm(1.)),
            sampling: cell(),
        }),
    );
    add(
        "infill",
        cube(),
        Some(SolidEdit::Infill {
            kind: LatticeKind::Diamond,
            period: Positive(mm(8.)),
            lattice_wall: Positive(mm(1.)),
            shell_wall: Positive(driver("infill")),
            sampling: cell(),
        }),
    );
    add(
        "shell",
        cube(),
        Some(SolidEdit::AnyShell {
            open: open(),
            thickness: Positive(driver("shell")),
            cell: Some(Positive(mm(0.25))),
        }),
    );
    add(
        "hollow",
        cube(),
        Some(SolidEdit::AnyHollow {
            thickness: Positive(driver("hollow")),
            cell: None,
        }),
    );
    add(
        "around",
        cube(),
        Some(SolidEdit::AnyShellAround {
            open: open(),
            thickness: Positive(driver("around")),
            cell: None,
        }),
    );
    add(
        "offset",
        cube(),
        Some(SolidEdit::AnyOffset {
            distance: Distance(driver("offset") * -1.),
            cell: Some(Positive(mm(0.25))),
        }),
    );
    add(
        "grow",
        cube(),
        Some(SolidEdit::VoxelOffset {
            distance: Distance(driver("grow")),
            sampling: cell(),
        }),
    );
    add(
        "skin",
        cube(),
        Some(SolidEdit::VoxelShell {
            wall: Positive(driver("skin")),
            sampling: cell(),
        }),
    );
    add(
        "simplify",
        PlannedSolid::stock(block(0., driver("simplify") * 8.)),
        Some(SolidEdit::Simplify {}),
    );
    add(
        "fewer",
        PlannedSolid::stock(Operand::Shape(PlannedShape::Sphere {
            center: [0.; 3].map(mm),
            radius: mm(5.),
        })),
        Some(SolidEdit::FewerTriangles {
            within: Positive(driver("fewer") * 0.1),
            sharp: Turn(Formula::degrees(45.)),
        }),
    );
    add(
        "carve",
        cube(),
        Some(SolidEdit::ReliefCut {
            on: Rest(Support::face_with_offset(
                FaceName::feature("stock").end(),
                mm(-0.5),
            )),
            map: ReliefMap {
                heights: heights(mm(1.)),
                width: Some(Positive(mm(3.))),
                depth: Some(Positive(mm(4.))),
                scale_z: Number(n(1.)),
                base: Positive(driver("carve")),
            },
        }),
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
