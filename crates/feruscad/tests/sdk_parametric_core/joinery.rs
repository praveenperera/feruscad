use super::at;
use feruscad::{
    Body, Design, Direction, HingeOptions, HingeSizes, InsertOptions, InsertSizes, Joint,
    JointPair, Lap, OperationKind, Part, Pins, Plane, Point3, Pressure, Printer, Seam,
    SnapFitOptions, SnapFitSizes, SnapLatchOptions, SnapLatchSizes, SnapTongueOptions,
    SnapTongueSizes, Solid, SpringMaterial, faces, mm,
};
use feruscad_files::parametric::{
    Boolean, Formula, ParametricModel, PlannedSolid, SolidEdit, SolidOp, SolidRecipe,
};

pub const KINDS: &[OperationKind] = {
    use OperationKind::*;
    &[
        Part, Lap, Pin, Joint, Snap, PocketTool, Latch, BentJoint, JointJoin, JointCut, WithLatch,
    ]
};

fn latch(thickness: f64) -> feruscad::SnapLatch {
    SnapLatchOptions::new(
        SnapLatchSizes {
            length: mm(26.),
            thickness: mm(thickness),
            height: mm(12.4),
            lid: mm(2.),
            grip: mm(0.9),
        },
        SpringMaterial {
            allowed_strain: 0.02,
            modulus: Pressure::mpa(2400.),
        },
    )
    .make()
    .unwrap()
}

pub(crate) fn snap(width: f64) -> JointPair {
    SnapFitOptions::new(SnapFitSizes {
        length: mm(18.),
        thickness: mm(1.6),
        width: mm(width),
        grip: mm(1.),
        allowed_strain: 0.02,
    })
    .make()
    .unwrap()
}

pub(crate) fn block(x: f64, y: f64, z: f64, center: Point3) -> Solid {
    Solid::block(mm(x), mm(y), mm(z), center).unwrap()
}

pub(crate) fn hinge() -> JointPair {
    HingeOptions {
        wall: mm(2.2),
        knuckles: 5,
        clearance: mm(0.3),
        ..HingeOptions::new(HingeSizes {
            length: mm(92.),
            pin: mm(8.),
            leaf: mm(12.),
            thickness: mm(2.),
        })
    }
    .print_in_place()
    .unwrap()
}

pub(crate) fn fixture(kind: OperationKind, edited: bool) -> (Solid, &'static str, f64) {
    let size = |a, b| if edited { b } else { a };
    match kind {
        OperationKind::Part => {
            let width = size(12., 16.);
            let first = block(width, 10., 6., Point3::ORIGIN);
            let second = block(4., 4., 2., at(0., 0., 4.));
            let part = Part::of_bodies(
                "bracket",
                vec![
                    Body::new("base", &first, None).unwrap(),
                    Body::new("rib", &second, None).unwrap(),
                ],
            )
            .unwrap()
            .with_place(at(3., 7., 1.))
            .unwrap();
            (part.placed_solid().unwrap(), "width", width)
        }
        OperationKind::Lap => {
            let wall = block(60., 20., 4., Point3::ORIGIN);
            let thickness = size(2., 1.6);
            let across = |x| Plane::facing(at(x, 0., 0.), Direction::X).unwrap();
            let lap = Lap {
                at: across(0.),
                end: across(8.),
                faces: wall.find_faces(&faces().facing(Direction::Z)).unwrap(),
                thickness: mm(thickness),
                gaps: Default::default(),
            };
            (wall.split_lap(&lap).unwrap().back, "thickness", thickness)
        }
        OperationKind::Pin => {
            let diameter = size(5., 6.);
            let stock = block(60., 24., 24., Point3::ORIGIN);
            let joint = Joint::Pins(Pins {
                diameter: mm(diameter),
                count: 1,
                ..Pins::default()
            });
            let seams = Seam::evenly(&stock, Direction::X, 2, joint).unwrap();
            let split = Part::split("beam", &stock, seams).unwrap();
            let mut pins = split.loose_pins(&Printer::unmeasured()).unwrap();
            assert_eq!(pins.len(), 1);
            (pins.pop().unwrap(), "diameter", diameter)
        }
        OperationKind::Joint | OperationKind::BentJoint => {
            let width = size(6., 7.);
            let pair = snap(width);
            let solid = if kind == OperationKind::Joint {
                pair.second()
            } else {
                pair.forced().unwrap()[0].clone()
            };
            (solid, "width", width)
        }
        OperationKind::Snap => {
            let width = size(8., 10.);
            let made = SnapTongueOptions::new(SnapTongueSizes {
                length: mm(13.),
                thickness: mm(1.4),
                width: mm(width),
                wall: mm(2.),
                grip: mm(1.2),
                allowed_strain: 0.02,
            })
            .make()
            .unwrap();
            (made.tongue, "width", width)
        }
        OperationKind::PocketTool => {
            let length = size(5.7, 6.7);
            let pocket = InsertOptions::new(InsertSizes {
                diameter: mm(4.6),
                length: mm(length),
                hole: mm(4.),
                thread: mm(3.),
            })
            .make()
            .unwrap();
            (pocket.cutter, "length", length)
        }
        OperationKind::Latch | OperationKind::WithLatch => {
            let thickness = size(1.6, 1.8);
            let latch = latch(thickness);
            let arm = if kind == OperationKind::Latch {
                latch.pulled
            } else {
                let tray = block(92., 61., 10.1, at(46., -38.5, 5.05));
                hinge()
                    .join_first(&tray)
                    .unwrap()
                    .with_latch(&latch, at(17., -69., 0.))
                    .unwrap()
                    .first()
            };
            (arm, "thickness", thickness)
        }
        OperationKind::JointJoin | OperationKind::JointCut => {
            let width = if kind == OperationKind::JointJoin {
                size(30., 36.)
            } else {
                30.
            };
            let plate = block(width, 61., 2., at(46., 38.5, 1.));
            let pair = hinge().join_second(&plate).unwrap();
            if kind == OperationKind::JointJoin {
                return (pair.second(), "width", width);
            }
            let radius = size(2., 3.);
            let tool = Solid::cylinder(mm(radius), mm(5.), at(46., 40., -1.)).unwrap();
            (pair.cut_second(&tool).unwrap().second(), "radius", radius)
        }
        _ => panic!("no joint fixture for {kind:?}"),
    }
}

