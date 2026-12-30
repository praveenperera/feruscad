//! Replay once-lowered models against independent evaluations at each edit.
use feruscad::Printer;
use feruscad_files::parametric::Formula;
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, lower, part_key},
    source::Source,
};

fn compare(text: &str, edit: &str, value: f64) {
    let key = |name: &str| part_key(name).unwrap();
    let source = Source::new("diff.fcad", text);
    let model = match lower(&source, key("model")).unwrap() {
        Capture::Complete(m) => m,
        Capture::Partial(p) => panic!("{:?}", p.omissions()),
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
        assert_eq!(rebuilt.parts().len(), design.parts().len());
        for plan in rebuilt.parts() {
            let name = &plan.name;
            let part = design
                .parts()
                .iter()
                .find(|p| key(p.name().as_str()) == *name)
                .unwrap();
            assert_eq!(plan.body_count(), part.bodies().len());
            for (body, original) in plan.bodies().zip(part.bodies()) {
                let a = body.solid.as_ref();
                let b = original.solid().kernel();
                let (ap, bp) = (a.volume_props(), b.volume_props());
                let (ab, bb) = (a.bounds(), b.bounds());
                assert!(
                    (ap.volume - bp.volume).abs() <= 1e-6 * bp.volume.max(1.),
                    "{sizes:?} {name}: {} vs {}",
                    ap.volume,
                    bp.volume
                );
                assert!(
                    ab.low.distance_to(bb.low) < 1e-6 && ab.high.distance_to(bb.high) < 1e-6,
                    "{sizes:?} {name}: {ab:?} vs {bb:?}"
                );
                assert!(ap.center.distance_to(bp.center) < 1e-5, "{sizes:?} {name}");
                assert_eq!(
                    a.topology().unwrap().faces().len(),
                    b.topology().unwrap().faces().len(),
                    "{sizes:?} {name}"
                );
            }
        }
    }
}

#[test]
fn sections_filters_and_face_edits() {
    compare(include_str!("ir_completeness/advanced.fcad"), "width", 14.);
}

#[test]
fn bracket() {
    compare(include_str!("../../../examples/bracket.fcad"), "width", 35.);
}

#[test]
fn corner() {
    compare(
        include_str!("../../../models/ladder/rounded-corner.fcad"),
        "side",
        64.,
    );
}

#[test]
fn curved_rims() {
    compare(
        r#"//! Curved rims
/// Horizontal radius
input r: Length = 8mm in 6mm..=10mm
fn build() -> Result<Design> {
    let oval = ellipse(radius_x: r, radius_y: 5mm)?.extrude(10mm)?
    design(parts: [part("rim", oval.chamfer(edges().curved(), size: 0.5mm)?)?])
}"#,
        "r",
        9.,
    );
}

#[test]
fn blend() {
    compare(
        r#"//! Smooth joint
/// Radius of the ball
input r: Length = 4mm in 3mm..=5mm
fn build() -> Result<Design> {
    let left = sphere(radius: r, center: (0mm,0mm,0mm))?
    let right = sphere(radius: 4mm, center: (6mm,0mm,0mm))?
    design(parts: [part("joint", left.blend(right, radius: 2mm, cell: 0.4mm)?)?])
}"#,
        "r",
        4.5,
    );
}

#[test]
fn accumulated_tools_and_bodies() {
    compare(
        r#"//! Combined tool lists
/// Diameter driver
input r: Length = 1mm in 0.5mm..=1.5mm
fn build() -> Result<Design> {
    let base = rectangle(width: 24mm, height: 12mm)?.extrude(4mm)?
    let posts = for x in [-8mm, 0mm, 8mm] {
        cylinder(radius: 2mm, height: 6mm, at: (x,0mm,2mm))?
    }
    let first = cylinder(radius: r, height: 10mm, at: (-8mm,0mm,-1mm))?
    let tools = for x in [0mm, 8mm] with all = [first] {
        all.concat([cylinder(radius: r, height: 10mm, at: (x,0mm,-1mm))?])
    }
    let a = join_all([base].concat(posts))?.cut_all(tools)?
    let b = cut_all([base.join_all(posts)?].concat(tools))?.moved((0mm,20mm,0mm))?
    design(parts: [part_of_bodies("sample", [body("a",a)?, body("b",b)?])?])
}"#,
        "r",
        1.25,
    );
}

#[test]
fn advanced_operands_and_profiles() {
    compare(
        r#"//! Editable tools
/// Radius
input r: Length = 3mm in 2mm..=4mm
fn build() -> Result<Design> {
    let oval = ellipse(radius_x: r, radius_y: 5mm)?
    let ring = oval.offset(1mm)?.cut(oval)?
    let line = wire([(0mm,0mm,-1mm),(0mm,0mm,10mm)])?
    let plate = rectangle(width: 25mm, height: 25mm)?.extrude(5mm)?
    let top = plane(at: (0mm,0mm,8mm), facing: Z)?
    let sections = [section(oval, on: GROUND), section(ellipse(radius_x: 4mm, radius_y: 6mm)?, on: top)]
    design(parts: [
        part("ring", ring.extrude(4mm)?)?,
        part("taper", loft(sections, course: .Ruled)?)?,
        part("cut", plate.cut(oval.sweep(line, up: Y)?)?)?,
        part("raised", plate.join(rectangle(width: 2 * r, height: 6mm)?.extrude_beveled(8mm, bevel: 0.5mm)?)?)?,
    ])
}"#,
        "r",
        3.5,
    );
}

#[test]
fn edges_beside_flat_faces_and_left_handed_ridges() {
    compare(
        r#"//! Rims and ridges
/// Height
input h: Length = 8mm in 6mm..=12mm
fn build() -> Result<Design> {
    let stock = rectangle(width: 20mm, height: 15mm)?.extrude(h)?
    design(parts: [
        part("rims", stock.chamfer(edges().beside(faces().flat()), size: 1mm)?)?,
        part("ridge", thread_ridge(radius: 8mm, pitch: 3mm, height: h, hand: .Left)?)?,
    ])
}"#,
        "h",
        9.,
    );
}

#[test]
fn unrepresentable_options_and_list_members_are_reported() {
    for expression in [
        "stock.fillet(edges().along(Z).closed(), radius: 1mm)?",
        "stock.shell_around(open: faces().flat().facing(Z), wall: 1mm)?",
        "circle(radius: 3mm)?.sweep(line, wall: .Inside(1mm))?",
        "join_all([stock].concat([circle(radius: 3mm)?.sweep(line, frame: .Bending)?]))?",
    ] {
        let source = Source::new(
            "unsupported.fcad",
            format!(
                r#"//! Unsupported options
fn build() -> Result<Design> {{
    let stock = rectangle(width: 20mm, height: 15mm)?.extrude(8mm)?
    let line = wire([(0mm,0mm,0mm),(0mm,0mm,16mm)])?
    design(parts: [part("keep", stock)?, part("missing", {expression})?])
}}"#
            ),
        );
        let partial = lower(&source, part_key("model").unwrap())
            .unwrap()
            .into_complete()
            .unwrap_err();
        assert!(
            partial.omissions().iter().any(|loss| loss.what
                == feruscad_files::parametric::IntentKind::Features
                && loss.why.contains(expression)),
            "{expression}: {:?}",
            partial.omissions()
        );
        assert_eq!(partial.into_partial_model().parts().len(), 1);
    }
}

#[test]
fn hose_elbow() {
    compare(
        include_str!("../../../models/ladder/hose-elbow.fcad"),
        "wall",
        2.2,
    );
}
