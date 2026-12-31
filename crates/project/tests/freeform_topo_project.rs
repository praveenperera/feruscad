//! Free-form recipes, repairs and feature edits through a project file and back.
#[path = "../../files/tests/freeform_topo/mod.rs"]
mod freeform_topo;
#[path = "project/zipped.rs"]
mod zipped;
use feruscad::{Direction, Drill, Point3, Printer, Solid, mm, write_stl_text};
use feruscad_files::parametric::{
    Formula, Key, Origin, Outcome, ParametricModel, Rebuilt, Transfer,
};
use feruscad_lang::{
    BuildOutcome, FileName as ProgramFile, Job, capture,
    parametric::{Capture, lower_with_context},
    source::Source,
};
use feruscad_project::{
    FileName, NotPortable, Project, ProjectError, ProjectParts, Sources, open_project_bytes,
    save_project_bytes, with_portable_solids,
};
use freeform_topo::{cases, key, model, verify};
use serde_json::{Value, json};

fn made(model: ParametricModel) -> Result<Project, ProjectError> {
    let file: FileName = "model.fcad".parse().unwrap();
    Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
}
/// The imported plate has exact round walls, of which a project without a STEP file keeps facets
fn project() -> Project {
    let (plain, lost) = with_portable_solids(&model()).unwrap();
    assert_eq!(lost, [key("import")]);
    made(plain).unwrap()
}
fn same_geometry(a: &Rebuilt, b: &Rebuilt) {
    assert_eq!(a.parts().len(), b.parts().len());
    for (left, right) in a.parts().iter().zip(b.parts()) {
        let (a, b) = (left.single_body().unwrap(), right.single_body().unwrap());
        assert_eq!(a.solid.bounds(), b.solid.bounds(), "{}", left.name);
        assert!((a.solid.volume() - b.solid.volume()).abs() < 1e-8);
    }
}

#[test]
fn reopen_edit_and_rebuild_each_recipe() {
    let original = project();
    let bytes = save_project_bytes(&original).unwrap().bytes;
    let opened = open_project_bytes(&bytes).unwrap();
    assert!(opened.report.is_clean());
    let saved = opened.project;
    assert_eq!(saved.model().parts(), original.model().parts());
    assert_eq!(saved.model().transfers(), original.model().transfers());
    assert!(save_project_bytes(&saved).unwrap().bytes == bytes);

    let initial = saved.model().rebuild().unwrap();
    same_geometry(&initial, &original.model().rebuild().unwrap());
    let has_exact_walls = |name: &Key| *name != key("import");
    for (part, case) in initial.parts().iter().zip(cases()) {
        if has_exact_walls(&part.name) {
            verify(part, case.values[0]);
        }
    }
    let mut edited = saved.model().clone();
    let (changed, kept): (Vec<_>, Vec<_>) = cases()
        .into_iter()
        .enumerate()
        .partition(|(i, _)| i % 2 == 0);
    for (_, case) in &changed {
        let driver = (case.driver)(case.values[1]);
        edited = edited.with_parameter(&key(case.name), driver).unwrap();
    }
    let project = saved.with_model(edited, Default::default()).unwrap();
    let (checked, built, report) = project.rechecked_from(&initial).unwrap();
    let names: Vec<_> = changed.iter().map(|(_, case)| key(case.name)).collect();
    assert_eq!(report.rebuilt_parts, names);
    assert_eq!(report.reused_parts.len(), kept.len());
    for (i, case) in changed
        .iter()
        .filter(|(_, c)| has_exact_walls(&key(c.name)))
    {
        verify(&built.parts()[*i], case.values[1]);
    }
    let again = save_project_bytes(&checked).unwrap().bytes;
    let again = open_project_bytes(&again).unwrap().project;
    same_geometry(&built, &again.model().rebuild().unwrap());
}

