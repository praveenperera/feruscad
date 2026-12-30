use super::{Source, check_edit, compare, evaluate, key, lower, root};
use feruscad_files::parametric::{Check, Status};
use feruscad_units::{Dimension, Quantity};

fn edited(path: &str, input: &str, value: f64, dimension: Dimension, checks: usize) {
    let source = Source::new(path, std::fs::read_to_string(root().join(path)).unwrap());
    let model = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap_or_else(|partial| panic!("{path}: {:?}", partial.omissions()));
    assert_eq!(
        model
            .requirements()
            .filter(|(r, _)| matches!(r.check, Check::Motion(_)))
            .count(),
        checks
    );
    let built = model.rebuild().unwrap();
    for (req, status) in built.model().requirements() {
        assert_eq!(*status, Status::Measured, "{path} {}", req.reason);
    }
    let original = evaluate(&source, &[]);
    for part in original.parts() {
        compare(&built, part);
    }
    let after = check_edit(&source, &built, input, Quantity::new(value, dimension));
    for part in after.model().parts().iter().filter(|p| p.is_multi_body()) {
        assert_eq!(part.manufacturing.filaments.len(), 2);
        for (i, k) in part.body_names().enumerate() {
            assert_eq!(part.manufacturing.filaments[k].slot, i as u32 + 1);
        }
    }
}

#[test]
fn spur_gears() {
    edited(
        "site/demos/spur-gears/model.fcad",
        "thickness",
        9.,
        Dimension::LENGTH,
        1,
    )
}
#[test]
fn phone_stand() {
    edited(
        "site/demos/phone-stand/model.fcad",
        "angle",
        66.,
        Dimension::ANGLE,
        1,
    )
}
#[test]
fn planetary_gearbox() {
    edited(
        "site/demos/planetary-gearbox/model.fcad",
        "module",
        1.7,
        Dimension::LENGTH,
        2,
    )
}
#[test]
fn bin() {
    edited(
        "models/benchmarks/screw-lid-bin.fcad",
        "height",
        44.,
        Dimension::LENGTH,
        2,
    )
}
#[test]
fn handle() {
    edited("models/handle.fcad", "length", 105., Dimension::LENGTH, 0)
}
#[test]
fn duct() {
    edited(
        "models/ladder/duct-transition.fcad",
        "shift",
        18.,
        Dimension::LENGTH,
        0,
    )
}
#[test]
fn impeller() {
    edited(
        "models/ladder/twisted-impeller.fcad",
        "twist",
        30.,
        Dimension::ANGLE,
        0,
    )
}
#[test]
fn grip() {
    edited(
        "models/ladder/tool-grip.fcad",
        "length",
        125.,
        Dimension::LENGTH,
        0,
    )
}
#[test]
fn scraper() {
    edited(
        "models/ladder/scraper-handle.fcad",
        "waves",
        1.6,
        Dimension::LENGTH,
        0,
    )
}

#[test]
fn driven_placement_rechecks_clearance_and_play() {
    use feruscad_files::parametric::{Formula, MotionCheck};
    let source = Source::new(
        "travel.fcad",
        r#"//! Check the running gap and the distance to the stop
/// Center spacing
input span: Length = 6mm in 4mm..=9mm
fn build() -> Result<Design> {
    let stock = circle(radius: 2mm)?.extrude(6mm)?
    let hub = part("hub", stock)?
    let stop = reference("stop", stock, place: X * span)?
    let sweep = motion(0deg, 90deg)?.with_fixed(stop)?.with_part(hub, [turn_around(Z)])?
    design(parts: [hub, stop], requirements: [sweep.keeps_clear(1mm)?, hub.stops_at(2.1mm, along: X)?])
}"#,
    );
    let model = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    assert!(model.part(&key("stop")).unwrap().reference);
    let original = model.rebuild().unwrap();
    assert_eq!(original.model().open_requirements().count(), 0);
    let driver = key("span");
    let affected = model.affected_by(&driver).unwrap();
    for (span, play_fails) in [(4.5, false), (8., true)] {
        let next = original
            .model()
            .with_parameter(&driver, Formula::mm(span))
            .unwrap();
        let (after, _) = next.rebuild_from(&original).unwrap();
        super::compare_at(&source, &after, "span", feruscad::mm(span).into());
        let mut seen = 0;
        for (requirement, status) in after.model().requirements() {
            let Check::Motion(check) = &requirement.check else {
                continue;
            };
            assert!(affected.requirements.contains(&requirement.name));
            assert!(matches!(
                next.status(&requirement.name).unwrap(),
                Status::Invalidated {
                    held_before: true,
                    ..
                }
            ));
            assert_eq!(
                matches!(status, Status::Failed { .. }),
                matches!(**check, MotionCheck::StopsAt { .. }) == play_fails
            );
            seen += 1;
        }
        assert_eq!(seen, 2);
        assert_eq!(after.model().open_requirements().count(), 1);
    }
}

