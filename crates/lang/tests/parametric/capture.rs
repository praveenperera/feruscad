//! Checked models, edits and rebuilds through the public interface.
mod always;

use feruscad::{Design, Exceptions, Printer, Volume};
use feruscad_files::graph::{FeatureGraph, FeatureKind};
use feruscad_files::parametric::{
    Boolean, Check, EdgeName, FirstWork, Formula, IntentKind, Key, Limit, ModelError, Operand,
    Origin, Outcome, ParametricModel, PlannedFeature, PlannedPlane, PlannedRule, Status,
    StepOrigin, Support, Work,
};
use feruscad_kernel::{FaceName, PlaneName};
use feruscad_lang::parametric::{Capture, Error, lower, lower_part};
use feruscad_lang::source::Source;
use feruscad_lang::{Job, run};

fn k(s: &str) -> Key {
    s.parse().unwrap()
}

fn capture(program: &str) -> Capture {
    let source = Source::new("assembly.fcad", program);
    match lower(&source, k("assembly")) {
        Ok(m) => m,
        Err(Error::Language(errors)) => panic!(
            "{}",
            errors
                .iter()
                .map(|d| d.render(&source))
                .collect::<Vec<_>>()
                .join("\n")
        ),
        Err(e) => panic!("{e:?}"),
    }
}

fn model(program: &str) -> ParametricModel {
    capture(program).into_complete().unwrap()
}

const ASSEMBLY: &str = r#"//! Plate and lid
/// Plate thickness
input thick: Length = 0.5cm in 3mm..=9mm
require thick > 3mm, "leave stock"
let width = thick * 6
fn build() -> Result<Design> {
    let gap = thick / 10
    let radius = width / 12
    require gap >= 0.4mm, "running clearance"
    let stock = rectangle(height: 20mm, width)?.extrude(thick)?.named("stock")?
    let drill = cylinder(radius, height: thick + 2mm, at: (0mm, 0mm, -1mm))?.named("drill")?
    let bored = stock.cut(drill)?
    let rim = bored.named_edges("stock".end(), "stock".side(0, of: 4))?
    let base = bored.fillet(rim, radius: gap)?
    let cover = box(width, depth: 20mm, height: 2mm, center: (0mm,0mm,1mm))?.named("cover")?
    let plate = part("plate",base)?
    let lid = part("lid",cover)?
    let top = base.named_face("stock".end())?.seat(of: plate)?
    let bottom = cover.named_face("cover".start())?.seat(of: lid)?
    let rests = top.distance(bottom, gap)?
    let pair = assembly("pair", parts: [plate,lid])?.mated([rests], held: [plate])?
    design(parts: pair.parts()?)
}"#;

#[test]
fn changes_reach_the_tool_edge_mate_and_guards() {
    let Capture::Complete(m) = capture(ASSEMBLY) else {
        panic!("the assembly should retain both parts and their mate")
    };
    assert!(m.transfers().is_empty(), "{:?}", m.transfers());
    let p = &m.parts()[0];
    let body = p.single_body().unwrap();
    assert_eq!(body.first.origin(), Origin::Authored);
    assert!(
        p.constraints()
            .all(|(_, origin, _)| origin == Origin::Authored)
    );
    let mut inferred = p.clone();
    inferred.single_body_mut().unwrap().then[0].origin = StepOrigin::Inferred;
    assert!(
        inferred
            .constraints()
            .any(|(name, origin, _)| name.as_str() == "drill" && origin == Origin::Inferred)
    );
    let FirstWork::Pad { sketch, .. } = &body.first.work else {
        panic!()
    };
    assert!(
        sketch
            .rules()
            .iter()
            .any(|r| matches!(r, PlannedRule::Horizontal { .. }))
    );
    let Work::Boolean {
        op: Boolean::Cut,
        tool: Operand::Prism { on, .. },
    } = &body.then[0].work
    else {
        panic!("the cylinder should be a finite free tool")
    };
    assert_eq!(
        m.parameters().value_of(on.offset().unwrap()).unwrap().value,
        -1.
    );
    assert!(matches!(body.then[1].work, Work::Round { .. }));
    let affected = m.affected_by(&k("thick")).unwrap();
    assert!(affected.parameters.contains("radius"));
    assert!(
        affected
            .features
            .contains(&(k("plate"), k("plate"), k("drill")))
    );
    assert!(affected.mates.contains("mate_1"));
    assert_eq!(affected.requirements.len(), 4);
    let initial = m.rebuild().unwrap();
    assert_eq!(initial.model().open_requirements().count(), 0);
    let changed = initial
        .model()
        .with_parameter(&k("thick"), Formula::mm(3.))
        .unwrap();
    assert!(
        changed
            .requirements()
            .all(|(_, s)| matches!(s, Status::Invalidated { .. }))
    );
    let now = changed.rebuild().unwrap();
    assert_eq!(now.model().open_requirements().count(), 2);
    assert_eq!(
        now.model().parameters().value(&k("width")).unwrap().value,
        18.
    );
    for (built, height) in [(&initial, 5.), (&now, 3.)] {
        let base = built.part(&k("plate")).unwrap().single_body().unwrap();
        assert!((base.solid.bounds().high.z - height).abs() < 1e-6);
        let lid = built.solid(&k("lid")).unwrap().unwrap();
        assert!((lid.bounds().low.z - height * 1.1).abs() < 1e-5);
    }
}

#[test]
fn a_missing_ball_requires_explicit_acceptance_of_the_washer_alone() {
    let captured = capture(
        r#"//! Washer
/// Outer radius
input radius: Length = 12mm in 5mm..=20mm
fn build() -> Result<Design> {
    let outline = circle(radius)?
    let hole = circle(radius: radius / 4)?
    let ring = outline.with_holes([hole])?.extrude(2mm)?
    require ring.size().x <= 30mm
    let washer = part("washer",ring)?
    let ball = part("ball",sphere(radius, center: (0mm,0mm,0mm))?.resized(x: 4mm)?)?
    design(parts: [washer,ball], requirements: [washer.fits_in((30mm,30mm,3mm))?])
}"#,
    );
    assert!(matches!(captured, Capture::Partial(_)));
    let partial = captured.into_complete().unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .any(|t| t.what == IntentKind::Features
                && t.outcome == Outcome::Unsupported
                && t.origin == Origin::Authored
                && t.why.contains(r#"part("ball",sphere("#))
    );
    assert_eq!(partial.omissions(), partial.transfers());
    let notes = partial.transfers().to_vec();
    let m = partial.into_partial_model();
    assert_eq!(m.transfers(), notes);
    assert_eq!(m.parts().len(), 1);
    assert_eq!(m.parts()[0].name, k("washer"));
    let built = m.rebuild().unwrap();
    assert_eq!(built.model().open_requirements().count(), 0);
    let m = built
        .model()
        .with_parameter(&k("radius"), Formula::mm(16.))
        .unwrap();
    assert_eq!(m.rebuild().unwrap().model().open_requirements().count(), 3);
}

#[test]
fn type_errors_never_become_dimensions() {
    let source = Source::new("bad.fcad", ASSEMBLY.replace("thick * 6", "thick + 6deg"));
    assert!(matches!(lower(&source, k("bad")), Err(Error::Language(_))));
}

#[test]
fn explicit_constraints_survive_an_edit() {
    let m = model(
        r#"//! Sketch
/// Length
input run: Length = 10mm in 8mm..=15mm
fn build() -> Result<Design> {
    let profile = sketch_polygon(
        near: [(0mm,0mm),(10mm,0mm),(10mm,10mm),(0mm,10mm),(5mm,5mm),(0mm,0mm)],
        rules: [pin_at(0,(0mm,0mm)), horizontal(0,1), vertical(1,2), parallel(0,1,3,2),
            perpendicular(0,1,0,3), equal_length(0,1,1,2), sketch_distance(0,1,run),
            symmetric(0,2,4), tangent(0,1,2), coincident(0,5), sketch_angle(0,1,1,2,90deg)],
        outline: [0,1,2,3])?
    design(parts: [part("square",profile.extrude(2mm)?)?])
}"#,
    );
    assert!(m.transfers().is_empty());
    let built = m
        .with_parameter(&k("run"), Formula::mm(12.))
        .unwrap()
        .rebuild()
        .unwrap();
    let p = built.parts()[0].single_body().unwrap();
    assert!((p.solid.bounds().high.y - 12.).abs() < 1e-5);
    assert!((p.sketches[0].places[4].1.x - 6.).abs() < 1e-5);
}

#[test]
fn clearance_and_an_external_fit_have_distinct_verdicts() {
    let partial = capture(
        r#"//! Gap
/// Separation
input offset: Length = 5mm in 3mm..=8mm
fn build() -> Result<Design> {
    let one = part("one",box(width: 10mm, depth: 10mm, height: 2mm, center: (0mm,0mm,1mm))?)?
    let two = part("two",box(width: 10mm, depth: 10mm, height: 2mm, center: (0mm,0mm,offset))?)?
    require one.box_gap(two)? >= 1.5mm
    design(parts: [one,two], fits: [one.clearance(two, gap: 0.5mm, along: X)?])
}"#,
    )
    .into_complete()
    .unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .any(|t| t.what == IntentKind::Requirements)
    );
    let m = partial.into_partial_model();
    let built = m.rebuild().unwrap();
    assert_eq!(built.model().open_requirements().count(), 1);
    let edited = built
        .model()
        .with_parameter(&k("offset"), Formula::mm(4.))
        .unwrap();
    assert_eq!(
        edited
            .rebuild()
            .unwrap()
            .model()
            .open_requirements()
            .count(),
        2
    );
}