const PROGRAM: &str = r#"//! Free-form parts and edits of a scan
/// Drives each part but the last one
input h: Length = 6mm in 4mm..=8mm
/// A part from another program
input scan: File = "scan.stl"
fn build() -> Result<Design> {
    let given = scan.read_stl(unit: .Millimeter)?.solid()?
    let holes = given.features(features().holes())?
    let bend = wire_tangent_arc((0mm, 0mm, 10mm), leave: Z, to: (h, 0mm, 10mm + h))?
    let joined = joined_wires([wire([(0mm, 0mm, 0mm), (0mm, 0mm, 10mm)])?, bend])?
    let bent = wire_bent([(0mm, 0mm, 0mm), (0mm, 0mm, 20mm), (25mm, 0mm, 20mm)], radius: h)?
    let drawn = path((0mm, 0mm))?.line((0mm, h))?.arc(through: (10mm - 10mm * cos(45deg), h + 10mm * sin(45deg)), to: (10mm, h + 10mm))?.on(FRONT)?
    let rod = circle(radius: 2mm)?
    let ball = implicit_sphere(radius: h)?.smooth_join(capsule(from: (0mm, 0mm, 0mm), to: (12mm, 0mm, 0mm), radius: 2mm)?, width: 2mm)?
    let still = rectangle(width: 8mm, height: 5mm)?.extrude_shaped(12mm, twist: 20deg)?
    design(parts: [
        part("scanned", given.resize_feature(holes[1], radius: h / 2)?)?,
        part("tangent", rod.swept_surface(joined, up: Y)?.filled()?)?,
        part("bent", rod.swept_surface(bent, up: Y)?.filled()?)?,
        part("drawn", rod.swept_surface(drawn, up: Y)?.filled()?)?,
        part("implicit", ball.to_solid(cell: 1mm)?)?,
        part("still", still)?,
    ])
}
"#;

fn scan() -> Vec<u8> {
    let at = |x, z| Point3::new(mm(x), mm(0.), mm(z));
    let block = Solid::block(mm(40.), mm(30.), mm(6.), at(0., 3.)).unwrap();
    let plate = [-10., 10.].into_iter().fold(block, |solid, x| {
        let hole = Drill::through(at(x, 0.), Direction::Z, mm(1.5));
        solid.drill(hole).unwrap()
    });
    write_stl_text(&[plate], "plate").unwrap().into_bytes()
}

/// Compares a model with what the program builds at the size
fn same_as_program(source: &Source, built: &Rebuilt, size: f64) {
    let read = |_: ProgramFile<'_>| Ok(scan());
    let mut run = capture::run(&Job {
        source,
        sizes: &[("h".into(), format!("{size}mm"))],
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &read,
    })
    .unwrap();
    let BuildOutcome::Design(design) = run.take_result() else {
        panic!("the program has to build at {size} mm");
    };
    assert_eq!(built.parts().len(), design.parts().len());
    for (own, part) in built.parts().iter().zip(design.parts()) {
        let own_solid = &own.single_body().unwrap().solid;
        let bodies = part.bodies();
        let fresh = bodies[0].solid().kernel();
        let (a, b) = (own_solid.bounds(), fresh.bounds());
        assert!(a.low.distance_to(b.low) < 1e-6, "{}", own.name);
        assert!(a.high.distance_to(b.high) < 1e-6, "{}", own.name);
        let off = (own_solid.volume() - fresh.volume()).abs();
        assert!(off < 1e-6 * fresh.volume(), "{}: {off} mm³", own.name);
    }
}

#[test]
fn a_program_with_a_scan_reopens_and_follows_its_size() {
    let source = Source::new("model.fcad", PROGRAM);
    let read = |_: ProgramFile<'_>| Ok(scan());
    let printer = Printer::unmeasured();
    let capture = lower_with_context(&source, key("model"), &printer, &read).unwrap();
    let Capture::Partial(partial) = capture else {
        panic!("the scan is no recipe");
    };
    let is_import = |own: &Transfer| own.origin == Origin::Imported;
    let lost = partial.omissions();
    assert!(lost.iter().all(is_import), "{lost:#?}");

    let first = made(partial.into_partial_model()).unwrap();
    let bytes = save_project_bytes(&first).unwrap().bytes;
    let opened = open_project_bytes(&bytes).unwrap();
    assert!(opened.report.is_clean());
    let model = opened.project.model().clone();
    assert_eq!(model.parts(), first.model().parts());
    let initial = model.rebuild().unwrap();
    same_as_program(&source, &initial, 6.);
    let edited = model.with_parameter(&key("h"), Formula::mm(7.)).unwrap();
    let (next, report) = edited.rebuild_from(&initial).unwrap();
    assert_eq!(report.reused_parts, [key("still")]);
    same_as_program(&source, &next, 7.);
}

