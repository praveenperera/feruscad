//! Lower once, then compare each rebuild with a separate language evaluation.
use feruscad::{Point3, PointIn, Printer, mm};
use feruscad_files::parametric::{Check, Formula, IntentKind, ParametricModel, PlannedSupports};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, lower, part_key},
    source::Source,
};

fn compare(text: &str, edit: &str, value: f64, omissions: &[IntentKind]) -> ParametricModel {
    let key = |s: &str| part_key(s).unwrap();
    let source = Source::new("diff.fcad", text);
    let model = match lower(&source, key("model")).unwrap() {
        Capture::Complete(model) => {
            assert!(omissions.is_empty());
            model
        }
        Capture::Partial(p) => {
            let mut actual: Vec<_> = p.omissions().iter().map(|o| o.what).collect();
            let mut expected = omissions.to_vec();
            actual.sort();
            expected.sort();
            assert_eq!(actual, expected, "{:?}", p.omissions());
            p.into_partial_model()
        }
    };
    for change in [None, Some(value)] {
        let mut sizes = vec![];
        let updated = if let Some(amount) = change {
            let mut q = model.parameters().value(&key(edit)).unwrap();
            q.value = amount;
            sizes.push((edit.to_owned(), q.to_string()));
            model.with_parameter(&key(edit), Formula::fixed(q)).unwrap()
        } else {
            model.clone()
        };
        let rebuilt = updated.rebuild().unwrap();
        let mut run = capture::run(&Job {
            source: &source,
            sizes: &sizes,
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &|_| unreachable!(),
        })
        .unwrap();
        let result = run.take_result();
        let BuildOutcome::Design(design) = result else {
            panic!("{sizes:?} {result:?}")
        };
        if !omissions.contains(&IntentKind::Features) {
            assert_eq!(rebuilt.parts().len(), design.parts().len());
        }
        for placed in rebuilt.placed() {
            let name = &placed.name;
            let part = design
                .parts()
                .iter()
                .find(|p| key(p.name().as_str()) == *name)
                .unwrap();
            let plan = &rebuilt.parts()[placed.part];
            assert_eq!(plan.body_count(), part.bodies().len());
            for (body, original) in plan.bodies().zip(part.bodies()) {
                let a = body.solid.as_ref();
                let b = original.solid().kernel();
                let (av, bv) = (a.volume_props().volume, b.volume_props().volume);
                let (ab, bb) = (a.bounds(), b.bounds());
                assert!((av - bv).abs() < 1e-2, "{sizes:?} {name}: {av} vs {bv}");
                assert!(
                    ab.low.distance_to(bb.low) < 1e-2 && ab.high.distance_to(bb.high) < 1e-2,
                    "{sizes:?} {name}: {ab:?} vs {bb:?}"
                );
            }
            for (x, y, z) in [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)] {
                let p = Point3::new(mm(x), mm(y), mm(z));
                let expected = part
                    .to_assembly_frame()
                    .apply_point(PointIn::new(p))
                    .point();
                assert!(
                    placed.place.point(p.into()).distance_to(expected.into()) < 1e-6,
                    "{name}"
                );
            }
        }
    }
    model
}

#[test]
fn manifold() {
    compare(
        include_str!("../../../models/ladder/crossing-manifold.fcad"),
        "bore",
        8.,
        &[],
    );
}

#[test]
fn filled_surface_is_not_a_ruled_loft() {
    // Substituting a ruled loft changes the default volume by 6.72 mm³.
    let source = Source::new(
        "duct.fcad",
        include_str!("../../../models/ladder/duct-transition.fcad"),
    );
    let Err(feruscad_lang::parametric::Error::Model(_, losses)) =
        lower(&source, part_key("duct").unwrap())
    else {
        panic!("smooth loft must remain unsupported")
    };
    assert_eq!(losses.len(), 2);
    assert!(losses.iter().any(|o| o.what == IntentKind::Sketches));
}

#[test]
fn organizer() {
    compare(
        include_str!("../../../site/demos/cable-organizer/model.fcad"),
        "count",
        7.,
        &[],
    );
}

#[test]
fn phone() {
    let model = compare(
        include_str!("../../../site/demos/phone-stand/model.fcad"),
        "width",
        80.,
        &[IntentKind::Places, IntentKind::Requirements],
    );
    assert!(
        model
            .transfers()
            .iter()
            .any(|t| t.outcome.is_loss() && t.why.contains("keeps_clear"))
    );
    assert!(
        model
            .requirements()
            .any(|(r, _)| matches!(r.check, Check::AssemblyOrder { .. }))
    );
}

