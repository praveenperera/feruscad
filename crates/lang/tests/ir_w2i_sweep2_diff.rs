//! Independent geometry and frame checks for component and list lowering.
use feruscad::{Point3, PointIn, Printer, mm};
use feruscad_files::parametric::{Formula, ModelError, Status};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Error, lower, part_key},
    source::Source,
};

fn source(body: &str) -> Source {
    Source::new(
        "sweep.fcad",
        format!(
            r#"//! Component replay
/// Thickness
input h: Length = 6mm in 4mm..=8mm
fn build() -> Result<Design> {{
{body}
}}"#
        ),
    )
}

fn replay(body: &str) {
    replay_source(source(body), "h")
}

#[test]
fn ladder_gearbox() {
    replay_source(
        Source::new(
            "planetary-gearbox.fcad",
            include_str!("../../../models/ladder/planetary-gearbox.fcad"),
        ),
        "key",
    )
}

fn replay_source(src: Source, driver: &str) {
    let key = |s: &str| part_key(s).unwrap();
    let model = lower(&src, key("model")).unwrap().into_complete().unwrap();
    for sizes in [vec![], vec![(driver.to_owned(), "7mm".to_owned())]] {
        let plan = if sizes.is_empty() {
            model.clone()
        } else {
            model.with_parameter(&key(driver), Formula::mm(7.)).unwrap()
        };
        let rebuilt = plan.rebuild().unwrap();
        let mut run = capture::run(&Job {
            source: &src,
            sizes: &sizes,
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &|_| unreachable!(),
        })
        .unwrap();
        let result = run.take_result();
        let BuildOutcome::Design(design) = result else {
            panic!("{result:?}")
        };
        assert_eq!(rebuilt.parts().len(), design.parts().len());
        assert!(
            rebuilt
                .model()
                .requirements()
                .all(|(_, s)| matches!(s, Status::Measured))
        );
        for part in design.parts() {
            let name = key(part.name().as_str());
            let plan = rebuilt.part(&name).unwrap();
            let occurrence = rebuilt.placed().iter().find(|p| p.name == name).unwrap();
            for (x, y, z) in [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)] {
                let p = Point3::new(mm(x), mm(y), mm(z));
                let target = part
                    .to_assembly_frame()
                    .apply_point(PointIn::new(p))
                    .point();
                assert!(occurrence.place.point(p.into()).distance_to(target.into()) < 1e-6);
            }
            if let Some(print) = plan.print {
                use feruscad_kernel::V3;
                let bed = part.to_bed_frame().unwrap();
                let mut lift = None;
                for (x, y, z) in [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)] {
                    let point = Point3::new(mm(x), mm(y), mm(z));
                    let target = V3::from(bed.apply_point(PointIn::new(point)).point());
                    let delta = target - print.point(point.into());
                    assert!((delta - *lift.get_or_insert(delta)).len() < 1e-6);
                }
            }
            assert_eq!(plan.body_count(), part.bodies().len());
            for (body, expected) in plan.bodies().zip(part.bodies()) {
                let (a, b) = (body.solid.as_ref(), expected.solid().kernel());
                let (av, bv) = (a.volume_props(), b.volume_props());
                assert!(
                    (av.volume - bv.volume).abs() < 1e-5,
                    "{name}: {} vs {}",
                    av.volume,
                    bv.volume
                );
                assert!(av.center.distance_to(bv.center) < 1e-6);
                let (ab, bb) = (a.bounds(), b.bounds());
                assert!(ab.low.distance_to(bb.low) < 1e-6 && ab.high.distance_to(bb.high) < 1e-6);
                assert!(body.matches_solid(b), "{name}");
            }
        }
        if !design.requirements().is_empty() || !design.fits().is_empty() {
            use feruscad::{Exceptions, Subject, Verdict};
            use feruscad_files::parametric::Check;
            let report = match design.verify(&Exceptions::none()) {
                Ok(ok) => ok.report().clone(),
                Err(err) => err.report,
            };
            let mut subjects = report
                .answers
                .iter()
                .filter_map(|a| {
                    matches!(
                        a.subject,
                        Subject::Motion
                            | Subject::Clearance
                            | Subject::RestsOn
                            | Subject::AssemblyOrder
                    )
                    .then_some((a.subject, &a.verdict))
                })
                .collect::<Vec<_>>();
            for (req, _) in rebuilt.model().requirements() {
                let subject = match req.check {
                    Check::Clearance { .. } if plan.parameters().is_keeps_clear(&req.name) => {
                        Subject::Motion
                    }
                    Check::Clearance { .. } => Subject::Clearance,
                    Check::RestsOn { .. } => Subject::RestsOn,
                    Check::AssemblyOrder { .. } => Subject::AssemblyOrder,
                    _ => continue,
                };
                let i = subjects.iter().position(|(s, _)| *s == subject).unwrap();
                assert!(matches!(subjects.remove(i).1, Verdict::Holds(_)));
            }
            assert!(subjects.is_empty());
        }
    }
}

#[test]
fn separate_rack_and_pinion() {
    replay(
        r#"
    let pin = gear(teeth: 24, module: 2mm, backlash: 0.2mm, thickness: h)?
    let drive = gear_drive(pin, teeth: 10, rim: 4mm)?
    let a = part("gear", drive.first())?
    let b = part("rack", drive.second(), place: drive.place())?
    design(parts: [a,b])"#,
    );
}