#[test]
fn rebuilt_volume_matches_the_interpreter_at_two_sizes() {
    let source = Source::new("plate.fcad", ASSEMBLY);
    let original = model(ASSEMBLY);
    for mm in [5., 7.] {
        let outcome = run(&Job {
            source: &source,
            sizes: &[("thick".into(), format!("{mm}mm"))],
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &|_| unreachable!(),
        });
        let design = outcome
            .design
            .unwrap_or_else(|| panic!("{:?}", outcome.checked.problems));
        let changed = original
            .with_parameter(&k("thick"), Formula::mm(mm))
            .unwrap();
        let built = changed.rebuild().unwrap();
        let plate = design
            .parts()
            .iter()
            .find(|p| p.name().as_str() == "plate")
            .unwrap();
        let expected = plate.volume().in_mm3();
        let actual = built
            .part(&k("plate"))
            .unwrap()
            .single_body()
            .unwrap()
            .solid
            .volume();
        assert!((expected - actual).abs() < 1e-5, "{expected} vs {actual}");
    }
}

#[test]
fn expression_edits_invalidate_their_guards() {
    let built = model(ASSEMBLY).rebuild().unwrap();
    let gap = k("gap");
    let affected = built.model().affected_by(&gap).unwrap();
    assert_eq!(affected.requirements.len(), 1);
    assert!(affected.mates.contains("mate_1"));
    let updated = built
        .model()
        .with_parameter(&gap, Formula::of(&k("thick")) / 20.)
        .unwrap();
    assert!(matches!(
        updated
            .status(affected.requirements.first().unwrap())
            .unwrap(),
        Status::Invalidated { .. }
    ));
    assert_eq!(
        updated
            .rebuild()
            .unwrap()
            .model()
            .open_requirements()
            .count(),
        1
    );
    assert!(updated.with_parameter(&gap, Formula::degrees(1.)).is_err());
}

#[test]
fn thickness_and_volume_limits_follow_their_own_inputs() {
    let m = model(
        r#"//! Wall
/// Wall thickness
input wall: Length = 3mm in 1mm..=8mm
/// Panel height
input height: Length = 10mm in 8mm..=20mm
require wall >= 2mm && wall < 5mm, "wall thickness"
fn build() -> Result<Design> {
    let panel = part("panel", rectangle(width: 20mm, height)?.extrude(wall)?)?
    let material = panel.volume()
    require material >= 400mm3
    design(parts: [panel], requirements: [panel.volume_at_most(1cm3)?])
}"#,
    );
    assert!(m.transfers().is_empty(), "{:?}", m.transfers());
    let built = m.rebuild().unwrap();
    assert_eq!(built.model().open_requirements().count(), 0);
    assert_eq!(m.affected_by(&k("wall")).unwrap().requirements.len(), 6);
    assert_eq!(m.affected_by(&k("height")).unwrap().requirements.len(), 4);
    let enlarged = built
        .model()
        .with_parameter(&k("height"), Formula::mm(20.))
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(enlarged.model().open_requirements().count(), 1);
    let thin = built
        .model()
        .with_parameter(&k("wall"), Formula::mm(1.))
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(thin.model().open_requirements().count(), 2);
}

#[test]
fn a_cut_changes_the_finished_size_and_volume() {
    let m = model(
        r#"//! Trim the end of a plate
/// Width removed
input trim: Length = 2mm in 1mm..=3mm
fn build() -> Result<Design> {
    let stock = box(width: 10mm, depth: 10mm, height: 2mm, center: (5mm,0mm,1mm))?
    let minimum = 150mm3
    let tool = box(width: trim * 2, depth: 12mm, height: 4mm, center: (10mm,0mm,1mm))?
    let plate = part("plate",stock.cut(tool)?)?
    design(parts: [plate], requirements: [
        plate.fits_in((8.5mm,11mm,3mm))?,
        plate.volume_at_least(minimum)?,
        plate.volume_at_most(170mm3)?
    ])
}"#,
    );
    assert!(m.transfers().is_empty(), "{:?}", m.transfers());
    let trim = k("trim");
    let affected = m.affected_by(&trim).unwrap();
    assert_eq!(affected.features.len(), 1);
    assert_eq!(affected.requirements.len(), 7);
    let built = m.rebuild().unwrap();
    assert_eq!(built.model().open_requirements().count(), 0);
    let invalid = m
        .with_parameter(&k("minimum"), Formula::fixed(Volume::mm3(0.)))
        .unwrap();
    assert_eq!(
        invalid
            .rebuild()
            .unwrap()
            .model()
            .open_requirements()
            .count(),
        1
    );
    for (width, failures) in [(1., 2), (3., 1)] {
        let edited = built
            .model()
            .with_parameter(&trim, Formula::mm(width))
            .unwrap();
        let rebuilt = edited.rebuild().unwrap();
        assert_eq!(rebuilt.model().open_requirements().count(), failures);
    }
}

#[test]
fn an_omitted_body_cannot_pass_a_volume_check() {
    let partial = capture(
        r#"//! Mixed solids
fn build() -> Result<Design> {
    let plate = part("plate", rectangle(width: 10mm, height: 10mm)?.extrude(2mm)?)?
    let ball = part("ball", sphere(radius: 2mm, center: (0mm,0mm,0mm))?.resized(x: 4mm)?)?
    design(parts: [plate, ball], requirements: [ball.volume_at_most(1cm3)?])
}"#,
    )
    .into_complete()
    .unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .any(|t| t.what == IntentKind::Requirements)
    );
    let m = partial.into_partial_model();
    let rebuilt = m.rebuild().unwrap();
    assert_eq!(rebuilt.model().open_requirements().count(), 1);
    assert!(matches!(
        rebuilt.model().requirements().next().unwrap().1,
        Status::Unchecked
    ));
}