#[test]
fn placement() {
    let model = compare(
        r#"//! Rigid assembly
/// Diameter
input d: Length = 4mm in 3mm..=6mm
fn build() -> Result<Design> {
    let pin = cylinder_along(from: (1mm,2mm,3mm), to: (d, 7mm, 11mm), radius: d / 2)?
    let base = part("base", box(width: 10mm, depth: 10mm, height: 4mm, center: (0mm,0mm,0mm))?)?
    let arm = part("arm", pin, place: turn(45deg, around: Y).then(Z * 20mm), supports: .Everywhere, brim: .Width(d), pieces: 2)?
    let order = assembly_order(base: [base], steps: [insert_step(arm, -Z, 40mm)?])?
    design(parts: [base,arm], requirements: [order])
}"#,
        "d",
        5.,
        &[],
    );
    let settings = model.parts()[1].print_settings.as_ref().unwrap();
    assert_eq!(settings.supports, Some(PlannedSupports::Everywhere));
    assert_eq!(settings.pieces, Some(Formula::number(2.)));
    assert_eq!(settings.brim, Some(Formula::of(&part_key("d").unwrap())));
    assert!(
        model
            .requirements()
            .any(|(r, _)| matches!(r.check, Check::AssemblyOrder { .. }))
    );
}

#[test]
fn hinge_helpers() {
    for source in [
        include_str!("../../../models/ladder/pin-hinge.fcad"),
        include_str!("../../../models/ladder/printed-hinge.fcad"),
    ] {
        compare(source, "reach", 42., &[]);
    }
}

#[test]
fn sketch_loops_and_punch() {
    compare(
        r#"//! Slots and blind holes
/// Depth
input d: Length = 4mm in 3mm..=6mm
fn build() -> Result<Design> {
    let (w,h) = (24mm,18mm)
    let head = [(-w,-h),(w,-h)]
    let tail = for side in [1,-1] { (side*w,h) }
    let block = polygon(head.concat(tail))?.extrude(10mm)?
    let cuts = for x in -1..=1 { for y in [-6mm,6mm] { cylinder(radius: d / 2, height: 12mm, at: (x * 10mm,y,-1mm))? } }
    let block = block.cut_all(cuts.flat())?
    let centers = for i in 0..2 { (i * 10mm, 0mm, 10mm) }
    let drills = for at in centers { circle(radius: 1mm, at: (at.x,at.y))? }
    let top = GROUND.moved(Z * 10mm)?
    let block = for hole in drills with stock = block { stock.punch(hole, on: top, depth: d)? }
    let front = FRONT.moved((0mm,-h,4mm))?
    let notch = circle(radius: d / 2, at: (-15mm,0mm))?
    design(parts: [part("block", block.punch(notch, on: front)?)?])
}"#,
        "d",
        5.,
        &[],
    );
}

#[test]
fn bounded_fold() {
    compare(
        r#"//! Bounded array
/// Number of holes
input count: Int = 3 in 2..=5
fn build() -> Result<Design> {
    let stock = box(width: 60mm,depth: 15mm,height: 5mm,center: (0mm,0mm,0mm))?
    let made = for i in 1..=count with body = stock {
        body.cut(cylinder(radius: 2mm,height: 8mm,at: ((i - 3)*10mm,0mm,-4mm))?)?
    }
    design(parts: [part("plate",made)?])
}"#,
        "count",
        5.,
        &[],
    );
}

#[test]
fn math_and_moved_revolve() {
    compare(
        r#"//! Equations
/// Size
input d: Length = 4mm in 3mm..=6mm
let ratio = 0.5
fn build() -> Result<Design> {
    let angle = asin(ratio) + acos(0.5) + atan(1) + atan2(x: 1mm, y: 1mm)
    let sizes = [floor(2.5), ceil(1.2), round(1.6)]
    let n = if sizes.is_empty() { 1 } else { sizes[sizes.len() - 1] }
    let scale = exp(ln(2.0)) + pow(2, 2) + n + 1.2.cubed() + 30deg.radians()
    let radius = max(1mm,min(6mm,clamp(d,3mm,5mm))).abs()
    let offset = sqrt(d.squared()) + 1mm * scale + hypot(3mm,4mm)
    let plane = FRONT.moved((d, 2mm, 3mm))?
    let spin = axis(through: (d,2mm,0mm), along: Z)
    let profile = circle(radius: radius, at: (offset,0mm))?
    design(parts: [part("ring", profile.revolve(around: spin, angle: angle, on: plane)?)?])
}"#,
        "d",
        6.,
        &[],
    );
}