fn steps(op: &PlannedSolid) -> &SolidRecipe {
    let SolidOp::Steps { recipe } = op else {
        panic!("expected named steps: {op:?}")
    };
    &recipe.0
}

fn check_shape(kind: OperationKind, made: &PlannedSolid) {
    let SolidOp::Edited { base, edit } = made else {
        assert!(matches!(made, SolidOp::Joint { .. }), "{kind:?}: {made:?}");
        return;
    };
    match (kind, &**edit) {
        (OperationKind::Part, SolidEdit::Move { .. }) => {
            let part = steps(&base.0);
            assert_eq!(part.name.as_str(), "bracket");
            let SolidOp::Boolean {
                base,
                op: Boolean::Join,
                tools,
            } = &part.first
            else {
                panic!("expected joined bodies: {part:?}")
            };
            let bodies = std::iter::once(base).chain(tools);
            let names: Vec<_> = bodies.map(|own| steps(&own.0).name.as_str()).collect();
            assert_eq!(names, ["base", "rib"]);
        }
        (OperationKind::Lap, SolidEdit::Lap { .. })
        | (OperationKind::Pin, SolidEdit::Pin { .. }) => {}
        _ => panic!("{kind:?}: {made:?}"),
    }
}

pub fn replay(kind: OperationKind, reopen: impl Fn(&ParametricModel) -> ParametricModel) {
    let (solid, label, original) = fixture(kind, false);
    assert_eq!(solid.construction().operation(), Some(kind));
    let design = Design::new(
        &Printer::unmeasured(),
        vec![Part::new("sample", &solid).unwrap()],
        vec![],
        vec![],
    )
    .unwrap();
    let model = reopen(&design.to_parametric().unwrap().into_complete().unwrap());
    check_shape(kind, &model.parts()[0].first_recipe().unwrap().first);
    let check = |model: &ParametricModel, expected: &Solid| {
        let built = model.rebuild().unwrap();
        assert!(
            built.parts()[0].matches_solid(expected.kernel()),
            "{kind:?}"
        );
    };
    check(&model, &solid);
    let keys = model
        .parameters()
        .formulas()
        .iter()
        .filter(|(key, f)| {
            key.as_str().ends_with(&format!("_{label}")) && *f == Formula::mm(original)
        })
        .collect::<Vec<_>>();
    assert_eq!(keys.len(), 1, "{kind:?}");
    let key = &keys[0].0;
    assert!(model.parts()[0].affected_by(model.parameters(), key));
    let (fresh, _, value) = fixture(kind, true);
    assert!(
        (fresh.volume() - solid.volume()).in_mm3().abs() > 1e-4,
        "{kind:?}"
    );
    let renamed = "driver".parse().unwrap();
    let model = model.with_parameter_renamed(key, &renamed).unwrap();
    let edited = model.with_parameter(&renamed, Formula::mm(value)).unwrap();
    check(&reopen(&edited), &fresh);
}