#[test]
fn a_solid_that_is_more_than_its_triangles_needs_its_file() {
    let Err(ProjectError::NotPortable(why)) = made(model()) else {
        panic!("the round walls of the imported plate got lost in silence");
    };
    assert_eq!(
        why,
        NotPortable::Solid {
            part: key("import")
        }
    );
    let (plain, _) = with_portable_solids(&model()).unwrap();
    let notes = plain.transfers();
    assert!(notes.iter().any(|t| t.outcome == Outcome::Approximated));
}

#[test]
fn malformed_recipes_fail_during_load() {
    let bytes = save_project_bytes(&project()).unwrap().bytes;
    let index = |name: &str| cases().iter().position(|c| c.name == name).unwrap();
    let source = |name: &str, rest: &str| {
        let i = index(name);
        format!("/parts/{i}/recipes/0/steps/first/{rest}")
    };
    let edit = |name: &str, rest: &str| {
        let i = index(name);
        format!("/parts/{i}/recipes/0/steps/then/0/1/{rest}")
    };
    let shape = "implicit/shape";
    let mut files = zipped::unzipped(&bytes);
    zipped::swap(&mut files, "model.json", "\"gyroid\"", "\"missing\"");
    zipped::relist(&mut files, "model.json");
    assert!(open_project_bytes(&zipped::zipped(&files)).is_err());

    let changes: [(String, Value, &str); 11] = [
        (
            source("blend", &format!("{shape}/3/smooth_join/a")),
            json!(3),
            "implicit shape 3 refers to one that does not come before it",
        ),
        (
            source("blend", shape),
            json!([]),
            "an implicit solid needs a shape",
        ),
        (
            source("skin", &format!("{shape}/0/block/width")),
            json!([{"value": {"amount": -1.0, "length": 1}}]),
            "width of stock has invalid value -1",
        ),
        (
            source("sheet", "surface/surface/through/rows/1"),
            json!([]),
            "a surface needs a rectangular grid",
        ),
        (
            source("scan", "repaired_triangles/triangles"),
            json!("7ff0000000000000".repeat(9)),
            "triangles need nine finite numbers",
        ),
        (
            source("scan", "repaired_triangles/triangles"),
            json!("00"),
            "triangles need nine finite numbers",
        ),
        (
            source("bar", "frame/bars"),
            json!([]),
            "a frame needs at least one bar",
        ),
        (
            source("twist", "extrude/shaping/eased"),
            json!("maybe"),
            "expected a boolean",
        ),
        (
            edit("thick", "feature/pick/listed/index"),
            json!(2),
            "the feature is past the end of its list",
        ),
        (
            edit("thick", "feature/query/rules/0/any/of"),
            json!([]),
            "a choice between feature queries needs at least one",
        ),
        (
            edit("bore", "feature/change"),
            json!({"resize": {}}),
            "missing field `radius`",
        ),
    ];
    for (path, invalid, why) in changes {
        let mut files = zipped::unzipped(&bytes);
        let text = files.get_mut("model.json").unwrap();
        let mut json: Value = serde_json::from_slice(text).unwrap();
        *json.pointer_mut(&path).unwrap_or_else(|| panic!("{path}")) = invalid;
        *text = serde_json::to_vec(&json).unwrap();
        zipped::relist(&mut files, "model.json");
        let opened = open_project_bytes(&zipped::zipped(&files));
        let told = opened.expect_err(&path).to_string();
        assert!(told.contains(why), "{path}: {told}");
    }
}