#[test]
fn print_limits() {
    let model = compare(
        r#"//! Print policies
/// Size
input d: Length = 4mm in 3mm..=6mm
fn build() -> Result<Design> {
    let peg = cylinder(radius: d, height: 8mm, at: (0mm,0mm,0mm))?
    let pair = peg.join(peg.moved(X * 20mm)?)?
    design(parts: [part("pair", pair, pieces: 2, body_gap: 1mm, supports: .Everywhere, most_overhang: 2mm2, least_contact: 0mm2, most_reach: 3mm, plate: 1, spot: (0mm,0mm))?])
}"#,
        "d",
        5.,
        &[IntentKind::Requirements],
    );
    let print = model.parts()[0].print_settings.as_ref().unwrap();
    assert_eq!(print.pieces, Some(Formula::number(2.)));
    assert_eq!(print.supports, Some(PlannedSupports::Everywhere));
    let omissions = model.transfers();
    for option in [
        "body_gap",
        "least_contact",
        "most_overhang",
        "most_reach",
        "plate:",
        "spot:",
    ] {
        assert!(
            omissions
                .iter()
                .any(|o| o.outcome.is_loss() && o.why.contains(option))
        );
    }
}

#[test]
fn sensor_lid() {
    use IntentKind::*;
    let model = compare(
        include_str!("../../../site/demos/sensor-enclosure/model.fcad"),
        "board_x",
        60.,
        &[
            Equations,
            Equations,
            Equations,
            Equations,
            Features,
            Sketches,
            Requirements,
        ],
    );
    assert_eq!(model.parts().len(), 1);
    assert_eq!(model.parts()[0].name.as_str(), "lid");
}

#[test]
fn printer_dimensions_and_changing_branches_stay_unsupported() {
    let source = Source::new(
        "dynamic.fcad",
        r#"//! Dynamic inputs
/// Size
input d: Length = 4mm in 2mm..=6mm
fn build() -> Result<Design> {
    let fixed = circle(radius: d)?.extrude(8mm)?
    let r = printer.hole(d) / 2
    let angle = asin(d / 6mm)
    let h = if d > 3mm { 5mm } else { 6mm }
    design(parts: [part("base",fixed)?, part("peg",circle(radius: r)?.extrude(h)?)?])
}"#,
    );
    let Capture::Partial(p) = lower(&source, part_key("model").unwrap()).unwrap() else {
        panic!("expected losses")
    };
    for call in ["printer.hole", "asin(", "if d >"] {
        assert!(
            p.omissions().iter().any(|o| o.why.contains(call)),
            "{:?}",
            p.omissions()
        );
    }
}

#[test]
fn sensor_housing_retains_plate() {
    let model = compare(
        include_str!("../../../models/ladder/sensor-housing.fcad"),
        "length",
        94.,
        &[IntentKind::Features, IntentKind::Sketches],
    );
    assert_eq!(model.parts().len(), 1);
    assert_eq!(model.parts()[0].name.as_str(), "plate");
}

#[test]
fn section_loft_and_side_pattern() {
    compare(
        r#"//! Offset planes
/// Number of ribs
input n: Int = 3 in 2..=4
fn build() -> Result<Design> {
    let lower = section(circle(radius: 6mm)?, on: GROUND.moved(-Z * 4mm)?)
    let upper = section(circle(radius: 4mm)?, on: GROUND.moved(Z * (n * 3mm))?)
    let cone = loft([lower,upper], course: .Ruled)?
    let side = SIDE.moved(-X * 8mm)?
    let holes = for i in 0..n { circle(radius: 0.7mm, at: (0mm, i * 3mm))?.extrude(16mm, on: side)? }
    design(parts: [part("cone", cone.cut_all(holes)?)?])
}"#,
        "n",
        4.,
        &[],
    );
}

#[test]
fn signed_grid() {
    compare(
        r#"//! Bounded grid
/// Side count
input n: Int = 1 in 1..=3
fn build() -> Result<Design> {
    let block = box(width: 60mm, depth: 60mm, height: 4mm, center: (0mm,0mm,0mm))?
    let rows = for i in -n..=n {
        for j in -1..=1 {
            cylinder(radius: 1mm, height: 10mm, at: (i * 8mm, j * 8mm, -5mm))?
        }
    }
    design(parts: [part("block", block.cut_all(rows.flat())?)?])
}"#,
        "n",
        2.,
        &[],
    );
}

#[test]
fn crank() {
    for text in [
        include_str!("../../../models/crank.fcad"),
        include_str!("../../../examples/crank.fcad"),
    ] {
        compare(text, "throw", 12., &[]);
    }
}

#[test]
fn blower_cover_and_wheel() {
    use IntentKind::*;
    let mut losses = vec![Sketches, Requirements, Requirements];
    losses.extend([Features; 30]);
    let model = compare(
        include_str!("../../../models/ladder/blower.fcad"),
        "blades",
        7.,
        &losses,
    );
    assert_eq!(model.parts().len(), 2);
}
