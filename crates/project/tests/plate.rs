//! The same authored plate through the SDK, construction model, archive and FreeCAD writer

use std::io::{Cursor, Read};

use feruscad::{
    AssemblyOrder, Clearance, Design, Drill, Exceptions, InsertStep, Part, PartFit, Point3,
    Printer, Requirement, RestOptions, Solid, Subject, degrees, mm,
};
use feruscad_files::parametric::{
    CardinalAxis, Check, Depth, EdgeName, FirstFeature, FirstWork, Formula, HistoryMode,
    IntentKind, ItemId, Key, ModelParts, Origin, Outcome, OutputError, OutputFormat, Parameters,
    ParametricModel, PlannedBody, PlannedDirection, PlannedDrillHead, PlannedFeature,
    PlannedInsertStep, PlannedLoop, PlannedOutput, PlannedPart, PlannedPlane, PlannedPoint,
    PlannedRequirement, PlannedRule, PlannedSketch, Purpose, Rebuilt, Status, StepOrigin, Support,
    Transfer, Work,
};
use feruscad_files::{FcstdCache, read_fcstd};
use feruscad_kernel::{FaceName, v2, v3};
use feruscad_lang::{
    Job, capture,
    parametric::{Error, lower, lower_part},
    source::Source,
};
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, Verdict, open_project_bytes, save_project_bytes,
};
use zip::ZipArchive;

const PLATE: &str = include_str!("fixtures/plate.fcad");

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn model() -> ParametricModel {
    let source = Source::new("plate.fcad", PLATE);
    let captured = lower(&source, key("plate")).unwrap_or_else(|error| match error {
        Error::Language(errors) => panic!(
            "{}",
            errors
                .iter()
                .map(|d| d.render(&source))
                .collect::<Vec<_>>()
                .join("\n")
        ),
        other => panic!("{other:?}"),
    });
    captured
        .into_complete()
        .unwrap()
        .with_output(PlannedOutput {
            name: key("cad"),
            format: OutputFormat::FreeCad,
        })
        .unwrap()
}

