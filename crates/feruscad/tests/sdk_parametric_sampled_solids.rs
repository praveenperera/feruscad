//! Kernel mesh and grid recipes through the project codec.
#![cfg(not(target_arch = "wasm32"))]

#[path = "sdk_parametric_core/archive_helper.rs"]
mod archive_helper;
use archive_helper::*;

#[path = "sdk_parametric_core/fixtures.rs"]
#[allow(dead_code, reason = "this suite only exercises the sampled solids")]
mod fixtures;

use feruscad::{
    Direction, Formula, Graded, Implicit, LatticeSurface, Name, OperationKind, Point3, Ramp,
    Sampling, Solid, mm,
};
use feruscad_files::parametric::{Boolean, PlannedSampling, SolidEdit, SolidOp};

#[test]
fn all_recipes_survive_project_round_trips() {
    for &kind in fixtures::SAMPLED_KINDS {
        eprintln!("{kind:?}");
        fixtures::sampled_replay(kind, reopen);
    }
}

fn cube() -> Solid {
    Solid::block(mm(6.), mm(6.), mm(6.), Point3::ORIGIN).unwrap()
}

#[test]
fn source_and_ordered_edits_share_one_body() {
    let grid = Sampling::across(12).unwrap().padded(3).unwrap();
    let solid = cube()
        .voxel_join(&cube().moved((mm(3.), mm(0.), mm(0.))).unwrap(), grid)
        .unwrap()
        .simplified()
        .unwrap()
        .voxel_offset(mm(0.8), Sampling::cell(mm(0.6)).unwrap())
        .unwrap();
    assert_eq!(
        solid.construction().operation(),
        Some(OperationKind::VoxelOffset)
    );
    let model = reopen(&fixtures::capture(&solid));
    let recipe = model.parts()[0].first_recipe().unwrap();
    let SolidOp::Voxel {
        op: Boolean::Join,
        sampling,
        ..
    } = &recipe.first
    else {
        panic!("expected a join on cells")
    };
    assert_eq!(
        sampling.0,
        PlannedSampling::Across {
            cells: Formula::number(12.),
            padding: Some(Formula::number(3.)),
        }
    );
    let [
        (_, SolidEdit::Simplify {}),
        (_, SolidEdit::VoxelOffset { distance, sampling }),
    ] = recipe.then.as_slice()
    else {
        panic!("expected two edits")
    };
    assert_eq!(distance.0, Formula::mm(0.8));
    assert_eq!(
        sampling.0,
        PlannedSampling::Cell {
            size: Formula::mm(0.6),
            padding: None,
        }
    );
    fixtures::sampled_parity(&model, &solid);
}

#[test]
fn graded_lattices_report_the_loss() {
    let ramp = Ramp {
        from: mm(-3.),
        to: mm(3.),
        first: mm(1.1),
        last: mm(1.4),
    };
    let wall = Graded::along(Direction::Z, ramp);
    let pitch = Graded::along(
        Direction::Z,
        Ramp {
            first: mm(8.),
            last: mm(9.),
            ..ramp
        },
    );
    let grid = Sampling::cell(mm(0.5)).unwrap();
    let surface = LatticeSurface::Gyroid;
    let a = Implicit::lattice(surface, mm(8.), wall).unwrap();
    let b = Implicit::lattice(surface, pitch, mm(1.2)).unwrap();
    for solid in [
        cube().latticed(&a, grid).unwrap(),
        cube().infilled(&b, mm(1.25), grid).unwrap(),
    ] {
        let error = solid
            .to_parametric(&Name::new("graded").unwrap())
            .unwrap_err();
        assert!(
            error
                .transfers()
                .iter()
                .any(|t| t.why.contains("constant period and wall"))
        );
    }
}