#[test]
fn straight_train() {
    replay(
        r#"
    let train = planetary_gears(sun_teeth: 24, planet_teeth: 18, planets: 3, module: 2mm, backlash: 0.2mm, thickness: h, rim: 4mm, planet_bore: 4mm)?
    let sun = part("sun", train.sun().solid())?
    let ring = part("ring", train.ring().solid(), place: train.ring_place())?
    let places = train.planet_places()
    let planet = train.planet().solid()
    let a = part("a", planet, place: places[0])?
    let b = part("b", planet, place: places[1])?
    let c = part("c", planet, place: places[2])?
    design(parts: [a,b,c].concat([sun,ring]))"#,
    );
}

#[test]
fn reversed_points_and_moved_nuts() {
    replay(
        r#"
    let corners = [(0mm,0mm),(0mm,20mm)].concat([(20mm,20mm),(20mm,0mm)]).reversed()
    let plate = polygon(corners)?.extrude(h)?
    let nut = regular(sides: 6, across: 5mm)?.turned(90deg)?
    let holes = for x in [5mm,15mm] { nut.moved((x,10mm))?.extrude(h + 1mm)? }
    let slot = cylinder(radius: 1mm, height: h + 1mm, at: (10mm,3mm,0mm))?
    design(parts: [part("plate",plate.cut_all(holes.concat([slot]))?)?])"#,
    );
}

#[test]
fn labels_and_drawing_lists() {
    replay(
        r#"
    let parts = for i in 0..2 {
        let number = 12 + i
        let letters = "{number}".chars()
        let digits = match letters[1] {
            "2" => "01"
            _ => "10"
        }
        let marks = digits.chars()
        let circles = for j in 0..2 if marks[j] == "1" { circle(radius: 1mm, at: (3mm * j,0mm))? }
        let holes = circles.concat([circle(radius: 1mm, at: (-4mm, 0mm))?])
        let plate = rectangle(width: 12mm, height: 6mm)?.with_holes(holes)?.extrude(h)?
        part("plate-{number}",plate,place: X * (20mm * number.div(2) + i * 16mm))?
    }
    design(parts: parts)"#,
    );
}

#[test]
fn tapered_case_and_drill_heads() {
    replay(
        r#"
    let shell = rounded_rectangle(width: 30mm, height: 24mm, radius: 5mm)?.extrude_shaped(h, taper: -3deg)?
    let drilled = shell.drill(at: (0mm,0mm,h), way: -Z, radius: 1mm, head: .Countersink(radius: 2mm, angle: 90deg))?
    let hole = drilled.drill(at: (15mm, 0mm, 3mm), way: direction((-2mm, 1mm, 0mm))?, radius: 1mm)?
    design(parts: [part("case",hole,print: turn(180deg, around: X))?])"#,
    );
}

#[test]
fn inclined_slide_and_assembly() {
    replay(
        r#"
    let block = box(width: 8mm, depth: 8mm, height: h, center: (0mm,0mm,0mm))?
    let base = part("base", block)?
    let arm = part("arm", block, place: turn(90deg, around: Z).then(X * 10mm), supports: .Everywhere, most_overhang: 1mm2, least_contact: 0mm2, most_reach: h)?
    let along = direction((2mm,h,0mm))?
    let slide = motion(0mm,h)?.with_fixed(base)?.with_part(arm,[pushed_slide(along)])?
    let order = assembly_order(base: [base], steps: [insert_step(arm,-Z,20mm)?])?
    design(parts: [base,arm], fits: [clearance(base,arm,gap: 2mm,pulled: Z * 1mm,within: 0.03mm)?], requirements: [order,slide.keeps_clear(1mm)?])"#,
    );
}

#[test]
fn pointed_inward() {
    replay(
        r#"
    let inward = true
    let tooth = thread_ridge(radius: 10mm, pitch: 3mm, height: 6mm, depth: h / 4, inward: inward)?
    design(parts: [part("ridge",tooth)?])"#,
    );
    replay(
        r#"
    let tooth = thread_ridge(radius: 10mm, pitch: 3mm, height: h, inward: true, hand: .Left)?
    design(parts: [part("ridge",tooth)?])"#,
    );
}

#[test]
fn unsupported_options_disclose_loss() {
    replay(
        r#"let bar = cylinder(radius: 4mm,height: h,at: (0mm,0mm,0mm))?
        design(parts: [part("bar",bar,least_width: 1mm)?])"#,
    );
    let sun = source(
        r#"let g = planetary_gears(sun_teeth: 24, planet_teeth: 18, planets: 3, module: 2mm, backlash: 0.2mm, thickness: h, rim: 4mm, torque: 500N * 1mm)?
        design(parts: [part("sun",g.sun().solid())?])"#,
    );
    let Err(Error::Model(ModelError::Empty, notes)) = lower(&sun, part_key("model").unwrap())
    else {
        panic!("captured a gear train of an unknown size")
    };
    assert!(notes.iter().all(|note| note.outcome.is_loss()));
    assert!(notes.iter().any(|note| note.why.contains("g.sun()")));
}