fn interpreted(program: &str) -> Design {
    let source = Source::new("parity.fcad", program);
    let outcome = feruscad_lang::capture::run(&Job {
        source: &source,
        sizes: &[],
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap_or_else(|errors| panic!("{errors:?}"));
    outcome
        .design
        .unwrap_or_else(|| panic!("{:?}", outcome.checked.problems))
}

fn matching_volume(program: &str) -> f64 {
    let design = interpreted(program);
    let expected = design.parts()[0].volume().in_mm3();
    let built = model(program).rebuild().unwrap();
    let actual = built.parts()[0].single_body().unwrap().solid.volume();
    assert!(
        (actual - expected).abs() < 1e-8,
        "{actual} vs {expected}\n{program}"
    );
    actual
}

#[test]
fn chamfers_follow_each_named_pocket_wall_at_the_rim_and_floor() {
    for wall in 0..4 {
        for face in [r#""stock".end()"#, r#""pocket".start()"#] {
            let program = format!(
                r#"//! Pocket
fn build() -> Result<Design> {{
    let stock = box(width: 20mm, depth: 10mm, height: 5mm, center: (0mm,0mm,2.5mm))?.named("stock")?
    let tool = box(width: 8mm, depth: 6mm, height: 3mm, center: (0mm,0mm,4.5mm))?.named("pocket")?
    let cut = stock.cut(tool)?
    let edges = cut.named_edges({face}, "pocket".side({wall}, of: 4))?
    let plate = cut.chamfer(edges, size: 0.5mm)?
    design(parts: [part("plate", plate)?])
}}"#
            );
            let design = interpreted(&program);
            let bodies = design.parts()[0].bodies();
            let expected = bodies[0].solid().kernel();
            let built = model(&program).rebuild().unwrap();
            let actual = &built.parts()[0].single_body().unwrap().solid;
            let side = FaceName::feature("pocket").side(wall, 4);
            assert_eq!(
                actual.named_surface(&side).unwrap(),
                expected.named_surface(&side).unwrap()
            );
            assert!(
                (actual.volume() - expected.volume()).abs() < 1e-8,
                "{wall} on {face}"
            );
        }
    }
}

#[test]
fn pinned_points_start_at_the_authors_guesses() {
    let volume = matching_volume(
        r#"//! Two solutions
fn build() -> Result<Design> {
    let p = sketch_polygon(near: [(0mm,0mm),(6mm,0mm),(0mm,0mm),(0mm,10mm)],
        rules: [pin_at(0,(10mm,0mm)), horizontal(0,1), sketch_distance(0,1,8mm),
                pin_at(2,(0mm,0mm)), pin_at(3,(0mm,10mm))], outline: [2,1,3])?
    design(parts: [part("triangle", p.extrude(2mm)?)?])
}"#,
    );
    assert!((volume - 180.).abs() < 1e-8);
}

#[test]
fn a_free_sketch_uses_the_same_solution_as_the_interpreter() {
    let program = r#"//! A free angle
fn build() -> Result<Design> {
    let p = sketch_polygon(near: [(0mm,0mm),(6mm,3mm),(0mm,0mm),(0mm,10mm)],
        rules: [pin_at(0,(10mm,0mm)), sketch_distance(0,1,8mm),
                pin_at(2,(0mm,0mm)), pin_at(3,(0mm,10mm))], outline: [2,1,3])?
    design(parts: [part("triangle", p.extrude(2mm)?)?])
}"#;
    matching_volume(program);
    assert_eq!(
        model(program).rebuild().unwrap().parts()[0]
            .single_body()
            .unwrap()
            .sketches[0]
            .freedom,
        1
    );
}

#[test]
fn clockwise_polygons_and_solved_outlines_rebuild() {
    for profile in [
        "polygon([(0mm,0mm),(0mm,10mm),(10mm,0mm)])?",
        "sketch_polygon(near: [(0mm,0mm),(0mm,10mm),(10mm,0mm)], rules: [pin_at(0,(0mm,0mm))], outline: [0,1,2])?",
    ] {
        let program = format!(
            r#"//! Triangle
fn build() -> Result<Design> {{
    design(parts: [part("triangle", {profile}.extrude(2mm)?)?])
}}"#
        );
        assert!((matching_volume(&program) - 100.).abs() < 1e-8);
    }
}

#[test]
fn destructuring_hides_every_previous_binding() {
    let program = r#"//! Tuple
fn build() -> Result<Design> {
    let w = 5mm
    let d = 5mm
    let (w, d) = (10mm, 4mm)
    let wide = part("wide", rectangle(width: w, height: 4mm)?.extrude(2mm)?)?
    let deep = part("deep", rectangle(width: 10mm, height: d)?.extrude(2mm)?)?
    let kept = part("kept", rectangle(width: 3mm, height: 4mm)?.extrude(2mm)?)?
    design(parts: [wide, deep, kept])
}"#;
    let design = interpreted(program);
    for part in &design.parts()[..2] {
        assert!((part.volume().in_mm3() - 80.).abs() < 1e-8);
    }
    let rebuilt = model(program).rebuild().unwrap();
    assert_eq!(rebuilt.parts().len(), 3);
    for part in design.parts() {
        let plan = rebuilt.part(&k(part.name().as_str())).unwrap();
        let body = plan.single_body().unwrap();
        assert!(body.matches_solid(part.bodies()[0].solid().kernel()));
    }
}

#[test]
fn fits_in_uses_the_same_rounding_allowance_as_verification() {
    for (width, fits) in [
        ("7.3", true),
        ("7.3000000005", true),
        ("7.300000002", false),
    ] {
        let program = format!(
            r#"//! Exact fit
fn build() -> Result<Design> {{
    let plate = part("plate", box(width: {width}mm, depth: 8mm, height: 2mm, center: (9.9mm,0mm,1mm))?)?
    design(parts: [plate], requirements: [plate.fits_in((7.3mm,8mm,2mm))?])
}}"#
        );
        assert_eq!(
            interpreted(&program).verify(&Exceptions::none()).is_ok(),
            fits
        );
        let built = model(&program).rebuild().unwrap();
        assert_eq!(
            built.model().open_requirements().count(),
            usize::from(!fits)
        );
    }
}

#[test]
fn repeated_tool_names_and_generated_names_do_not_hide_steps() {
    for (first, second) in [("hole", "hole"), ("base", "step_1")] {
        let program = format!(
            r#"//! Two holes
fn build() -> Result<Design> {{
    let stock = rectangle(width: 20mm, height: 10mm)?.extrude(2mm)?
    let left = cylinder(radius: 1mm, height: 4mm, at: (-4mm,0mm,-1mm))?.named("{first}")?
    let right = cylinder(radius: 1mm, height: 4mm, at: (4mm,0mm,-1mm))?.named("{second}")?
    design(parts: [part("plate", stock.cut(left)?.cut(right)?)?])
}}"#
        );
        matching_volume(&program);
        let m = model(&program);
        let part = m.parts()[0].single_body().unwrap();
        assert_eq!(part.then.len(), 2);
        assert_eq!(part.then[0].name, k(first));
        assert_ne!(part.first.name, part.then[0].name);
        assert_ne!(part.then[0].name, part.then[1].name);
        if first != second {
            assert_eq!(part.then[1].name, k(second));
        }
    }
}

#[test]
fn a_shared_face_label_never_selects_only_one_pocket() {
    let program = r#"//! Shared rim
fn build() -> Result<Design> {
    let stock = rectangle(width: 20mm, height: 10mm)?.extrude(2mm)?.named("stock")?
    let left = box(width: 2mm, depth: 3mm, height: 4mm, center: (-4mm,0mm,1mm))?.named("hole")?
    let right = box(width: 2mm, depth: 3mm, height: 4mm, center: (4mm,0mm,1mm))?.named("hole")?
    let plate = stock.cut(left)?.cut(right)?
    let edges = plate.named_edges("stock".end(), "hole".side(0, of: 4))?
    let finished = plate.chamfer(edges, size: 0.5mm)?
    design(parts: [part("plate", finished)?, part("plain", stock)?])
}"#;
    let design = interpreted(program);
    assert!((design.parts()[0].volume().in_mm3() - 375.5).abs() < 1e-8);
    let partial = capture(program).into_complete().unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .any(|note| note.what == IntentKind::Features && note.why.contains("plate"))
    );
    let kept = partial.into_partial_model();
    assert_eq!(kept.parts().len(), 1);
    assert_eq!(kept.parts()[0].name, k("plain"));
}

fn check_doublings(count: u32) {
    use std::fmt::Write;

    let mut program =
        String::from("//! Doublings\nfn build() -> Result<Design> {\n    let n0 = 1\n");
    for i in 1..=count {
        let prev = i - 1;
        writeln!(program, "    let n{i} = n{prev} + n{prev}").unwrap();
    }
    writeln!(program, "    require n{count} == {}", 1_u64 << count).unwrap();
    program.push_str(
        "    design(parts: [part(\"a\", rectangle(width: 3mm, height: 4mm)?.extrude(2mm)?)?])\n}",
    );
    let captured = model(&program);
    assert_eq!(captured.requirements().len(), 1);
    assert_eq!(
        captured
            .rebuild()
            .unwrap()
            .model()
            .open_requirements()
            .count(),
        0
    );
}

#[test]
fn whole_number_bindings_stay_small() {
    check_doublings(17);
    check_doublings(30);
}

#[test]
fn sketched_hole_and_outline_solve_independently() {
    let volume = matching_volume(
        r#"//! Independent sketches
fn build() -> Result<Design> {
    let outer = sketch_polygon(near: [(-72.4mm,-59.2mm),(75.1mm,-34.3mm),(7.6mm,6.5mm),(-21.8mm,69.3mm)],
        rules: [pin_at(0,(-50mm,-50mm)), horizontal(0,1), sketch_distance(0,1,100mm), sketch_distance(1,2,100mm),
                perpendicular(0,1,1,2), sketch_distance(2,3,100mm), sketch_distance(3,0,100mm)], outline: [0,1,2,3])?
    let hole = sketch_polygon(near: [(0mm,0mm),(0mm,10mm),(-2.5mm,-11.8mm)],
        rules: [pin_at(0,(0mm,0mm)), pin_at(1,(0mm,10mm)), sketch_distance(0,2,7.4mm), sketch_distance(1,2,6.2mm)], outline: [0,1,2])?
    design(parts: [part("a", outer.with_holes([hole])?.extrude(2mm)?)?])
}"#,
    );
    assert!((volume - 19954.246).abs() < 0.001);
}

fn refused(program: &str) {
    let source = Source::new("refused.fcad", program);
    let outcome = feruscad_lang::capture::run(&Job {
        source: &source,
        sizes: &[],
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap_or_else(|errors| panic!("{errors:?}"));
    assert!(outcome.design.is_none(), "{program}");
}

#[test]
fn unused_fallible_bindings_are_reported() {
    for (label, statement) in [
        (
            "verify",
            r#"let _ = design(parts: [a], requirements: [a.volume_at_most(1mm3)?])?.verify()?"#,
        ),
        (
            "check_clearance",
            r#"let _ = assembly("pair", parts: [a,b])?.check_clearance(least: 1mm)"#,
        ),
        (
            "mated",
            r#"let top = stock.named_face("stock".end())?.seat(of: a)?
    let bottom = stock.named_face("stock".start())?.seat(of: b)?
    let _unused = assembly("pair", parts: [a,b])?.mated([top.distance(bottom, gap: 1mm)?, top.distance(bottom, gap: 2mm)?], held: [a])?"#,
        ),
        (
            "box",
            "let _bad = box(width: -1mm, depth: 1mm, height: 1mm, center: (0mm,0mm,0mm))?",
        ),
    ] {
        let program = format!(
            r#"//! Discarded result
fn build() -> Result<Design> {{
    let stock = box(width: 10mm, depth: 10mm, height: 10mm, center: (0mm,0mm,5mm))?.named("stock")?
    let a = part("a", stock)?
    let b = part("b", stock)?
    {statement}
    design(parts: [a,b])
}}"#
        );
        refused(&program);
        let partial = capture(&program).into_complete().unwrap_err();
        assert!(
            partial.omissions().iter().any(|t| t.why.contains(label)),
            "{label}: {:?}",
            partial.omissions()
        );
        assert_eq!(partial.into_partial_model().parts().len(), 2);
    }
}

#[test]
fn size_guards_measure_the_finished_solid_without_fit_slack() {
    for guard in ["a.size().x <= 7.3mm", "7.3mm >= a.size().x"] {
        let program = format!(
            r#"//! Rounded size
fn build() -> Result<Design> {{
    let a = part("a", box(width: 7.3mm, depth: 8mm, height: 2mm, center: (9.9mm,0mm,1mm))?)?
    require {guard}
    design(parts: [a])
}}"#
        );
        refused(&program);
        let rebuilt = model(&program).rebuild().unwrap();
        assert!(
            rebuilt.parts()[0]
                .single_body()
                .unwrap()
                .solid
                .bounds()
                .size()
                .x
                > 7.3
        );
        assert_eq!(rebuilt.model().open_requirements().count(), 1);
    }
}

/// The checks that came over from `require` in a function whose result goes to these lines
fn kept_checks(lines: &str) -> Vec<Check> {
    let program = format!(
        r#"//! Plate with a gap
/// One side
input a: Length = 20mm in 5mm..=30mm
/// Other side
input b: Length = 8mm in 5mm..=30mm
/// Whether there is more to it
input more: Bool = true
fn near(a: Length, b: Length) -> Result<Length> {{
    require a - b >= 1mm, "apart"
    Ok(a - b)
}}
fn through(a: Length, b: Length) -> Result<Length> {{
    near(a, b)
}}
fn build() -> Result<Design> {{
    {lines}
    design(parts: [part("plate", box(width: a, depth: 20mm, height: b, center: (0mm, 0mm, 0mm))?)?])
}}"#
    );
    let model = match capture(&program) {
        Capture::Complete(model) => model,
        Capture::Partial(partial) => partial.into_partial_model(),
    };
    let all = model.requirements();
    all.filter(|(own, _)| own.reason == "apart")
        .map(|(own, _)| own.check.clone())
        .collect()
}

#[test]
fn a_requirement_counts_only_if_its_failure_ends_the_run() {
    for lines in [
        "let _own = near(a, b)?",
        "let _own = through(a, b)?",
        "let gap = near(a, b)\n    let _own = gap?",
        "let _own = { let gap = near(a, b)\n gap }?",
        "let _own = match near(a, b) { Ok(own) => own, Err(why) => return Err(why) }",
        "let _own = for _ in 0..1 with all = 0mm { let gap = near(a, b)\n all + gap? }",
        "let _own = near(a, b)? > 1mm && a > 15mm",
        "let _own = true && near(a, b)? > 1mm",
        "let _own = false || near(a, b)? > 1mm",
        "let _own = for _ in 0..1 if near(a, b)? > 1mm { 1mm }",
        "if a < 15mm { return Err(fault(\"small\")) }\n    let _own = near(a, b)?",
    ] {
        let found = kept_checks(lines);
        let wanted = Check::Formula {
            left: Formula::of(&k("a")) - Formula::of(&k("b")),
            limit: Limit::GreaterOrEqual,
            right: Formula::mm(1.),
        };
        assert_eq!(found, [wanted], "{lines}");
    }
    for lines in [
        "let _own = near(a, b)",
        "let _own = through(a, b)",
        "let _own = [near(a, b)]",
        "let _own = { let gap = near(a, b)\n gap }",
        "let _own = match near(a, b) { Ok(own) => own, Err(_) => 2mm }",
        "let gap = near(a, b)\n    let _own = if a > 25mm { gap? } else { 2mm }",
        "let gap = near(a, b)\n    let _own = a > 25mm && gap? > 1mm",
        "let _own = a > 15mm && near(a, b)? > 1mm",
        "let _own = a < 15mm || near(a, b)? > 1mm",
        "let _own = a < 15mm || { let gap = near(a, b)?\n gap > 1mm }",
        "let _own = false && near(a, b)? > 1mm",
        "let _own = for _ in 0..2 if a > 15mm && near(a, b)? > 1mm { 1mm }",
        "let _own = for _ in 0..0 { near(a, b)? }",
        "let _own = if more { Some(near(a, b)?) } else { None }",
        "let _own = match near(a, b: 6mm) { Ok(_far) => Ok(near(a, b)?), Err(why) => Err(why) }",
        "if a < 15mm { return design(parts: [part(\"small\", box(width: a, depth: 5mm, height: 5mm, center: (0mm, 0mm, 0mm))?)?]) }\n    let _own = near(a, b)?",
    ] {
        assert_eq!(kept_checks(lines), [], "{lines}");
    }
}

#[test]
fn a_size_alias_follows_edits_to_the_finished_part() {
    let program = r#"//! Measured width
/// Amount removed
input trim: Length = 2mm in 1mm..=3mm
fn build() -> Result<Design> {
    let stock = box(width: 10mm, depth: 10mm, height: 2mm, center: (5mm,0mm,1mm))?
    let tool = box(width: trim * 2, depth: 12mm, height: 4mm, center: (10mm,0mm,1mm))?
    let cut = stock.cut(tool)?
    let dims = cut.size()
    let width = dims.x
    require width > 0mm && width <= 8mm
    design(parts: [part("plate", cut)?])
}"#;
    let built = model(program).rebuild().unwrap();
    assert_eq!(built.model().open_requirements().count(), 0);
    let changed = built
        .model()
        .with_parameter(&k("trim"), Formula::mm(1.))
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(
        changed.parts()[0]
            .single_body()
            .unwrap()
            .solid
            .bounds()
            .size()
            .x,
        9.
    );
    assert_eq!(changed.model().open_requirements().count(), 1);
}

#[test]
fn zero_default_plane_keeps_its_driver_through_rebuilds() {
    let source = Source::new(
        "raised.fcad",
        r#"//! Raised pin
/// Base height
input z0: Length = 0mm in 0mm..=5mm
fn build() -> Result<Design> {
    let base = z0 + 3mm
    let stock = box(width: 30mm, depth: 20mm, height: 6mm, center: (15mm, 10mm, base))?
    design(parts: [part("pin", stock)?])
}"#,
    );
    let plan = lower_part(&source, k("raised"), k("pin"))
        .unwrap()
        .into_complete()
        .unwrap();
    let FirstWork::Pad { on, .. } = &plan.parts()[0].single_body().unwrap().first.work else {
        panic!()
    };
    let offset = on.offset().unwrap();
    assert_eq!(offset.parameters(), [k("base")].into());
    assert!(plan.affected_by(&k("z0")).unwrap().features.contains(&(
        k("pin"),
        k("pin"),
        k("base")
    )));
    let mut current = plan;
    for z in [0., 2., 0.] {
        current = current.with_parameter(&k("z0"), Formula::mm(z)).unwrap();
        let built = current.rebuild().unwrap();
        let bounds = built
            .part(&k("pin"))
            .unwrap()
            .single_body()
            .unwrap()
            .solid
            .bounds();
        assert_eq!((bounds.low.z, bounds.high.z), (z, z + 6.));
    }
}

#[test]
fn selected_definition_excludes_track_and_shadowed_equations() {
    let track = Source::new(
        "marble-track.fcad",
        include_str!("../../../../models/ladder/marble-track.fcad"),
    );
    let pin = lower_part(&track, k("track"), k("pin"))
        .unwrap()
        .into_complete()
        .unwrap();
    assert!(pin.parameters().formulas().is_empty());
    assert_eq!(pin.parts().len(), 1);
    let rebuilt = pin.rebuild().unwrap();
    assert_eq!(
        rebuilt
            .part(&k("pin"))
            .unwrap()
            .single_body()
            .unwrap()
            .solid
            .bounds()
            .high
            .z,
        16.
    );

    let source = Source::new(
        "siblings.fcad",
        r#"//! Pin and stock
/// Stock thickness
input thick: Length = 2mm in 1mm..=5mm
fn build() -> Result<Design> {
    let width = 4mm * 90deg.radians()
    let stock = rectangle(width, height: 5mm)?.extrude(2mm)?
    let width = thick * 3
    let pin = rectangle(width, height: 8mm)?.extrude(4mm)?
    design(parts: [part("stock", stock)?, part("pin", pin)?])
}"#,
    );
    let pin = lower_part(&source, k("siblings"), k("pin"))
        .unwrap()
        .into_complete()
        .unwrap();
    assert_eq!(pin.parameters().formulas().len(), 2);
    let built = pin
        .with_parameter(&k("thick"), Formula::mm(3.))
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(
        built
            .part(&k("pin"))
            .unwrap()
            .single_body()
            .unwrap()
            .solid
            .bounds()
            .size()
            .x,
        9.
    );
}

#[test]
fn lower_part_keeps_own_checks_and_ignores_unrelated_split_parts() {
    let source = Source::new(
        "checked_pin.fcad",
        r#"//! Checked pin
/// Pin height
input tall: Length = 5mm in 1mm..=9mm
fn build() -> Result<Design> {
    let pin = part("pin", rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(tall)?)?
    ensure(tall < 8mm, "too tall")?
    design(parts: [pin], requirements: [pin.fits_in((10mm, 10mm, 10mm))?])
}"#,
    );
    let plan = lower_part(&source, k("checked_pin"), k("pin"))
        .unwrap()
        .into_complete()
        .unwrap();
    let built = plan.rebuild().unwrap();
    assert_eq!(built.model().open_requirements().count(), 0);
    let too_tall = built
        .model()
        .with_parameter(&k("tall"), Formula::mm(9.))
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(too_tall.model().open_requirements().count(), 1);

    let split_source = Source::new(
        "with_split.fcad",
        r#"//! Pin next to split part
/// Pin height
input tall: Length = 5mm in 1mm..=9mm
/// Other width
input wide: Length = 20mm in 10mm..=30mm
fn build() -> Result<Design> {
    let other = box(width: wide, depth: 10mm, height: 4mm, center: (30mm, 0mm, 2mm))?
    let cut = plane(at: (30mm, 0mm, 0mm), facing: direction((1mm, 0mm, 0mm))?)?
    let piece = split("other", other, seams: [seam(cut, .Flat)?])?
    let pin = part("pin", rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(tall)?)?
    ensure(tall < 8mm, "too tall")?
    ensure(wide < 25mm, "other too wide")?
    design(parts: [piece, pin], requirements: [pin.fits_in((10mm, 10mm, 10mm))?])
}"#,
    );
    let partial = lower_part(&split_source, k("with_split"), k("pin"))
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .all(|t| t.what == IntentKind::Requirements),
        "{:?}",
        partial.omissions()
    );
    let model = partial.into_partial_model();
    assert_eq!(model.parts().len(), 1);
    assert_eq!(model.parts()[0].name, k("pin"));
    let too_tall = model
        .with_parameter(&k("tall"), Formula::mm(9.))
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(too_tall.model().open_requirements().count(), 1);
}

#[test]
fn lower_part_keeps_named_constant_check_limits_and_reports_underscore_verify() {
    let source = Source::new(
        "named_limit.fcad",
        r#"//! Named check limit
/// Pin height
input tall: Length = 5mm in 1mm..=9mm
fn build() -> Result<Design> {
    let base_limit = 7mm
    let limit = base_limit + 1mm
    let unused_const = 25mm
    let pin = part("pin", rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(tall)?)?
    ensure(tall < limit, "too tall")?
    design(parts: [pin], requirements: [pin.fits_in((10mm, 10mm, limit))?])
}"#,
    );
    let plan = lower_part(&source, k("named_limit"), k("pin"))
        .unwrap()
        .into_complete()
        .unwrap();
    let param_keys: Vec<_> = plan
        .parameters()
        .formulas()
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert!(param_keys.contains(&"tall"));
    assert!(param_keys.contains(&"base_limit"));
    assert!(param_keys.contains(&"limit"));
    assert!(!param_keys.contains(&"unused_const"));
    let rebuilt = plan.rebuild().unwrap();
    assert_eq!(rebuilt.model().open_requirements().count(), 0);
    let over = rebuilt
        .model()
        .with_parameter(&k("tall"), Formula::mm(9.))
        .unwrap()
        .rebuild()
        .unwrap();
    // Both "too tall" and the Z fits_in limit fire when tall rises to 9 mm.
    assert_eq!(over.model().open_requirements().count(), 2);

    let cross_input = Source::new(
        "cross_input.fcad",
        r#"//! Cross-part limit
/// Pin height
input tall: Length = 5mm in 1mm..=9mm
/// Other width
input other_w: Length = 20mm in 10mm..=30mm
fn build() -> Result<Design> {
    let limit = other_w / 2
    let other = part("other", rectangle(width: other_w, height: 4mm, at: (30mm, 2mm))?.extrude(4mm)?)?
    let pin = part("pin", rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(tall)?)?
    ensure(tall < limit, "under half other")?
    design(parts: [pin, other])
}"#,
    );
    let partial = lower_part(&cross_input, k("cross_input"), k("pin"))
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .all(|t| t.what == IntentKind::Requirements),
        "{:?}",
        partial.omissions()
    );
    let model = partial.into_partial_model();
    assert_eq!(model.parameters().formulas().len(), 1);

    // nothing but the requirement reads the limit, so it is about the pin and no other part
    let own_limit = Source::new(
        "own_limit.fcad",
        r#"//! Limit of its own
/// Pin height
input tall: Length = 5mm in 1mm..=9mm
/// Least height
input least: Length = 2mm in 1mm..=4mm
fn build() -> Result<Design> {
    let limit = least * 2
    let other = part("other", rectangle(width: 20mm, height: 4mm, at: (30mm, 2mm))?.extrude(4mm)?)?
    let pin = part("pin", rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(tall)?)?
    require tall >= limit, "high enough"
    design(parts: [pin, other])
}"#,
    );
    let model = lower_part(&own_limit, k("own_limit"), k("pin"))
        .unwrap()
        .into_complete()
        .unwrap();
    let names = model.parameters().formulas().iter();
    let names: Vec<_> = names.map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["tall", "least", "limit"]);
    // the two ends of each input and the requirement
    assert_eq!(model.requirements().count(), 5);

    let verify_source = Source::new(
        "underscore_verify.fcad",
        r#"//! Named discard verify
fn build() -> Result<Design> {
    let pin = part("pin", rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(5mm)?)?
    let other = part("other", rectangle(width: 8mm, height: 4mm, at: (20mm, 2mm))?.extrude(5mm)?)?
    let _checked = design(parts: [pin])?.verify()?
    design(parts: [pin, other])
}"#,
    );
    let partial = lower_part(&verify_source, k("underscore_verify"), k("pin"))
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .any(|t| t.what == IntentKind::Requirements && t.why.contains("verify")),
        "{:?}",
        partial.omissions()
    );
}