#[test]
fn hardware_seats_follow_the_plate() {
    let source = Source::new(
        "hardware.fcad",
        r#"//! Standard reference hardware around a plate
/// Stock thickness
input h: Length = 6mm in 4mm..=8mm
fn build() -> Result<Design> {
    let plate = part("plate", rectangle(width: 46mm, height: 46mm)?.extrude(h)?, least_width: h / 2)?
    let nema = nema_motor(.Nema17)
    let motor = reference("motor", nema.solid()?)?
    let button = screw(.ButtonHead, .M3, 10mm)?
    let socket = screw(.SocketHeadCap, .M3, 10mm)?
    let hex = screw(.HexBolt, .M5, 16mm)?
    let (x, y) = nema.screw_places()[0]
    let top = reference("button", button.solid()?.moved(button.place(at: (x, y, h), into: -Z)?)?)?
    let side = reference("socket", socket.solid()?.moved(socket.place(at: (h, y, x), into: -X)?)?)?
    let foot = reference("foot", hex.solid()?.moved(hex.place(at: (-x, -y, h), into: -Z)?)?)?
    design(parts: [plate, motor, top, side, foot])
}"#,
    );
    let model = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    assert_eq!(model.parts().iter().filter(|p| p.reference).count(), 4);
    let plan = model.rebuild().unwrap();
    let updated = check_edit(&source, &plan, "h", feruscad::mm(7.).into());
    let stock = updated.model().part(&key("plate")).unwrap();
    let width = stock.manufacturing.least_width.as_ref().unwrap();
    assert_eq!(
        updated.model().parameters().value_of(width).unwrap(),
        feruscad::mm(3.5).into()
    );
}

#[test]
fn worm_box() {
    edited(
        "models/ladder/worm-box.fcad",
        "backlash",
        0.25,
        Dimension::LENGTH,
        0,
    );
}

#[test]
fn blower() {
    edited(
        "models/ladder/blower.fcad",
        "blades",
        8.,
        Dimension::NONE,
        0,
    );
}

#[test]
fn meter_case() {
    edited(
        "models/ladder/meter-case.fcad",
        "rib",
        2.2,
        Dimension::LENGTH,
        0,
    );
}

#[test]
fn marble_track() {
    edited(
        "models/ladder/marble-track.fcad",
        "high",
        65.,
        Dimension::LENGTH,
        0,
    );
}

#[test]
fn meter_steps() {
    super::fixtures::features(
        r#"//! Rounded opening on the bottom of a tapered shell
/// Corner radius
input r: Length = 14mm in 12mm..=16mm
fn build() -> Result<Design> {
    let block = rounded_rectangle(width: 80mm, height: 140mm, radius: r)?
        .extrude_shaped(34mm, taper: -3deg)?
        .fillet(edges().at((40mm, 0mm, 0mm)), radius: 6mm)?
    let tray = block.shell(open: faces().flat().facing(Z), wall: 2.4mm)?
    design(parts: [part("tray", tray)?])
}"#,
        "r",
        13.,
    );
}
