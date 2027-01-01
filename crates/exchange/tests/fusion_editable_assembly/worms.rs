//! Worms beside other parts in one file

use super::*;
use feruscad_exchange::write_fusion;
use feruscad_files::parametric::{PlannedSolid, PlannedWorm, WormMember};

/// How many mm the flanks of a worm in the file may be from those of the model
const WORM: f64 = 0.06;

/// A worm with the given motion, and the plate under it
fn drive(by: PlannedTransform) -> ParametricModel {
    let sizes = [of("diameter"), of("length"), of("thickness")];
    let spec = PlannedWorm::new(number(20.), of("module"), of("backlash"), sizes);
    let worm = PlannedSolid::Worm {
        spec: Box::new(spec),
        member: WormMember::MeshedWorm,
    };
    let mut worm = PlannedPart::from_steps(key("worm"), key("thread"), worm.moved(by), vec![]);
    worm.place = Some(shift(mm(0.), of("aside"), mm(2.)));
    let plate = rectangle(of("length"), of("length") / 2., [30., 15.]);
    let plate = part("plate", pad("stock", plate, of("thickness")), vec![], None);
    let sizes = [
        ("module", mm(2.)),
        ("diameter", mm(16.)),
        ("length", mm(30.)),
        ("thickness", mm(8.)),
        ("backlash", mm(0.2)),
        ("aside", mm(5.)),
        ("gap", mm(12.)),
        ("lean", degrees(25.)),
    ];
    model("drive", &sizes, vec![plate, worm])
}

#[test]
fn a_worm_in_an_assembly_follows_its_sizes() {
    let model = drive(shift(of("aside"), mm(0.), of("gap")));
    let now = model.rebuild().unwrap();
    let file = written("worm-plate", &now, 2, 1);
    for (name, value) in [
        ("module", 2.4),
        ("diameter", 21.),
        ("length", 22.),
        ("thickness", 12.),
        ("backlash", 0.5),
        ("aside", -3.),
        ("gap", 20.),
    ] {
        assert_follows("worm-plate", &model, &file, (name, value, mm), WORM);
    }
}

#[test]
fn a_worm_that_an_input_tilts_gets_a_place() {
    let model = drive(turn(CardinalAxis::PosX, of("lean")));
    let now = model.rebuild().unwrap();
    let alone = write_fusion(&now, &key("worm"), HistoryMode::Strict);
    assert!(
        matches!(alone, Err(FusionExportError::StrictHistoryRefused { .. })),
        "no sketch of the worm follows the turn"
    );
    let file = written("worm-tilted", &now, 2, 1);
    let mut lifted = file.export.transfers.iter();
    assert!(lifted.any(|own| own.item == "worm" && own.reason == "motions_as_placement"));
    let edits: [Edit; 4] = [
        ("lean", 70., degrees),
        ("lean", -200., degrees),
        ("module", 2.4, mm),
        ("length", 22., mm),
    ];
    for (name, value, unit) in edits {
        let edited = model.with_parameter(&key(name), unit(value)).unwrap();
        let fresh = edited.rebuild().unwrap();
        let found = file.edited(name, value).unwrap();
        assert_eq!(found.len(), fresh.placed().len());
        for (own, placed) in found.iter().zip(fresh.placed()) {
            assert_eq!(own.name, placed.name);
            let solid = fresh.solid(&placed.name).unwrap().unwrap();
            let label = format!("{}, {name} = {value}", own.name);
            assert_same_solid(&label, &own.solid, &solid, WORM);
        }
    }
}