fn edited_volumes(program: &str, width: f64) -> Vec<f64> {
    let source = Source::new("edited.fcad", program);
    let outcome = run(&Job {
        source: &source,
        sizes: &[("width".into(), format!("{width}mm"))],
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    });
    let design = outcome
        .design
        .unwrap_or_else(|| panic!("{:?}", outcome.checked.problems));
    design.parts().iter().map(|p| p.volume().in_mm3()).collect()
}

#[test]
fn free_tools_follow_the_box_and_lid_dimensions() {
    let program = include_str!("box-lid.fcad");
    let mut current = model(program);
    let gap = current.affected_by(&k("gap")).unwrap();
    assert_eq!(gap.features, [(k("lid"), k("lid"), k("step_1"))].into());
    for (width, volume) in [(60., 13632.), (70., 15352.), (60., 13632.)] {
        let expected = edited_volumes(program, width);
        current = current
            .with_parameter(&k("width"), Formula::mm(width))
            .unwrap();
        let built = current.rebuild().unwrap();
        let base = built.part(&k("base")).unwrap().single_body().unwrap();
        let lid = built.part(&k("lid")).unwrap().single_body().unwrap();
        let graph = FeatureGraph::of_model(&built, &[]).unwrap();
        assert_eq!(
            graph.feature("base", "base").unwrap().kind,
            FeatureKind::Pad
        );
        assert_eq!(
            graph.feature("base", "step_1").unwrap().kind,
            FeatureKind::Cut
        );
        assert_eq!(
            graph.feature("lid", "step_1").unwrap().kind,
            FeatureKind::Join
        );
        let json = graph.to_json().unwrap();
        for kind in ["pad", "cut", "join"] {
            assert!(json.contains(&format!(r#""kind": "{kind}""#)));
        }
        for (part, value) in [(base, expected[0]), (lid, expected[1])] {
            assert_eq!(part.stage_count(), 2);
            assert!(part.stage_solid(2).is_none());
            assert_eq!(part.solid.bodies().unwrap().len(), 1);
            assert!((part.solid.volume() - value).abs() < 1e-5);
        }
        assert!((base.solid.volume() - volume).abs() < 1e-5);
        let room = &base.sketches[1];
        assert_eq!(room.plane.origin().z, 2.);
        assert_eq!(room.places[0].1.x, -width / 2. + 2.);
        assert_eq!(room.places[1].1.x, width / 2. - 2.);
        assert_eq!(room.places[0].1.y, -18.);
        assert_eq!(room.places[2].1.y, 18.);
        let tongue = &lid.sketches[1];
        assert_eq!(tongue.places[1].1.x - tongue.places[0].1.x, width - 4.5);
        assert_eq!(
            lid.stage_solid(0).unwrap().bounds().low.z - lid.solid.bounds().low.z,
            4.
        );
        assert!((lid.solid.volume() - (width * 40. * 2. + (width - 4.5) * 35.5 * 4.)).abs() < 1e-5);
    }
}

#[test]
fn intersection_replays_the_tool_chain_before_consuming_it() {
    let program = include_str!("compound.fcad");
    let initial = model(program).rebuild().unwrap();
    let pin = k("pin");
    let operation = k("step_1");
    let mut current = initial.model().clone();
    let id = current.feature_id(&pin, &pin, &k("blank")).unwrap();
    let stock = current.feature_id(&pin, &pin, &k("base")).unwrap();
    let Work::Boolean {
        op: Boolean::Common,
        tool: Operand::Construction(plan),
    } = &current.parts()[0].single_body().unwrap().then[0].work
    else {
        panic!("missing tool chain")
    };
    assert_eq!(plan.then.len(), 1);
    assert_eq!(current.affected_by(&k("width")).unwrap().features.len(), 3);
    for width in [12., 16., 12.] {
        current = current
            .with_parameter(&k("width"), Formula::mm(width))
            .unwrap();
        assert_eq!(current.requirements().count(), 2);
        assert!(
            current
                .requirements()
                .all(|(_, status)| matches!(status, Status::Invalidated { .. }))
        );
        assert_eq!(current.feature_id(&pin, &pin, &k("blank")), Some(id));
        let built = current.rebuild().unwrap();
        let graph = FeatureGraph::of_model(&built, &[]).unwrap();
        assert_eq!(
            graph.feature("pin", "step_1").unwrap().needs,
            ["base", "core"]
        );
        assert_eq!(graph.feature("pin", "core").unwrap().needs, ["blank"]);
        assert_eq!(
            graph.feature("pin", "step_1").unwrap().kind,
            FeatureKind::Common
        );
        assert!(graph.to_json().unwrap().contains(r#""kind": "common""#));
        assert_eq!(
            graph.feature("pin", "blank").unwrap().id,
            Some(id.to_string())
        );
        let result = built.part(&pin).unwrap().single_body().unwrap();
        let operand = result.tool(&operation).unwrap();
        for chain in [result, operand] {
            assert_eq!(chain.stage_count(), 2);
            assert!(chain.stage_solid(chain.stage_count()).is_none());
        }
        assert!((operand.solid.volume() - (width * 14. - 16.) * 6.).abs() < 1e-5);
        assert!((result.solid.volume() - (width * 14. - 16.) * 4.).abs() < 1e-5);
        assert!((result.solid.volume() - edited_volumes(program, width)[0]).abs() < 1e-5);
        current = built.model().clone();
    }
    let renamed = current
        .with_parameter_renamed(&k("width"), &k("span"))
        .unwrap();
    let edited = renamed
        .with_parameter(&k("span"), Formula::mm(14.))
        .unwrap()
        .rebuild()
        .unwrap();
    assert!(
        (edited
            .part(&pin)
            .unwrap()
            .single_body()
            .unwrap()
            .solid
            .volume()
            - 720.)
            .abs()
            < 1e-5
    );
    let blank = FaceName::feature("blank");
    let dependent = current
        .with_feature(
            &pin,
            PlannedFeature {
                name: k("edge"),
                origin: StepOrigin::Authored,
                work: Work::Round {
                    edges: vec![EdgeName([blank.side(0, 4), blank.side(1, 4)])],
                    radius: Formula::mm(1.),
                },
            },
        )
        .unwrap();
    assert!(matches!(dependent.without_feature(&pin, &operation),
        Err(ModelError::NotYet { feature, face }) if feature == k("edge") && face.feature_name() == "blank"));

    let plain = current.without_feature(&pin, &operation).unwrap();
    assert_eq!(plain.feature_id(&pin, &pin, &k("base")), Some(stock));
    for key in [k("blank"), k("core"), operation] {
        assert_eq!(plain.feature_id(&pin, &pin, &key), None);
        assert_eq!(plain.sketch_id(&pin, &pin, &key), None);
    }
    assert_eq!(
        plain.rebuild().unwrap().parts()[0]
            .single_body()
            .unwrap()
            .stage_count(),
        1
    );
}

#[test]
fn a_live_zero_stays_in_the_tool_when_it_cannot_reach_the_cap() {
    let program = include_str!("box-lid.fcad")
        .replace("wall + height / 2", "shift + height / 2")
        .replace(
            "let lip = 4mm",
            "/// Tool start\ninput shift: Length = 0mm in -2mm..=2mm\nlet lip = 4mm",
        );
    let source = Source::new("base.fcad", &program);
    let mut plan = lower_part(&source, k("box"), k("base"))
        .unwrap()
        .into_complete()
        .unwrap();
    for shift in [0., -2., 2., 0.] {
        plan = plan
            .with_parameter(&k("shift"), Formula::mm(shift))
            .unwrap();
        let built = plan.rebuild().unwrap();
        let (extrusions, base) = built.extrusions(&k("base")).unwrap();
        let Work::Pocket {
            on: Support::Plane(plane),
            depth: feruscad_files::parametric::Depth::AlongNormal(height),
            ..
        } = &extrusions.then[0].work
        else {
            panic!("this tool has finite travel from a moving datum");
        };
        assert!(plane.offset().unwrap().parameters().contains(&k("shift")));
        assert_eq!(height.parameters(), [k("height")].into());
        assert_eq!(base.sketches[1].plane.origin().z, shift);
        let expected = 60000. - 56. * 36. * (25. - shift.abs());
        assert!((base.solid.volume() - expected).abs() < 1e-5);
    }
}

#[test]
fn a_rounded_cutter_keeps_its_own_stock_and_edge_references() {
    let program = r#"//! Rounded tool
/// Tool width
input width: Length = 12mm in 10mm..=18mm
fn build() -> Result<Design> {
    let stock = box(width: 24mm, depth: 20mm, height: 6mm, center: (12mm, 10mm, 3mm))?
    let blank = rectangle(width, height: 14mm, at: (12mm, 10mm))?.extrude(3mm)?.named("blank")?
    let edge = blank.named_edges("blank".side(1, of: 4), "blank".side(2, of: 4))?
    let tool = blank.fillet(edge, radius: 2mm)?
    design(parts: [part("pin", stock.cut(tool)?)?])
}"#;
    let initial = model(program);
    for width in [12., 16., 12.] {
        let built = initial
            .with_parameter(&k("width"), Formula::mm(width))
            .unwrap()
            .rebuild()
            .unwrap();
        let pin = built.part(&k("pin")).unwrap().single_body().unwrap();
        let tool = pin.tool(&k("step_1")).unwrap();
        assert_eq!(tool.stage_count(), 2);
        assert!(tool.stage_solid(0).unwrap().volume() > tool.solid.volume());
        assert!((pin.solid.volume() - edited_volumes(program, width)[0]).abs() < 1e-5);
    }
}

#[test]
fn one_free_prism_keeps_its_own_extent_for_each_boolean() {
    let source = r#"//! Finite tool
/// Stock thickness
input thick: Length = 6mm in 4mm..=12mm
fn build() -> Result<Design> {
    let stock = box(width: 24mm, depth: 20mm, height: thick, center: (12mm, 10mm, thick / 2))?
    let block = box(width: 12mm, depth: 14mm, height: 6mm, center: (12mm, 10mm, 5mm))?
    design(parts: [part("result", stock.common(block)?)?])
}"#;
    for (method, operation) in [
        ("common", Boolean::Common),
        ("cut", Boolean::Cut),
        ("join", Boolean::Join),
    ] {
        let design = model(&source.replace("common", method));
        assert!(
            matches!(&design.parts()[0].single_body().unwrap().then[0].work,
            Work::Boolean { op, tool: Operand::Prism { .. } } if *op == operation)
        );
        for thick in [6_f64, 10., 6.] {
            let stock = 24. * 20. * thick;
            let tool = 12. * 14. * 6.;
            let overlap = 12. * 14. * (thick.min(8.) - 2.);
            let expected = match operation {
                Boolean::Common => overlap,
                Boolean::Cut => stock - overlap,
                Boolean::Join => stock + tool - overlap,
            };
            let built = design
                .with_parameter(&k("thick"), Formula::mm(thick))
                .unwrap()
                .rebuild()
                .unwrap();
            let part = built.part(&k("result")).unwrap().single_body().unwrap();
            assert_eq!(part.stage_count(), 2);
            assert!((part.stage_solid(0).unwrap().volume() - stock).abs() < 1e-5);
            assert!((part.solid.volume() - expected).abs() < 1e-5);
        }
    }
}

#[test]
fn a_height_drill_only_uses_a_unique_cap_in_the_writer_copy() {
    let source = include_str!("drill-after-cut.fcad");
    for width in [64, 4, 16] {
        let program = source.replace("width: 64mm", &format!("width: {width}mm"));
        let program = if width == 16 {
            program.replace("depth: 44mm", "depth: 16mm")
        } else {
            program
        };
        let built = model(&program).rebuild().unwrap();
        let part = built.model().parts()[0].single_body().unwrap();
        let graph = FeatureGraph::of_model(&built, &[]).unwrap();
        assert_eq!(
            graph.feature("plate", "step_2").unwrap().kind,
            FeatureKind::Pocket
        );
        assert!(graph.to_json().unwrap().contains(r#""kind": "pocket""#));
        let datum = |work: &Work| {
            matches!(
                work,
                Work::Pocket {
                    on: Support::Plane(PlannedPlane::Canonical {
                        plane: PlaneName::Xy,
                        offset: Some(offset),
                    }),
                    ..
                } if offset.as_ref() == &Formula::of(&k("thick"))
            )
        };
        let (writer, replay) = built.extrusions(&k("plate")).unwrap();
        assert!(datum(&part.then[1].work));
        if width == 16 {
            assert!(
                matches!(&writer.then[1].work, Work::Pocket { on: Support::Face(face), .. }
                if *face == FaceName::feature("base").end())
            );
        } else {
            assert!(datum(&writer.then[1].work));
        }
        assert!(replay.matches_solid(&built.parts()[0].single_body().unwrap().solid));
    }
}

#[test]
fn shared_boolean_subtrees_stop_before_expanding_the_whole_tree() {
    use std::fmt::Write as _;
    let mut source = String::from(
        r#"//! Repeated operands
fn build() -> Result<Design> {
    let s0 = rectangle(width: 60mm, height: 40mm)?.extrude(10mm)?
"#,
    );
    for n in 1..=16 {
        let prev = n - 1;
        writeln!(
            source,
            "    let p{n} = circle(radius: 1mm, at: ({n}mm, 0mm))?.extrude(5mm)?"
        )
        .unwrap();
        writeln!(source, "    let s{n} = s{prev}.common(s{prev}.cut(p{n})?)?").unwrap();
    }
    source.push_str(
        r#"    design(parts: [part("shared", s16)?, part("plain", s0)?])
}"#,
    );
    let partial = capture(&source).into_complete().unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .any(|note| note.what == IntentKind::Features && note.why.contains("shared"))
    );
    let kept = partial.into_partial_model();
    assert_eq!(kept.parts().len(), 1);
    assert_eq!(kept.parts()[0].name, k("plain"));
}

fn interpreted_with(program: &str, sizes: &[(&str, f64)]) -> Design {
    let source = Source::new("edited.fcad", program);
    let owned: Vec<(String, String)> = sizes
        .iter()
        .map(|(name, mm)| ((*name).to_owned(), format!("{mm}mm")))
        .collect();
    let outcome = run(&Job {
        source: &source,
        sizes: &owned,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    });
    outcome
        .design
        .unwrap_or_else(|| panic!("{:?}", outcome.checked.problems))
}

fn assert_solid_matches(
    actual: &feruscad_kernel::Solid,
    expected: &feruscad_kernel::Solid,
    label: &str,
) {
    let ab = actual.bounds();
    let eb = expected.bounds();
    assert!(
        (ab.low - eb.low).len() < 1e-5,
        "{label}: low {:?} vs {:?}",
        ab.low,
        eb.low
    );
    assert!(
        (ab.high - eb.high).len() < 1e-5,
        "{label}: high {:?} vs {:?}",
        ab.high,
        eb.high
    );
    assert!(
        (actual.volume() - expected.volume()).abs() < 1e-4,
        "{label}: volume {} vs {}",
        actual.volume(),
        expected.volume()
    );
    let ac = actual.centroid();
    let ec = expected.centroid();
    assert!((ac - ec).len() < 1e-4, "{label}: centroid {ac:?} vs {ec:?}");
}

#[test]
fn multi_body_part_edits_replay_and_matches_interpreter() {
    let program = r#"//! Two-body holder
/// Base width
input w: Length = 24mm in 16mm..=40mm
/// Pin height
input pin_h: Length = 12mm in 6mm..=24mm
fn build() -> Result<Design> {
    let plate = rectangle(width: w, height: 14mm)?.extrude(5mm)?.named("plate")?
    let hole = cylinder(radius: 2mm, height: 8mm, at: (0mm, 0mm, -1mm))?.named("bore")?
    let base = plate.cut(hole)?
    let pin = circle(radius: 3mm, at: (w / 2 + 8mm, 0mm))?.extrude(pin_h)?.named("pin")?
    let holder = part_of_bodies("holder", [body("base", base)?, body("pin", pin)?])?
    let sibling = part("sibling", rectangle(width: 10mm, height: 10mm)?.extrude(3mm)?)?
    design(
        parts: [holder, sibling],
        requirements: [
            holder.fits_in((60mm, 20mm, 30mm))?,
            holder.volume_at_most(3000mm3)?
        ]
    )
}"#;
    let m = model(program);
    let holder = m.part(&k("holder")).unwrap();
    assert!(holder.is_multi_body());
    assert_eq!(
        holder.body_names().map(Key::as_str).collect::<Vec<_>>(),
        ["base", "pin"]
    );
    // `pin_h` only drives the `pin` body, while `w` drives both
    assert_eq!(
        m.affected_by(&k("pin_h")).unwrap().features,
        [(k("holder"), k("pin"), k("pin"))].into()
    );
    let w_affected = m.affected_by(&k("w")).unwrap();
    assert!(
        w_affected
            .features
            .contains(&(k("holder"), k("base"), k("plate")))
    );
    assert!(
        w_affected
            .features
            .contains(&(k("holder"), k("pin"), k("pin")))
    );

    for (w, pin_h, expected_open) in [(24., 12., 0), (36., 20., 1)] {
        let edited = m
            .with_parameter(&k("w"), Formula::mm(w))
            .and_then(|own| own.with_parameter(&k("pin_h"), Formula::mm(pin_h)))
            .unwrap();
        let built = edited.rebuild().unwrap();
        let expected_design = interpreted_with(program, &[("w", w), ("pin_h", pin_h)]);
        let expected_part = expected_design
            .parts()
            .iter()
            .find(|p| p.name().as_str() == "holder")
            .unwrap();
        let rebuilt = built.part(&k("holder")).unwrap();
        assert_eq!(rebuilt.body_count(), expected_part.bodies().len());
        for (got_body, exp_body) in rebuilt.bodies().zip(expected_part.bodies()) {
            assert_eq!(got_body.name.as_str(), exp_body.name().as_str());
            assert_solid_matches(
                &got_body.solid,
                exp_body.solid().kernel(),
                &format!("holder/{} at ({w},{pin_h})", got_body.name),
            );
        }
        assert_eq!(built.model().open_requirements().count(), expected_open);
    }

    // `lower_part` on a multi-body part scopes strictly to its bodies
    let scoped = lower_part(
        &Source::new("holder.fcad", program),
        k("holder"),
        k("holder"),
    )
    .unwrap()
    .into_complete()
    .unwrap();
    assert_eq!(scoped.parts().len(), 1);
    assert_eq!(scoped.parts()[0].name, k("holder"));
    assert_eq!(scoped.parts()[0].body_count(), 2);

    // If any body fails to lower, the entire multi-body part is omitted (never partially kept)
    let partial_program = r#"//! One unsupported body
fn build() -> Result<Design> {
    let a = rectangle(width: 10mm, height: 10mm)?.extrude(4mm)?
    let b = sphere(radius: 3mm, center: (20mm, 0mm, 0mm))?.resized(x: 4mm)?
    let pair = part_of_bodies("pair", [body("box", a)?, body("ball", b)?])?
    let plain = part("plain", a)?
    design(parts: [pair, plain])
}"#;
    let partial = capture(partial_program).into_complete().unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .any(|t| t.what == IntentKind::Features && t.why.contains("pair"))
    );
    let kept = partial.into_partial_model();
    assert_eq!(kept.parts().len(), 1);
    assert_eq!(kept.parts()[0].name, k("plain"));

    // Duplicate body names in `part_of_bodies` are rejected
    let duplicate_bodies = r#"//! Duplicate bodies
fn build() -> Result<Design> {
    let a = rectangle(width: 10mm, height: 10mm)?.extrude(4mm)?
    let pair = part_of_bodies("pair", [body("same", a)?, body("same", a)?])?
    design(parts: [pair])
}"#;
    let dup_err = lower(&Source::new("dup.fcad", duplicate_bodies), k("dup")).unwrap_err();
    assert!(
        matches!(
            dup_err,
            Error::Model(ModelError::Empty, ref notes)
                if notes.iter().any(|t| t.why.contains("collides"))
        ),
        "{dup_err:?}"
    );
}

#[test]
fn datum_plane_extrusions_match_interpreter_across_planes_and_edits() {
    let program = r#"//! Non-XY datum planes
/// Sketch width
input w: Length = 20mm in 10mm..=40mm
/// Extrusion height
input h: Length = 8mm in 4mm..=20mm
/// Plane offset
input off: Length = 6mm in 0mm..=15mm
fn build() -> Result<Design> {
    let p_front = rectangle(width: w, height: 10mm)?.extrude(h, on: FRONT)?
    let p_side = rectangle(width: w, height: 10mm)?.extrude(h, on: SIDE)?
    let p_front_off = rectangle(width: w, height: 10mm)?.extrude(h, on: FRONT.moved((0mm, -off, 0mm))?)?
    let p_side_off = rectangle(width: w, height: 10mm)?.extrude(h, on: SIDE.moved((off, 0mm, 0mm))?)?
    let p_pos_y = rectangle(width: w, height: 10mm)?.extrude(h, on: plane(at: (0mm, off, 0mm), facing: Y)?)?
    let p_neg_x = rectangle(width: w, height: 10mm)?.extrude(h, on: plane(at: (-off, 0mm, 0mm), facing: -X)?)?
    let p_neg_z = rectangle(width: w, height: 10mm)?.extrude(h, on: plane(at: (0mm, 0mm, -off), facing: -Z)?)?
    let tilt = direction((1mm, 0mm, 1mm))?
    let p_tilted = rectangle(width: w, height: 10mm)?.extrude(h, on: plane(at: (off, 2mm, 3mm), facing: tilt)?)?
    let p_with_x = rectangle(width: w, height: 10mm)?.extrude(
        h,
        on: plane(at: (0mm, off, 0mm), facing: Y)?.with_x(direction((1mm, 0mm, 0mm))?)?
    )?
    design(parts: [
        part("front", p_front)?,
        part("side", p_side)?,
        part("front-off", p_front_off)?,
        part("side-off", p_side_off)?,
        part("pos-y", p_pos_y)?,
        part("neg-x", p_neg_x)?,
        part("neg-z", p_neg_z)?,
        part("tilted", p_tilted)?,
        part("with-x", p_with_x)?
    ])
}"#;
    let m = model(program);
    assert!(m.transfers().is_empty(), "{:?}", m.transfers());
    // Verify canonical fast path is used for FRONT/SIDE and Facing is preserved for +Y/-X/-Z/tilted
    assert!(matches!(
        m.part(&k("front"))
            .unwrap()
            .single_body()
            .unwrap()
            .first
            .work,
        FirstWork::Pad {
            on: PlannedPlane::Canonical {
                plane: PlaneName::Xz,
                offset: None
            },
            ..
        }
    ));
    assert!(matches!(
        m.part(&k("side"))
            .unwrap()
            .single_body()
            .unwrap()
            .first
            .work,
        FirstWork::Pad {
            on: PlannedPlane::Canonical {
                plane: PlaneName::Yz,
                offset: None
            },
            ..
        }
    ));
    assert!(matches!(
        m.part(&k("front_off"))
            .unwrap()
            .single_body()
            .unwrap()
            .first
            .work,
        FirstWork::Pad {
            on: PlannedPlane::Canonical {
                plane: PlaneName::Xz,
                offset: Some(_)
            },
            ..
        }
    ));
    for non_canonical in ["pos_y", "neg_x", "neg_z", "tilted", "with_x"] {
        assert!(
            matches!(
                m.part(&k(non_canonical))
                    .unwrap()
                    .single_body()
                    .unwrap()
                    .first
                    .work,
                FirstWork::Pad {
                    on: PlannedPlane::Facing(_),
                    ..
                }
            ),
            "{non_canonical} should preserve PlannedPlane::Facing"
        );
    }

    for (w, h, off) in [(20., 8., 6.), (32., 14., 11.)] {
        let edited = m
            .with_parameter(&k("w"), Formula::mm(w))
            .and_then(|own| own.with_parameter(&k("h"), Formula::mm(h)))
            .and_then(|own| own.with_parameter(&k("off"), Formula::mm(off)))
            .unwrap();
        let built = edited.rebuild().unwrap();
        let expected_design = interpreted_with(program, &[("w", w), ("h", h), ("off", off)]);
        for exp_part in expected_design.parts() {
            let name = exp_part.name().as_str();
            let part_key = k(&name.replace('-', "_"));
            let got = &built.part(&part_key).unwrap().single_body().unwrap().solid;
            let bodies = exp_part.bodies();
            let exp = bodies[0].solid().kernel();
            assert_solid_matches(got, exp, &format!("{name} at ({w},{h},{off})"));
        }
    }

    // Negative control: a -Z drill whose Z equals a FRONT pad's height must not bind to stale XY `top`
    let non_xy_drill = r#"//! Drill after FRONT pad
fn build() -> Result<Design> {
    let wall = rectangle(width: 20mm, height: 12mm)?.extrude(6mm, on: FRONT)?
    let drilled = wall.drill(at: (0mm, -3mm, 6mm), way: -Z, radius: 2mm, depth: 3mm)?
    let plain = rectangle(width: 10mm, height: 10mm)?.extrude(4mm)?
    design(parts: [part("wall", drilled)?, part("plain", plain)?])
}"#;
    let plan = model(non_xy_drill);
    let wall = plan.part(&k("wall")).unwrap().single_body().unwrap();
    assert!(matches!(
        wall.then[0].work,
        Work::Pocket {
            on: Support::Plane(PlannedPlane::Facing(_)),
            ..
        }
    ));
    let built = plan.rebuild().unwrap();
    let expected = interpreted_with(non_xy_drill, &[]);
    for part in expected.parts() {
        assert!(
            built
                .part(&k(part.name().as_str()))
                .unwrap()
                .matches_solid(part.bodies()[0].solid().kernel())
        );
    }
}