fn sdk_volume(width: u32, thick: u32) -> f64 {
    let text = PLATE
        .replace("= 60mm", &format!("= {width}mm"))
        .replace("= 10mm", &format!("= {thick}mm"));
    let source = Source::new("plate.fcad", &text);
    let result = capture::run(&Job {
        source: &source,
        sizes: &[],
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap();
    let design = result
        .design
        .unwrap_or_else(|| panic!("{:?}", result.checked.problems));
    let doc = design.document();
    assert_eq!(doc.geometry().len(), 1);
    assert_eq!(doc.construction().len(), 1);
    assert_eq!(
        doc.geometry()[0].definition,
        doc.construction()[0].definition
    );
    design.parts()[0].volume().in_mm3()
}

fn geometry(built: &Rebuilt, width: u32, thick: u32) {
    let part = built.part(&key("plate")).unwrap().single_body().unwrap();
    let (w, t) = (f64::from(width), f64::from(thick));
    let s = &part.solid;
    let x = w / 2.;
    assert_eq!(s.bounds().size(), v3(w, 40., t));
    assert_eq!(part.sketches[1].places[0].1, v2(x, 20.));
    assert_eq!(part.sketches[2].places[0].1, v2(12., 20.));
    for z in [0.01, t / 2., t - 0.01] {
        assert!(!s.contains(v3(x, 20., z)));
        assert!(s.contains(v3(x + 3.01, 20., z)));
    }
    assert!(s.contains(v3(12., 20., t - 4.001)));
    assert!(!s.contains(v3(12., 20., t - 3.999)));
    let reference = sdk_volume(width, thick);
    assert!(
        (s.volume() - reference).abs() < 1e-8,
        "{} vs {reference}",
        s.volume()
    );
}

fn edit(project: Project, name: &str, mm: f64) -> Project {
    let changed = project
        .model()
        .with_parameter(&key(name), Formula::mm(mm))
        .unwrap();
    assert!(changed.requirements().all(|(_, s)| s.is_open()));
    let edited = project.with_model(changed, Default::default()).unwrap();
    assert_ne!(edited.verifications().len(), 0);
    assert!(edited.verifications().all(|(_, s)| !s.is_current()));
    edited
}

fn reopen(project: &Project) -> Project {
    let saved = save_project_bytes(project).unwrap();
    let back = open_project_bytes(&saved.bytes).unwrap();
    assert_eq!(project.model_digest(), back.project.model_digest());
    assert_eq!(
        saved.bytes,
        save_project_bytes(&back.project).unwrap().bytes
    );
    back.project
}

fn xml(bytes: &[u8]) -> String {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn authored_edits_rebuild_reopen_and_export() {
    let first = model().rebuild().unwrap();
    geometry(&first, 60, 10);
    assert_eq!(first.model().open_requirements().count(), 0);
    let entry: FileName = "plate.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(entry.clone(), [(entry, PLATE.as_bytes().to_vec())]).unwrap(),
        model: first.model().clone(),
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let wider = edit(project, "width", 72.).rechecked().unwrap();
    geometry(&wider.model().rebuild().unwrap(), 72, 10);
    let saved = reopen(&wider);
    let thicker = edit(saved, "thick", 14.).rechecked().unwrap();
    let built = thicker.model().rebuild().unwrap();
    geometry(&built, 72, 14);
    let written = built
        .write_with_history(&key("cad"), HistoryMode::Strict)
        .unwrap();
    let text = xml(&written.bytes);
    for token in [
        "App::VarSet",
        "path=\".p_half\" expression=\"(.p_width / 2)\"",
        "Parameters.p_half",
        "Parameters.p_thick",
        "path=\".p_rounding\" expression=\".p_corner\"",
        "path=\".Radius\" expression=\"(Parameters.p_rounding) * 1 mm\"",
        "PartDesign::Pad",
        "PartDesign::Fillet",
        "path=\".Radius\"",
        "path=\".Constraints[",
        "path=\".Placement.Base.z\"",
    ] {
        assert!(text.contains(token), "{token}");
    }
    assert_eq!(text.matches("type=\"PartDesign::Pocket\"").count(), 2);
    let archive = ZipArchive::new(Cursor::new(&written.bytes)).unwrap();
    let mut shapes: Vec<_> = archive
        .file_names()
        .map(Result::unwrap)
        .filter(|name| name.ends_with(".brp"))
        .collect();
    shapes.sort_unstable();
    assert_eq!(
        shapes,
        [
            "Sketch.Shape.brp",
            "Sketch001.Shape.brp",
            "Sketch002.Shape.brp"
        ]
    );
    for (kind, count) in [(IntentKind::Sketches, 3), (IntentKind::Features, 4)] {
        assert_eq!(
            written
                .transfers
                .iter()
                .filter(|t| t.what == kind && t.outcome == Outcome::Translated)
                .count(),
            count
        );
    }
    assert!(
        written
            .transfers
            .iter()
            .any(|t| t.what == IntentKind::Requirements && t.outcome == Outcome::Unsupported)
    );
    let through = text
        .split_once("<Object name=\"Pocket\"")
        .unwrap()
        .1
        .split_once("</Object>")
        .unwrap()
        .0;
    let blind = text
        .split_once("<Object name=\"Pocket001\"")
        .unwrap()
        .1
        .split_once("</Object>")
        .unwrap()
        .0;
    assert!(through.contains("<Integer value=\"1\"/>"));
    assert!(blind.contains("<Integer value=\"0\"/>"));
    assert!(blind.contains("<Float value=\"4\"/>"));
    let edited = edit(thicker, "corner", 4.);
    let failed = reopen(&edited).rechecked().unwrap();
    let after = failed.model().rebuild().unwrap();
    assert!(after.parts()[0].volume() < built.parts()[0].volume());
    assert_eq!(
        after
            .model()
            .open_requirements()
            .filter(|(_, s)| matches!(s, Status::Failed { .. }))
            .count(),
        1
    );
    assert!(
        failed
            .verifications()
            .any(|(v, s)| s.is_current() && matches!(v.verdict(), Verdict::Fails { .. }))
    );
}

#[test]
fn unsupported_edge_refuses_strict_and_checks_the_fixed_solid() {
    let base = FaceName::feature("stock");
    let feature = PlannedFeature {
        name: key("bevel"),
        origin: StepOrigin::Authored,
        work: Work::Chamfer {
            edges: vec![EdgeName([base.side(0, 4), base.side(3, 4)])],
            size: Formula::mm(1.),
        },
    };
    let made = model()
        .with_feature(&key("plate"), feature)
        .unwrap()
        .rebuild()
        .unwrap();
    let strict = made.write_with_history(&key("cad"), HistoryMode::Strict);
    assert!(
        matches!(strict,Err(OutputError::History(ref why)) if why.contains("bevel")),
        "{strict:?}"
    );
    let file = made.write(&key("cad")).unwrap();
    assert!(
        file.transfers
            .iter()
            .any(|t| t.outcome == Outcome::Fixed && t.why.contains("broken dependency"))
    );
    let back = read_fcstd(&file.bytes).unwrap();
    let solids: Vec<_> = back
        .objects
        .iter()
        .flat_map(|o| match &o.cache {
            FcstdCache::Solids(s) => s.as_slice(),
            _ => &[],
        })
        .collect();
    assert_eq!(solids.len(), 1);
    assert!((solids[0].volume() - made.parts()[0].volume()).abs() < 1e-5);

    // a plane needs no references to edges of the fixed prefix
    let center = key("center");
    let profile = PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(48., 20.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: Formula::parameter(key("width")) - Formula::mm(12.),
            y: Formula::mm(20.),
        }],
        PlannedLoop::Circle {
            center,
            radius: Formula::mm(2.),
        },
        vec![],
    )
    .unwrap();
    let later = |on| PlannedFeature {
        name: key("later"),
        origin: StepOrigin::Inferred,
        work: Work::Pocket {
            on,
            sketch: profile.clone(),
            depth: Depth::Through,
        },
    };
    let next = made
        .model()
        .with_feature(
            &key("plate"),
            later(Support::Plane(PlannedPlane::xy_offset(Formula::parameter(
                key("thick"),
            )))),
        )
        .unwrap()
        .rebuild()
        .unwrap();
    let partial = next.write(&key("cad")).unwrap();
    let text = xml(&partial.bytes);
    assert!(text.contains("PartDesign::Feature"));
    assert_eq!(text.matches("type=\"PartDesign::Pocket\"").count(), 1);
    assert!(
        partial
            .transfers
            .iter()
            .any(|t| t.origin == Origin::Inferred
                && t.outcome == Outcome::Translated
                && t.why.contains("inferred"))
    );
    assert!(
        partial
            .transfers
            .iter()
            .any(|t| t.what == IntentKind::Geometry && t.why.contains("intermediate"))
    );
    let dependent = made
        .model()
        .with_feature(&key("plate"), later(Support::Face(base.end())))
        .unwrap()
        .rebuild()
        .unwrap();
    let final_only = dependent.write(&key("cad")).unwrap();
    assert!(!xml(&final_only.bytes).contains("PartDesign::Pocket"));
    assert!(
        final_only
            .transfers
            .iter()
            .any(|t| t.why.contains("broken dependency: sketch support"))
    );
}

#[test]
fn compound_tool_round_trips_with_independent_stages() {
    let text = include_str!("../../lang/tests/parametric/compound.fcad");
    let source = Source::new("tool.fcad", text);
    let model = lower(&source, key("hollow"))
        .unwrap()
        .into_complete()
        .unwrap();
    let blank = model
        .feature_id(&key("pin"), &key("pin"), &key("blank"))
        .unwrap();
    let model = model
        .with_note(Transfer {
            of: ItemId::Feature(blank),
            what: IntentKind::Features,
            origin: Origin::Inferred,
            outcome: Outcome::Translated,
            why: "tool stock".into(),
        })
        .unwrap();
    let entry: FileName = "tool.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(entry.clone(), [(entry, text.as_bytes().to_vec())]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let saved = reopen(&project);
    let blank = saved
        .model()
        .feature_id(&key("pin"), &key("pin"), &key("blank"))
        .unwrap();
    assert!(
        saved
            .model()
            .transfers()
            .iter()
            .any(|note| note.of == ItemId::Feature(blank) && note.why == "tool stock")
    );
    let wider = saved
        .model()
        .with_parameter(&key("width"), Formula::mm(16.))
        .unwrap()
        .rebuild()
        .unwrap();
    let pin = wider.part(&key("pin")).unwrap().single_body().unwrap();
    assert_eq!(pin.stage_count(), 2);
    assert_eq!(pin.tool(&key("step_1")).unwrap().stage_count(), 2);
    assert!((pin.solid.volume() - 832.).abs() < 1e-5);
}

#[test]
fn project_keeps_live_profiles_motion_and_print_orientation() {
    let text = r#"//! Moving base
/// Depth below sketch
input drop: Length = 4mm in 2mm..=8mm
/// Rotation
input spin: Angle = 20deg in 0deg..=90deg
fn build() -> Result<Design> {
    let w = 20mm + sqrt(drop * drop)
    let r = min(2mm, max(1mm, drop / 3))
    let outline = rounded_rectangle(width: w, height: 16mm, radius: r, at: polar(radius: 1mm, angle: spin))?
    let pin = cylinder_along(radius: 1mm, from: (0mm,0mm,-1mm), to: (1mm,0mm,drop))?
    let body = outline.extrude(-drop)?.join(pin)?
    let by = turn(spin, around: Z).then((drop * cos(spin), drop * sin(spin), drop * tan(spin)))
    design(parts: [part("base", body.moved(by)?, print: turn(sqrt(spin * spin), around: X))?])
}"#;
    let model = lower(&Source::new("moving.fcad", text), key("moving"))
        .unwrap()
        .into_complete()
        .unwrap();
    let entry: FileName = "moving.fcad".parse().unwrap();
    let saved = Project::new(ProjectParts {
        sources: Sources::new(entry.clone(), [(entry, text.as_bytes().to_vec())]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let back = reopen(&saved);
    let original = saved.model().rebuild().unwrap();
    let edited = back
        .model()
        .with_parameter_renamed(&key("spin"), &key("angle"))
        .unwrap()
        .with_parameter(&key("angle"), Formula::degrees(45.))
        .unwrap()
        .with_parameter(&key("drop"), Formula::mm(6.))
        .unwrap()
        .rebuild()
        .unwrap();
    let part = &edited.parts()[0];
    let direction = part.print.unwrap().point(v3(0., 1., 0.));
    assert!((direction.z - 0.5_f64.sqrt()).abs() < 1e-12);
    let solid = &part.single_body().unwrap().solid;
    assert!(solid.volume() > original.parts()[0].single_body().unwrap().solid.volume());
    assert!(solid.bounds().low.z.abs() < 1e-8);
}

#[test]
fn project_preserves_drill_entry_and_primitive_height_limits() {
    let text = r#"//! Signed drill stock and a cylindrical tool
/// Pad height
input h: Length = 5mm in -5mm..=10mm
/// Tool height
input travel: Length = 9mm in -10mm..=12mm
fn build() -> Result<Design> {
    let stock = rectangle(width: 10mm, height: 8mm)?.extrude(h)?
    let slot = cylinder(radius: 1mm, height: travel, at: (3mm,0mm,-4mm))?
    let body = stock.cut(slot)?.drill(at: (0mm,0mm,h), way: -Z, radius: 1mm)?
    design(parts: [part("pin", body)?])
}"#;
    let model = lower(&Source::new("holes.fcad", text), key("holes"))
        .unwrap()
        .into_complete()
        .unwrap();
    let entry: FileName = "holes.fcad".parse().unwrap();
    let back = reopen(
        &Project::new(ProjectParts {
            sources: Sources::new(entry.clone(), [(entry, text.as_bytes().to_vec())]).unwrap(),
            model,
            imports: Default::default(),
            metadata: Default::default(),
        })
        .unwrap(),
    );
    let model = back
        .model()
        .with_parameter_renamed(&key("travel"), &key("length"))
        .unwrap();
    let built = model
        .with_parameter(&key("h"), Formula::mm(-4.))
        .unwrap()
        .rebuild()
        .unwrap();
    let solid = &built.parts()[0].single_body().unwrap().solid;
    assert!(solid.contains(v3(-2., 0., -2.)));
    assert!(!solid.contains(v3(0., 0., -2.)));
    assert!(!solid.contains(v3(3., 0., -2.)));
    for length in [0., -4.] {
        let why = model
            .with_parameter(&key("length"), Formula::mm(length))
            .unwrap_err();
        assert!(why.to_string().contains("length must be a positive length"));
    }
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn long(size: f64) -> Formula {
    Formula::mm(size)
}

const DOWN: PlannedDirection = PlannedDirection::Cardinal(CardinalAxis::NegZ);

fn around(x: Formula, y: Formula, outline: impl FnOnce(Key) -> PlannedLoop) -> PlannedSketch {
    let center = key("m");
    let point = PlannedPoint {
        name: center.clone(),
        near: v2(0., 0.),
    };
    let rule = PlannedRule::Coordinates {
        point: center.clone(),
        x,
        y,
    };
    PlannedSketch::new(vec![point], vec![rule], outline(center), Vec::new()).unwrap()
}

fn square(width: Formula) -> PlannedSketch {
    around(long(0.), long(0.), |center| PlannedLoop::RoundedRectangle {
        center,
        width: width.clone(),
        height: width,
        radius: long(0.),
    })
}

fn slab(name: &str, width: Formula, z: Formula, height: Formula) -> PlannedBody {
    PlannedBody {
        name: key(name),
        first: FirstFeature {
            name: key(name),
            work: FirstWork::Pad {
                on: PlannedPlane::xy_offset(z),
                sketch: square(width),
                height,
                origin: StepOrigin::Authored,
            },
        },
        then: Vec::new(),
    }
}

fn pocket(name: &str, on: &str, sketch: PlannedSketch, depth: Depth) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        origin: StepOrigin::Authored,
        work: Work::Pocket {
            on: Support::Face(FaceName::feature(on).end()),
            sketch,
            depth,
        },
    }
}

fn saved(
    sizes: Vec<(&str, Formula)>,
    bodies: Vec<PlannedBody>,
    checks: Vec<(&str, Check)>,
) -> Project {
    let sizes = sizes.into_iter().map(|(name, size)| (key(name), size));
    let alone = |body: PlannedBody| PlannedPart::from_body(body.name.clone(), body);
    let needs = |(name, check)| PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: "The parts have to fit".into(),
        check,
    };
    let model = ParametricModel::new(
        key("box"),
        ModelParts {
            parameters: Parameters::new(sizes.collect()).unwrap(),
            parts: bodies.into_iter().map(alone).collect(),
            requirements: checks.into_iter().map(needs).collect(),
            ..ModelParts::default()
        },
    )
    .unwrap();
    let entry: FileName = "plate.fcad".parse().unwrap();
    Project::new(ProjectParts {
        sources: Sources::new(entry.clone(), [(entry, PLATE.as_bytes().to_vec())]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap()
}

fn model_text(project: &Project) -> String {
    let bytes = save_project_bytes(project).unwrap().bytes;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    let mut member = archive.by_name("model.json").unwrap();
    member.read_to_string(&mut text).unwrap();
    text.split_whitespace().collect()
}

/// An open box, a block in its room and a lid on top
fn enclosure() -> Project {
    let mut base = slab("base", long(40.), long(0.), long(20.));
    let depth = Depth::Blind(long(18.));
    base.then
        .push(pocket("room", "base", square(long(36.)), depth));
    let step = |part: &str, approach| PlannedInsertStep {
        part: key(part),
        approach,
        distance: of("travel"),
    };
    let straight = PlannedDirection::Vector([long(0.), long(0.), long(-2.)]);
    let clear = |between: [&str; 2], gap, pulled| Check::Clearance {
        between: between.map(key),
        gap,
        within: long(0.05),
        pulled,
    };
    let rests = |upper, lower| Check::RestsOn {
        upper: key(upper),
        lower: key(lower),
        down: DOWN,
        within: long(0.05),
    };
    let order = |steps: [&str; 2]| Check::AssemblyOrder {
        base: vec![key("base")],
        steps: vec![step(steps[0], DOWN), step(steps[1], straight.clone())],
    };
    saved(
        vec![
            ("play", long(0.3)),
            ("lift", long(0.)),
            ("travel", long(40.)),
        ],
        vec![
            base,
            slab("inner", long(36.) - of("play") * 2., long(2.), long(10.)),
            slab("lid", long(40.), long(20.) + of("lift"), long(3.)),
        ],
        vec![
            (
                "walls",
                clear(
                    ["base", "inner"],
                    long(0.3),
                    Some([long(0.), long(0.), long(1.)]),
                ),
            ),
            ("above", clear(["inner", "lid"], long(8.), None)),
            ("lid_rests", rests("lid", "base")),
            ("inner_rests", rests("inner", "base")),
            ("inner_hangs", rests("inner", "lid")),
            ("inner_first", order(["inner", "lid"])),
            ("lid_first", order(["lid", "inner"])),
        ],
    )
}

/// The same parts and questions through the SDK, in the order of the requirements
fn sdk_verdicts(play: f64, lift: f64, travel: f64) -> [bool; 7] {
    let at = |x, y, z| Point3::new(mm(x), mm(y), mm(z));
    let slab = |width: f64, z: f64, height: f64| {
        let middle = at(0., 0., z + height / 2.);
        Solid::block(mm(width), mm(width), mm(height), middle).unwrap()
    };
    let part = |name, solid: &Solid| Part::new(name, solid).unwrap();
    let room = slab(36., 2., 19.);
    let base = part("base", &slab(40., 0., 20.).cut(&room).unwrap());
    let inner = part("inner", &slab(36. - play * 2., 2., 10.));
    let lid = part("lid", &slab(40., 20. + lift, 3.));
    let down = -feruscad::Direction::Z;
    let gap = |size| Clearance::new(mm(size)).unwrap();
    let options = RestOptions {
        down,
        within: mm(0.05),
    };
    let rests = |a, b| PartFit::rests_on_with(a, b, options).unwrap();
    let order = |steps: [&Part; 2]| {
        let steps = steps.map(|own| InsertStep::new(own, down, mm(travel)).unwrap());
        Requirement::from(AssemblyOrder::new(&[&base], steps.into()).unwrap())
    };
    let walls = PartFit::clearance(&base, &inner, gap(0.3)).unwrap();
    let fits = vec![
        walls
            .pulled(at(0., 0., 1.))
            .unwrap()
            .within(gap(0.05))
            .unwrap(),
        PartFit::clearance(&inner, &lid, gap(8.))
            .unwrap()
            .within(gap(0.05))
            .unwrap(),
        rests(&lid, &base),
        rests(&inner, &base),
        rests(&inner, &lid),
    ];
    let orders = vec![order([&inner, &lid]), order([&lid, &inner])];
    let parts = vec![base.clone(), inner.clone(), lid.clone()];
    let design = Design::new(&Printer::unmeasured(), parts, fits, orders).unwrap();
    let report = match design.verify(&Exceptions::none()) {
        Ok(verified) => verified.report().clone(),
        Err(refused) => refused.report,
    };
    let sunk = |names: [&str; 2]| {
        report.answers.iter().any(|own| {
            own.subject == Subject::Overlap
                && own.verdict.is_open()
                && names
                    .iter()
                    .all(|name| own.parts.iter().any(|part| part.to_string() == *name))
        })
    };
    let holds = |id: &str| {
        let found = report.answers.iter().find(|own| own.id() == id);
        let ids = || {
            report
                .answers
                .iter()
                .map(|own| own.id())
                .collect::<Vec<_>>()
        };
        found
            .unwrap_or_else(|| panic!("{id}: {:?}", ids()))
            .verdict
            .is_holds()
    };
    [
        holds("clearance:base+inner/0,0,1"),
        holds("clearance:inner+lid"),
        holds("rests-on:lid+base") && !sunk(["lid", "base"]),
        holds("rests-on:inner+base") && !sunk(["inner", "base"]),
        holds("rests-on:inner+lid") && !sunk(["inner", "lid"]),
        holds("assembly-order:base+inner+lid"),
        holds("assembly-order:base+lid+inner"),
    ]
}

#[test]
fn saved_fits_and_orders_keep_the_verdicts_of_the_sdk() {
    let project = enclosure();
    let text = model_text(&project);
    let zero = r#"[{"value":{"amount":0.0,"length":1}}]"#;
    let one = r#"[{"value":{"amount":1.0,"length":1}}]"#;
    for wanted in [
        format!(r#""pulled":[{zero},{zero},{one}]"#),
        r#""rests_on":{"upper":"lid","lower":"base","down":{"cardinal":"neg_z"},"within":"#.into(),
        r#""assembly_order":{"base":["base"],"steps":[{"part":"inner","approach":{"cardinal":"neg_z"},"distance":[{"parameter":"travel"}]},"#.into(),
    ] {
        assert!(text.contains(&wanted), "{wanted}\n{text}");
    }
    let back = reopen(&project);
    let checks = |own: &Project| -> Vec<_> {
        own.model()
            .requirements()
            .map(|(own, _)| own.clone())
            .collect()
    };
    assert_eq!(checks(&back), checks(&project));

    let cases = [
        ([0.3, 0., 40.], [true, true, true, true, false, true, false]),
        (
            [0.33, 0.04, 40.],
            [true, true, true, true, false, true, false],
        ),
        (
            [0.5, 0.2, 40.],
            [false, false, false, true, false, true, false],
        ),
        (
            [0., 0., 40.],
            [false, true, true, false, false, true, false],
        ),
        (
            [-0.5, -1., 40.],
            [false, false, false, false, false, false, false],
        ),
        ([0.3, 0., 5.], [true, true, true, true, false, true, true]),
    ];
    for ([play, lift, travel], wanted) in cases {
        let verdicts = |own: &Project| -> Vec<bool> {
            let sizes = [("play", play), ("lift", lift), ("travel", travel)];
            let model = sizes
                .iter()
                .fold(own.model().clone(), |model, (name, size)| {
                    model.with_parameter(&key(name), long(*size)).unwrap()
                });
            let built = model.rebuild().unwrap();
            let statuses = built
                .model()
                .requirements()
                .map(|(own, status)| match status {
                    Status::Measured => true,
                    Status::Failed { .. } => false,
                    other => panic!("{}: {other:?}", own.name),
                });
            statuses.collect()
        };
        assert_eq!(verdicts(&back), wanted, "{play} {lift} {travel}");
        assert_eq!(verdicts(&project), wanted, "{play} {lift} {travel}");
        assert_eq!(
            sdk_verdicts(play, lift, travel),
            wanted,
            "{play} {lift} {travel}"
        );
    }
}

#[test]
fn a_saved_drill_head_cuts_the_same_hole_as_the_sdk() {
    let counterbore = || PlannedDrillHead::Counterbore {
        radius: of("head"),
        depth: of("seat"),
    };
    let countersink = || PlannedDrillHead::Countersink {
        radius: of("head"),
        angle: of("angle"),
    };
    for (depth, head, wanted) in [
        (
            None,
            counterbore(),
            r#""depth":{"headed_drill":{"depth":null,"head":{"counterbore":{"radius":[{"parameter":"head"}],"depth":[{"parameter":"seat"}]}}}}"#,
        ),
        (
            Some(of("deep")),
            counterbore(),
            r#""depth":{"headed_drill":{"depth":[{"parameter":"deep"}],"head":{"counterbore":"#,
        ),
        (
            None,
            countersink(),
            r#""depth":{"headed_drill":{"depth":null,"head":{"countersink":{"radius":[{"parameter":"head"}],"angle":[{"parameter":"angle"}]}}}}"#,
        ),
        (
            Some(of("deep")),
            countersink(),
            r#""depth":{"headed_drill":{"depth":[{"parameter":"deep"}],"head":{"countersink":"#,
        ),
        (
            Some(of("deep")),
            PlannedDrillHead::Plain,
            r#""depth":{"drill":[{"parameter":"deep"}]}"#,
        ),
    ] {
        let circle = around(long(2.), long(1.), |center| PlannedLoop::Circle {
            center,
            radius: of("bore"),
        });
        let mut plate = slab("plate", long(30.), long(0.), long(12.));
        let own = Depth::Drill {
            depth: depth.clone(),
            head: head.clone(),
        };
        plate.then.push(pocket("hole", "plate", circle, own));
        let sizes = vec![
            ("bore", long(3.)),
            ("deep", long(9.)),
            ("head", long(6.)),
            ("seat", long(4.)),
            ("angle", Formula::degrees(90.)),
        ];
        let project = saved(sizes, vec![plate], Vec::new());
        let text = model_text(&project);
        assert!(text.contains(wanted), "{wanted}\n{text}");
        let back = reopen(&project);
        assert_eq!(back.model().parts(), project.model().parts());
        for (bore, deep, wide, seat, angle) in [
            (3., 9., 6., 4., 90.),
            (2., 10., 5., 2.5, 82.),
            (4., 8., 7.5, 6., 120.),
        ] {
            let solid = |own: &Project| {
                let sizes = [
                    ("bore", bore),
                    ("deep", deep),
                    ("head", wide),
                    ("seat", seat),
                ];
                let model = sizes
                    .iter()
                    .fold(own.model().clone(), |model, (name, size)| {
                        model.with_parameter(&key(name), long(*size)).unwrap()
                    });
                let model = model
                    .with_parameter(&key("angle"), Formula::degrees(angle))
                    .unwrap();
                let built = model.rebuild().unwrap();
                built.parts()[0].single_body().unwrap().solid.clone()
            };
            let made = solid(&back);
            assert_eq!(made, solid(&project));
            let at = |z| Point3::new(mm(2.), mm(1.), mm(z));
            let way = -feruscad::Direction::Z;
            let hole = match &depth {
                None => Drill::through(at(12.), way, mm(bore)),
                Some(_) => Drill::blind(at(12.), way, mm(bore), mm(deep)),
            };
            let hole = match &head {
                PlannedDrillHead::Plain => hole,
                PlannedDrillHead::Counterbore { .. } => hole.counterbored(mm(wide), mm(seat)),
                PlannedDrillHead::Countersink { .. } => hole.countersunk(mm(wide), degrees(angle)),
            };
            let center = Point3::new(mm(0.), mm(0.), mm(6.));
            let stock = Solid::block(mm(30.), mm(30.), mm(12.), center).unwrap();
            let wanted = stock.drill(hole).unwrap();
            let wanted = wanted.kernel();
            assert!((made.volume() - wanted.volume()).abs() < 1e-8);
            assert_eq!(made.bounds(), wanted.bounds());
            for (x, z) in [
                (2., 11.),
                (2. + bore + 0.2, 11.8),
                (2. + wide - 0.1, 11.),
                (2., 0.5),
            ] {
                assert_eq!(
                    made.contains(v3(x, 1., z)),
                    wanted.contains(v3(x, 1., z)),
                    "{x} {z}"
                );
            }
        }
    }
}

#[test]
fn a_fixed_choice_round_trips() {
    let text = r#"//! Plate with two heights
/// Use the tall plate
input tall: Bool = false
fn build() -> Result<Design> {
    let outline = rectangle(width: 20mm, height: 9mm)?
    design(parts: [part("plate", if tall { outline.extrude(8mm)? } else { outline.extrude(3mm)? })?])
}"#;
    let model = lower_part(&Source::new("two.fcad", text), key("two"), key("plate"))
        .unwrap()
        .into_complete()
        .unwrap_err()
        .into_partial_model();
    let entry: FileName = "two.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(entry.clone(), [(entry, text.as_bytes().to_vec())]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let saved = reopen(&project);
    let transfers = saved.model().transfers();
    let [fixed] = transfers.as_slice() else {
        panic!("{transfers:?}")
    };
    assert_eq!(
        (fixed.what, fixed.outcome),
        (IntentKind::Choices, Outcome::Fixed)
    );
    assert!(fixed.is_fixed_choice());
    assert!(saved.model().with_choice(&key("tall"), "false").is_ok());
    assert!(saved.model().with_choice(&key("tall"), "true").is_err());
}

const PROCEDURE: &str = include_str!("../../lang/tests/ir_completeness/procedure.fcad");

fn procedure_design(text: &str) -> Design {
    let source = Source::new("order.fcad", text);
    let run = capture::run(&Job {
        source: &source,
        sizes: &[],
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap();
    run.design.unwrap_or_else(|| {
        panic!(
            "{}",
            run.checked
                .problems
                .iter()
                .map(|d| d.render(&source))
                .collect::<Vec<_>>()
                .join("\n")
        )
    })
}

fn procedure_model(text: &str) -> ParametricModel {
    let source = Source::new("order.fcad", text);
    lower(&source, key("order"))
        .unwrap()
        .into_complete()
        .unwrap()
}

fn procedure_project(model: ParametricModel, text: &str) -> Project {
    let entry: FileName = "order.fcad".parse().unwrap();
    reopen(
        &Project::new(ProjectParts {
            sources: Sources::new(entry.clone(), [(entry, text.as_bytes().to_vec())]).unwrap(),
            model,
            imports: Default::default(),
            metadata: Default::default(),
        })
        .unwrap(),
    )
}

fn procedure_result(model: &ParametricModel, expected: Option<&str>) {
    use feruscad_files::parametric::{AssemblyCheck, MotionCheck};
    let built = model.rebuild().unwrap();
    let mut count = 0;
    for (r, status) in built.model().requirements() {
        if matches!(&r.check, Check::Motion(m) if matches!(m.as_ref(), MotionCheck::Assembly(a) if matches!(a.as_ref(),AssemblyCheck::Procedure(_))))
        {
            count += 1;
            match expected {
                Some(why) => assert!(
                    matches!(status, Status::Failed { reason, .. } if reason.contains(why)),
                    "{status:?}"
                ),
                None => assert_eq!(status, &Status::Measured),
            }
        } else {
            assert_eq!(status, &Status::Measured);
        }
    }
    assert_eq!(count, 1);
}

fn procedure_answer(design: Design, expected: Option<&str>) {
    let report = match design.verify(&Exceptions::none()) {
        Ok(v) => v.report().clone(),
        Err(e) => e.report,
    };
    let answer = report
        .answers
        .iter()
        .find(|a| a.subject == Subject::AssemblyOrder)
        .unwrap();
    assert!(report.procedure_coverage.has_removal_order);
    assert!(
        report
            .procedure_coverage
            .short_stroke_steps
            .as_ref()
            .unwrap()
            .is_empty()
    );
    match expected {
        Some(why) => assert!(
            matches!(answer.verdict, feruscad::Verdict::Fails(_)) && answer.text.contains(why),
            "{answer:?}"
        ),
        None => assert!(answer.verdict.is_holds(), "{answer:?}"),
    }
}

#[test]
fn procedure_survives_edits_and_project_reopen() {
    procedure_answer(procedure_design(PROCEDURE), None);
    let project = procedure_project(procedure_model(PROCEDURE), PROCEDURE);
    let saved = model_text(&project);
    assert!(saved.contains("threaded_plastic"));
    assert!(!saved.contains("\"threaded\":"));
    procedure_result(project.model(), None);
    for (name, formula, text, why) in [
        (
            "driver",
            Formula::mm(12.),
            PROCEDURE.replace("= 4mm in", "= 12mm in"),
            "stop blocks the tool approach",
        ),
        (
            "swing",
            Formula::degrees(90.),
            PROCEDURE.replace("= -90deg", "= 90deg"),
            "post blocks the handle swing",
        ),
    ] {
        let edited = project
            .model()
            .rebuild()
            .unwrap()
            .model()
            .with_parameter_renamed(&key(name), &key("changed"))
            .unwrap()
            .with_parameter(&key("changed"), formula)
            .unwrap();
        assert!(
            edited
                .requirements()
                .any(|(r, s)| matches!(r.check, Check::Motion(_))
                    && r.check.parameters().contains(&key("changed"))
                    && matches!(
                        s,
                        Status::Invalidated {
                            held_before: true,
                            ..
                        }
                    ))
        );
        procedure_result(procedure_project(edited, &text).model(), Some(why));
        procedure_answer(procedure_design(&text), Some(why));
    }
}

fn compare_procedures(text: &str, expected: Option<&str>) {
    let design = procedure_design(text);
    // Capture the equivalent SDK calls at these literal dimensions. The
    // source inputs belong to the language capture below.
    let sdk = Design::new(
        design.printer(),
        design.parts().to_vec(),
        design.fits().to_vec(),
        design.requirements().to_vec(),
    )
    .unwrap()
    .to_parametric()
    .unwrap()
    .into_complete()
    .unwrap();
    procedure_answer(design, expected);
    for model in [sdk, procedure_model(text)] {
        procedure_result(procedure_project(model, text).model(), expected);
    }
}

#[test]
fn procedure_service_order_changes_access() {
    let wide = PROCEDURE
        .replace("= 4mm in", "= 12mm in")
        .replace("[block, tighten, slide]", "[tighten, block, slide]");
    let trapped = wide.replace("[pin, stop, bolt]", "[bolt, stop, pin]");
    for (text, expected) in [(&wide, None), (&trapped, Some("removal step 1"))] {
        compare_procedures(text, expected);
    }
}

#[test]
fn a_pressed_dowel_and_driven_screw_replay_through_removal() {
    let text = PROCEDURE
        .replace("let plate =", "let hole = cylinder(radius: 2mm, height: 14mm, at: (10mm, 0mm, -12mm))?\n    let dowel = part(\"dowel\", cylinder(radius: 2.2mm, height: 10mm, at: (10mm, 0mm, -10mm))?)?\n    let plate =")
        .replace("stock.cut(tapped)", "stock.cut(hole)?.cut(tapped)")
        .replace("steps: [block", "steps: [insert_step(dowel, -Z, 1mm)?, block")
        .replace("pin, stop, bolt]", "pin, stop, bolt, dowel]")
        .replace("bolt, pin]", "bolt, pin, dowel]")
        .replace("fits: [drive", "fits: [press(plate, dowel, overlap: 0.2mm)?, drive");
    compare_procedures(&text, None);
}
