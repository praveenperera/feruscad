//! Parasolid, IGES, FreeCAD and STEP solids in both directions, with every loss that they report

#[path = "shared/open_cad.rs"]
mod open_cad;
#[path = "shared/step.rs"]
mod step;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use feruscad_exchange::{
    Exchange, ExchangeError, Format, Inputs, Limits, Policy, Progress, Refusal, Selection, Session,
    Target, supported_formats,
};
use feruscad_files::{FileUnit, read_fcstd, read_iges, read_parasolid, read_step, read_stl};
use feruscad_kernel::{Budget, Limit, Tolerance, V3, v3};
use open_cad::{DRILLED, Object, Shape, document, drilled, pair, step_of, unzip, zip};
use serde_json::Value;

const EXACT: [Target; 5] = [
    Target::Step,
    Target::Xt,
    Target::Xb,
    Target::Iges,
    Target::Fcstd,
];
const MESH: [Target; 4] = [Target::Glb, Target::StlBinary, Target::Threemf, Target::Obj];

fn open(bytes: &[u8]) -> Session {
    Exchange::open(Inputs::new("source", bytes), Limits::default()).unwrap()
}

fn subset(id: &str) -> Selection {
    Selection::Subset(vec![id.into()])
}

fn convert(session: &Session, selection: Selection, target: Target) -> (Vec<u8>, Value) {
    let selected = session.select(selection).unwrap();
    let plan = session.plan(selected, target, Policy::Standard).unwrap();
    let planned = serde_json::to_value(plan.report()).unwrap();
    let expected_unit = match target {
        Target::Glb | Target::Xt | Target::Xb => "m",
        _ => "mm",
    };
    assert_eq!(planned["target"]["unit"], expected_unit, "{target:?}");
    let mut bytes = Vec::new();
    let done = plan
        .execute(&mut bytes, |_| {})
        .unwrap_or_else(|e| panic!("{:?} to {target:?}: {e}", session.inspect().format));
    let report = serde_json::to_value(done.report()).unwrap();
    assert_eq!(report["schema"], "feruscad.exchange");
    assert_eq!(report["status"], "written");
    assert_eq!(report["target"]["unit"], expected_unit, "{target:?}");
    assert_eq!(report["checks"]["output_readback"], "passed");
    assert_eq!(report["artifact"]["bytes"], bytes.len());
    (bytes, report)
}

/// The transfer with this reason, which has to be there once
fn transfer<'r>(report: &'r Value, reason: &str) -> &'r Value {
    let transfers = report["transfers"].as_array().unwrap();
    let own: Vec<_> = transfers.iter().filter(|t| t["reason"] == reason).collect();
    assert_eq!(own.len(), 1, "{reason}: {transfers:#?}");
    own[0]
}

fn has(report: &Value, reason: &str) -> bool {
    let transfers = report["transfers"].as_array().unwrap();
    transfers.iter().any(|t| t["reason"] == reason)
}

fn inventory(session: &Session) -> Value {
    serde_json::to_value(session.inspect()).unwrap()
}

/// Volume and bounds of all placed solids, measured on a mesh of the file
fn measured(session: &Session, selection: Selection) -> (f64, V3, V3) {
    let (stl, _) = convert(session, selection, Target::StlBinary);
    let mesh = read_stl(&stl, FileUnit::Millimeter).unwrap();
    let bounds = mesh.bounds().unwrap();
    (mesh.volume(), bounds.low, bounds.high)
}

fn assert_pair(session: &Session) {
    let (volume, low, high) = measured(session, Selection::Whole);
    // facets of the hole leave a little more material than the true cylinder
    assert!((volume - 2. * DRILLED).abs() < 4., "{volume}");
    assert!(low.distance_to(v3(0., 0., 0.)) < 1e-4, "{low:?}");
    assert!(high.distance_to(v3(50., 20., 10.)) < 1e-4, "{high:?}");
}

#[test]
fn every_exact_pair_keeps_volume_placements_and_bounds() {
    let source = open(pair().as_bytes());
    assert_pair(&source);
    for middle in EXACT {
        let (bytes, _) = convert(&source, Selection::Whole, middle);
        let session = open(&bytes);
        let own = session.inspect();
        assert_eq!(own.format, middle.format());
        assert_eq!(own.unit, Some("mm"));
        // IGES and FreeCAD documents hold a solid of its own for every copy
        let definitions = match middle {
            Target::Iges | Target::Fcstd => 2,
            _ => 1,
        };
        assert_eq!(own.definitions.known, definitions, "{middle:?}");
        assert_eq!(own.occurrences.known, 2, "{middle:?}");
        assert_eq!(own.items[0].name, "bracket");
        assert_pair(&session);
        for target in EXACT {
            let (bytes, report) = convert(&session, Selection::Whole, target);
            assert_eq!(report["target"]["format"], target.format().name());
            assert_eq!(report["selection"]["occurrences"], 2);
            assert_pair(&open(&bytes));
        }
        for target in MESH {
            let (bytes, report) = convert(&session, Selection::Whole, target);
            assert!(bytes.len() > 1000);
            let facets = report["transfers"].as_array().unwrap().iter();
            let facets = facets.filter(|t| {
                t["reason"] == "target_requires_triangles" && t["outcome"] == "approximated"
            });
            assert_eq!(facets.count(), definitions);
        }
    }
}

#[test]
fn the_files_hold_analytic_surfaces_that_their_own_readers_find() {
    use feruscad_kernel::{Solid, Surface};
    let source = open(pair().as_bytes());
    let write = |target| convert(&source, Selection::Whole, target).0;
    let bores = |solid: &Solid| {
        let mut faces = solid.face_numbers().as_slice().to_vec();
        faces.sort_unstable();
        faces.dedup();
        faces
            .into_iter()
            .filter(|&face| {
                matches!(
                    solid.surface(face),
                    Some(Surface::Cylinder { radius, hollow: true, .. }) if (radius - 3.).abs() < 1e-9
                )
            })
            .count()
    };
    for target in [Target::Xt, Target::Xb] {
        let model = read_parasolid(&write(target)).unwrap();
        assert_eq!((model.bodies.len(), model.occurrences.len()), (1, 2));
        assert_eq!(bores(&model.bodies[0].solid), 1);
        assert_eq!(model.bodies[0].name.as_deref(), Some("bracket"));
        assert_eq!(
            model.bodies[0].painted().unwrap().triangle_colors()[feruscad_kernel::Id::new(0)],
            Some("#ff0000".parse().unwrap())
        );
    }
    let model = read_iges(&write(Target::Iges)).unwrap();
    assert_eq!(model.bodies.len(), 2);
    for body in &model.bodies {
        assert_eq!(bores(&body.solid), 1);
        assert_eq!(body.name, "bracket");
    }
    let model = read_fcstd(&write(Target::Fcstd)).unwrap();
    let shapes = model.objects.iter().filter_map(|o| match &o.cache {
        feruscad_files::FcstdCache::Solids(solids) => Some((o.kind.as_str(), solids)),
        _ => None,
    });
    let shapes: Vec<_> = shapes.collect();
    assert_eq!(shapes.len(), 2);
    for (kind, solids) in shapes {
        assert_eq!((kind, solids.len()), ("Part::Feature", 1));
        assert_eq!(bores(&solids[0]), 1);
    }
    let model = read_step(&write(Target::Step), Tolerance::STANDARD).unwrap();
    assert_eq!(model.bodies.len(), 1);
    assert_eq!(model.bodies[0].copies.len(), 2);
    assert_eq!(bores(model.bodies[0].solid().unwrap()), 1);
}

#[test]
fn each_target_names_what_it_cannot_hold() {
    let source = open(pair().as_bytes());
    let write = |target| convert(&source, Selection::Whole, target).1;
    let report = write(Target::Fcstd);
    let history = transfer(&report, "fcstd_fixed_brep");
    assert_eq!(history["property"], "feature_history");
    assert_eq!(history["outcome"], "unsupported");
    assert!(
        history["consequence"]
            .as_str()
            .unwrap()
            .contains("no sketches")
    );
    assert_eq!(report["target"]["geometry"], "fixed_brep");
    assert_eq!(report["target"]["editable_history"], false);
    assert!(has(&report, "independent_copies"));
    assert!(!has(&report, "fcstd_facets"));
    for target in [Target::Xt, Target::Xb] {
        let report = write(target);
        let native = transfer(&report, "parasolid_unverified");
        assert_eq!(native["outcome"], "unsupported");
        assert!(
            native["consequence"]
                .as_str()
                .unwrap()
                .contains("SOLIDWORKS")
        );
        assert_eq!(report["target"]["licensed_parasolid_runs"], 0);
        assert_eq!(report["target"]["schema"], "SCH_1300000_13006");
        assert!(has(&report, "shared_solids_and_placements"));
        assert_eq!(transfer(&report, "face_colors")["outcome"], "preserved");
    }
    let report = write(Target::Iges);
    assert_eq!(transfer(&report, "fixed_brep")["outcome"], "unsupported");
    assert_eq!(report["target"]["schema"], "IGES 5.3");
    let report = write(Target::Step);
    assert_eq!(report["target"]["schema"], "AP242");
    assert!(!has(&report, "step_facets"));
    assert!(!has(&report, "step_smooth_fit"));
}

#[test]
fn names_and_face_colors_change_only_where_the_format_requires_it() {
    let solid = drilled().solid().clone();
    let top: Vec<_> = solid
        .triangles()
        .filter(|&t| solid.triangle(t).iter().all(|p| p.z == 10.))
        .collect();
    let shape = solid
        .painted()
        .with_color("#123456".parse().unwrap())
        .with_face_color(
            &solid.choose_faces(&top).unwrap(),
            "#00ff00".parse().unwrap(),
        )
        .unwrap();
    let text = step_of("Träger", &shape, vec![feruscad_kernel::Placement::STILL]);
    let source = open(text.as_bytes());
    let (iges, report) = convert(&source, Selection::Whole, Target::Iges);
    let renamed = transfer(&report, "iges_ascii_name");
    assert_eq!(renamed["item"], "body-1");
    assert_eq!(renamed["consequence"], "Output name is Tr_ger");
    assert_eq!(open(&iges).inspect().items[0].name, "Tr_ger");
    let (xt, report) = convert(&source, Selection::Whole, Target::Xt);
    assert!(!has(&report, "part_name_sanitized"));
    assert_eq!(open(&xt).inspect().items[0].name, "Träger");
    // both formats keep the green top, and a FreeCAD solid has a single color
    for bytes in [iges, xt] {
        let session = open(&bytes);
        let (glb, report) = convert(&session, Selection::Whole, Target::Glb);
        assert_eq!(transfer(&report, "triangle_colors")["outcome"], "preserved");
        let glb = feruscad_files::read_glb(&glb, FileUnit::Meter).unwrap();
        let painted = glb.parts[0].mesh.to_painted().unwrap();
        let solid = painted[0].solid();
        let green = solid
            .triangles()
            .filter(|&t| painted[0].triangle_colors()[t] == Some("#00ff00".parse().unwrap()));
        let area: f64 = green
            .map(|t| {
                let [a, b, c] = solid.triangle(t);
                (b - a).cross(c - a).len() / 2.
            })
            .sum();
        // facets of the hole leave a little more of the 320 mm² than the true circle
        let round = 320. - 9. * std::f64::consts::PI;
        assert!((round..round + 0.5).contains(&area), "{area}");
    }
    let (_, report) = convert(&source, Selection::Whole, Target::Fcstd);
    let color = transfer(&report, "fcstd_face_colors_omitted");
    assert_eq!(color["item"], "body-1");
    assert_eq!(color["outcome"], "unsupported");
}

#[test]
fn a_ball_with_a_square_socket_reports_the_facets_of_a_freecad_file() {
    use feruscad_kernel::{BoxPosition, RingOptions, block, sphere};
    let socket = block(v3(6., 6., 12.), BoxPosition::Center(v3(0., 0., 10.))).unwrap();
    let ball = sphere(10., RingOptions::default())
        .unwrap()
        .cut(&socket)
        .unwrap()
        .painted();
    let text = step_of("ball", &ball, vec![feruscad_kernel::Placement::STILL]);
    let source = open(text.as_bytes());
    let (_, report) = convert(&source, Selection::Whole, Target::Fcstd);
    let facets = transfer(&report, "fcstd_facets");
    assert_eq!(facets["item"], "body-1");
    assert_eq!(facets["outcome"], "approximated");
}

#[test]
fn only_solid_sources_offer_exact_targets() {
    for pair in supported_formats() {
        let exact: Vec<_> = EXACT
            .iter()
            .map(|t| pair.targets.contains(&t.format()))
            .collect();
        let expected = match pair.source {
            #[cfg(feature = "inventor")]
            Format::Ipt | Format::Iam => [true; 5],
            #[cfg(feature = "solidworks")]
            Format::Sldprt | Format::Sldasm => [true; 5],
            Format::F3d
            | Format::F3z
            | Format::Step
            | Format::Xt
            | Format::Xb
            | Format::Iges
            | Format::Fcstd => [true; 5],
            _ => [false; 5],
        };
        assert_eq!(exact, expected, "{:?}", pair.source);
    }
    let (glb, _) = convert(&open(pair().as_bytes()), Selection::Whole, Target::Glb);
    let mesh = open(&glb);
    for target in EXACT {
        let selected = mesh.select(Selection::Whole).unwrap();
        assert!(matches!(
            mesh.plan(selected, target, Policy::Standard),
            Err(Refusal::UnsupportedPair)
        ));
    }
    let (xt, _) = convert(&open(pair().as_bytes()), Selection::Whole, Target::Xt);
    let solid = open(&xt);
    let plan = |target| {
        solid
            .plan(
                solid.select(Selection::Whole).unwrap(),
                target,
                Policy::Standard,
            )
            .unwrap_err()
    };
    assert_eq!(plan(Target::Dxf), Refusal::ProjectionRequired);
    assert_eq!(plan(Target::Ipt), Refusal::UnsupportedPair);
}

#[test]
fn an_incomplete_step_assembly_reaches_exact_targets_only_as_a_subset() {
    let session = open(step::incomplete().as_bytes());
    for target in EXACT {
        assert!(matches!(
            session.select(Selection::Whole),
            Err(Refusal::IncompleteAssembly { .. })
        ));
        let (bytes, report) = convert(&session, subset("body-2"), target);
        assert_eq!(
            report["selection"]["excluded"],
            serde_json::json!(["body-1.1", "body-1"])
        );
        let (volume, ..) = measured(&open(&bytes), Selection::Whole);
        assert!((volume - 960.).abs() < 0.01, "{target:?}: {volume}");
    }
}

#[test]
fn one_copy_of_a_shared_part_can_be_selected() {
    for target in [Target::Xt, Target::Xb] {
        let (bytes, _) = convert(&open(pair().as_bytes()), Selection::Whole, target);
        let session = open(&bytes);
        let (volume, low, high) = measured(&session, subset("body-1.2"));
        assert!((volume - DRILLED).abs() < 2.);
        assert!(low.distance_to(v3(34., 0., 0.)) < 1e-4);
        assert!(high.distance_to(v3(50., 20., 10.)) < 1e-4);
        let (_, report) = convert(&session, subset("body-1.2"), Target::Iges);
        assert_eq!(
            report["selection"]["excluded"],
            serde_json::json!(["body-1.1"])
        );
    }
}

#[test]
fn a_part_with_two_separate_bodies_stays_one_part() {
    use feruscad_kernel::{BoxPosition, ORIGIN, block};
    let left = block(v3(2., 3., 4.), BoxPosition::Corner(ORIGIN)).unwrap();
    let right = block(v3(2., 3., 4.), BoxPosition::Corner(v3(8., 0., 0.))).unwrap();
    let both = left.union(&right).unwrap().painted();
    assert_eq!(both.solid().shell_count(), 2);
    let places = vec![
        feruscad_kernel::Placement::STILL,
        feruscad_kernel::Placement::shift(v3(0., 10., 0.)).unwrap(),
    ];
    let source = step_of("feet", &both, places);
    for target in EXACT {
        let (bytes, _) = convert(&open(source.as_bytes()), Selection::Whole, target);
        let (volume, low, high) = measured(&open(&bytes), Selection::Whole);
        assert!((volume - 96.).abs() < 1e-3, "{target:?}: {volume}");
        assert!(low.distance_to(v3(0., 0., 0.)) < 1e-5);
        assert!(high.distance_to(v3(10., 13., 4.)) < 1e-5);
    }
}

#[test]
fn an_unsupported_iges_face_blocks_the_whole_but_not_the_other_solid() {
    let (iges, _) = convert(&open(pair().as_bytes()), Selection::Whole, Target::Iges);
    let session = open(&open_cad::with_unsupported_plane(&iges));
    let own = session.inspect();
    assert_eq!((own.definitions.known, own.definitions.incomplete), (1, 1));
    let missing = own.items.iter().find(|item| item.missing.is_some());
    let missing = missing.unwrap();
    let why = missing.missing.as_deref().unwrap();
    assert!(why.contains("type 140") && why.contains("surface"), "{why}");
    assert!(matches!(
        session.select(Selection::Whole),
        Err(Refusal::IncompleteAssembly { missing_occurrences: 1, definitions })
            if (definitions.expected, definitions.available) == (2, 1)
    ));
    assert!(matches!(
        session.select(subset(&missing.id)),
        Err(Refusal::UnavailableItem { .. })
    ));
    let (bytes, report) = convert(&session, subset("body-1"), Target::Step);
    assert_eq!(transfer(&report, "unavailable_body")["outcome"], "missing");
    let model = read_step(&bytes, Tolerance::STANDARD).unwrap();
    assert!((model.bodies[0].solid().unwrap().volume() - DRILLED).abs() < 2.);
}

#[test]
fn two_iges_instances_of_one_unsupported_solid_leave_two_missing_placements() {
    use std::fmt::Write;

    let (iges, _) = convert(&open(pair().as_bytes()), Selection::Whole, Target::Iges);
    let source = String::from_utf8(open_cad::with_unsupported_plane(&iges)).unwrap();
    let solid = source
        .lines()
        .find(|line| line.starts_with("     186") && line.as_bytes()[72] == b'D')
        .unwrap();
    let solid = solid[73..].trim().parse::<usize>().unwrap();
    let counts = source.lines().last().unwrap();
    let d = counts[17..24].trim().parse::<usize>().unwrap();
    let p = counts[25..32].trim().parse::<usize>().unwrap();
    let (directory, parameters) = source.split_at(source.len() - (p + 1) * 81);
    let mut file = directory.to_owned();
    let mut data = parameters[..p * 81].to_owned();
    // place the damaged solid twice and leave the second solid at the top level
    let definition = d + 1;
    let rows = [
        format!("308,0,4Hpart,1,{solid};"),
        format!("408,{definition},0,0,0,1;"),
        format!("408,{definition},80,0,0,1;"),
    ];
    for (i, row) in rows.iter().enumerate() {
        let id = definition + 2 * i;
        let param = p + 1 + i;
        let kind = &row[..3];
        writeln!(file, "{kind:>8}{param:8}{:48}00000000D{id:07}", "").unwrap();
        writeln!(file, "{kind:>8}{:16}{:8}{:40}D{:07}", "", 1, "", id + 1).unwrap();
        writeln!(data, "{row:<64}{id:8}P{param:07}").unwrap();
    }
    file.push_str(&data);
    writeln!(
        file,
        "{}D{:7}P{:7}{:40}T0000001",
        &counts[..16],
        d + 6,
        p + 3,
        ""
    )
    .unwrap();

    let session = open(file.as_bytes());
    let inv = session.inspect();
    assert_eq!((inv.definitions.known, inv.definitions.incomplete), (1, 1));
    assert_eq!((inv.occurrences.known, inv.occurrences.incomplete), (1, 2));
    let missing = inv
        .items
        .iter()
        .find(|item| item.missing.is_some())
        .unwrap();
    assert_eq!(missing.occurrences.len(), 2);
    assert!(missing.missing.as_deref().unwrap().contains("type 140"));
    assert!(matches!(
        session.select(Selection::Whole),
        Err(Refusal::IncompleteAssembly {
            missing_occurrences: 2,
            ..
        })
    ));
    let (volume, _, _) = measured(&session, subset("body-1"));
    assert!((volume - DRILLED).abs() < 2.);
}

#[test]
fn hidden_iges_solids_need_an_explicit_selection() {
    let (iges, _) = convert(&open(pair().as_bytes()), Selection::Whole, Target::Iges);
    let text = String::from_utf8(iges).unwrap();
    // the first two digits of the status say whether an entity is hidden
    let mut changed = false;
    let lines = text.lines().map(|line| {
        if line.as_bytes()[72] == b'D' && line.starts_with("     186") && !changed {
            changed = true;
            return format!("{}01{}", &line[..64], &line[66..]);
        }
        line.to_owned()
    });
    let hidden = lines.collect::<Vec<_>>().join("\n") + "\n";
    let session = open(hidden.as_bytes());
    let own = session.inspect();
    assert_eq!((own.definitions.known, own.definitions.incomplete), (1, 1));
    let missing = own.items.iter().find_map(|item| item.missing.as_deref());
    assert!(missing.unwrap().contains("hidden"), "{missing:?}");
    assert!(session.select(Selection::Whole).is_err());
}

#[test]
fn an_open_parasolid_body_blocks_the_whole_but_not_the_ball_beside_it() {
    // a ball of radius 5 and a general body whose shells do not enclose a solid
    let records = [
        "74 2 1 2 0 2 12 ",
        "12 2 7 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 1 1 5 8 0 0 3 0 0 ",
        "19 3 1 0 2 4 0 6 V19 4 2 0 2 0 3 5 S",
        "13 5 3 0 2 0 7 0 0 4 0 13 6 4 0 0 0 0 0 0 3 7 ",
        "14 7 5 0 ?0 0 0 5 8 +0 0 0 0 6 53 8 6 0 7 0 0 0 +0 0 0 .005 0 0 1 1 0 0 ",
        "12 12 7 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 6 1 0 18 0 0 13 0 0 ",
        "19 13 1 0 12 14 0 16 V19 14 2 0 12 0 13 15 S",
        "13 15 3 0 0 0 17 0 0 14 0 13 16 4 0 0 0 0 0 0 13 17 ",
        "14 17 5 0 ?0 0 0 15 18 +0 0 0 0 16 53 18 6 0 17 0 0 0 +.02 0 0 .005 0 0 1 1 0 0 ",
    ];
    let header = "T51 : TRANSMIT FILE created by modeller version 130000017 SCH_1300000_130060 ";
    let text = format!("{header}{}1 0 ", records.concat());
    let session = open(text.as_bytes());
    let own = session.inspect();
    assert_eq!(own.format, Format::Xt);
    assert_eq!((own.definitions.known, own.definitions.incomplete), (1, 1));
    assert_eq!((own.occurrences.known, own.occurrences.incomplete), (1, 1));
    assert!(matches!(
        session.select(Selection::Whole),
        Err(Refusal::IncompleteAssembly {
            missing_occurrences: 1,
            ..
        })
    ));
    assert!(matches!(
        session.select(subset("body-2")),
        Err(Refusal::UnavailableItem { .. })
    ));
    let (volume, low, high) = measured(&session, subset("body-1"));
    assert!((volume - 500. * std::f64::consts::PI / 3.).abs() < 5.);
    assert!(low.distance_to(v3(-5., -5., -5.)) < 0.1);
    assert!(high.distance_to(v3(5., 5., 5.)) < 0.1);
    for target in EXACT {
        let (_, report) = convert(&session, subset("body-1"), target);
        assert_eq!(transfer(&report, "unavailable_body")["outcome"], "missing");
    }
}

#[test]
fn freecad_steps_links_and_boolean_inputs_never_pass_as_parts() {
    let (sample, _) = convert(
        &open(step::boxes(1).as_bytes()),
        Selection::Whole,
        Target::Fcstd,
    );
    let object = |name, kind, shape| Object {
        name,
        kind,
        shape,
        members: &[],
    };
    // a body stands for its own steps
    let body = document(
        &sample,
        &[
            Object {
                members: &["Sketch", "Pad", "Hole"],
                ..object("Body", "PartDesign::Body", Shape::Saved)
            },
            object("Sketch", "Sketcher::SketchObject", Shape::None),
            object("Pad", "PartDesign::Pad", Shape::Saved),
            object("Hole", "PartDesign::Hole", Shape::Saved),
            object("Loose", "Sketcher::SketchObject", Shape::None),
            object("Scan", "Mesh::Feature", Shape::None),
        ],
    );
    let session = open(&body);
    let own = session.inspect();
    assert_eq!((own.definitions.known, own.items.len()), (1, 1));
    assert_eq!(own.items[0].name, "Body");
    let report = inventory(&session);
    let history = report["transfers"].as_array().unwrap().iter();
    let history: Vec<_> = history
        .filter(|t| t["reason"] == "fcstd_history_omitted")
        .collect();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1]["item"], "body-1");
    assert_eq!(
        history[1]["consequence"],
        "Fixed result of PartDesign::Body with 3 inner objects"
    );
    assert_eq!(
        transfer(&report, "fcstd_mesh_omitted")["item"],
        "Mesh::Feature"
    );
    assert_eq!(
        transfer(&report, "fcstd_sketch_omitted")["consequence"],
        "Objects omitted: 1"
    );
    let (volume, ..) = measured(&session, Selection::Whole);
    assert!((volume - 6.).abs() < 1e-4);

    // a cut keeps its inputs in the document, and nothing says which ones they are
    let cut = document(
        &sample,
        &[
            object("Box", "Part::Box", Shape::Saved),
            object("Tool", "Part::Cylinder", Shape::Saved),
            object("Cut", "Part::Cut", Shape::Saved),
        ],
    );
    let session = open(&cut);
    let own = session.inspect();
    assert_eq!((own.definitions.known, own.definitions.unknown), (1, 2));
    assert!(matches!(
        session.select(Selection::Whole),
        Err(Refusal::IncompleteAssembly { .. })
    ));
    assert!(has(&inventory(&session), "fcstd_inputs_unclear"));
    let (volume, ..) = measured(&session, subset("body-3"));
    assert!((volume - 6.).abs() < 1e-4);
    // two such results can depend on each other, and every one can still be selected
    let chain = document(
        &sample,
        &[
            object("Cut", "Part::Cut", Shape::Saved),
            object("Fillet", "Part::Fillet", Shape::Saved),
        ],
    );
    let session = open(&chain);
    assert_eq!(session.inspect().definitions.unknown, 2);
    assert!(session.select(Selection::Whole).is_err());
    convert(&session, subset("body-2"), Target::Xt);

    // one good part beside a link, a missing file and a part without a saved result
    let holes = document(
        &sample,
        &[
            object("Good", "Part::Feature", Shape::Saved),
            object("Copy", "App::Link", Shape::None),
            object("Gone", "Part::Feature", Shape::Absent),
            object("Stale", "Part::Box", Shape::Empty),
        ],
    );
    let session = open(&holes);
    let own = session.inspect();
    assert_eq!((own.definitions.known, own.definitions.incomplete), (1, 3));
    let why: Vec<_> = own
        .items
        .iter()
        .map(|item| item.missing.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(why[0], "");
    assert_eq!(why[1], "linked copies are not read");
    assert!(why[2].contains("the archive lacks absent.brp"), "{why:?}");
    assert!(why[3].contains("Recompute and save"), "{why:?}");
    assert!(session.select(Selection::Whole).is_err());
    let (_, report) = convert(&session, subset("body-1"), Target::Glb);
    assert_eq!(report["selection"]["definitions"], 1);
}

#[test]
fn files_without_a_solid_are_refused_with_their_evidence() {
    let (sample, _) = convert(
        &open(step::boxes(1).as_bytes()),
        Selection::Whole,
        Target::Fcstd,
    );
    let sketch = Object {
        name: "Sketch",
        kind: "Sketcher::SketchObject",
        shape: Shape::None,
        members: &[],
    };
    let drawing = document(&sample, &[sketch]);
    let error = Exchange::open(Inputs::new("a", &drawing), Limits::default()).unwrap_err();
    let ExchangeError::InvalidSource { reason, inventory } = error else {
        panic!("{error}");
    };
    assert_eq!(reason.to_string(), "the FreeCAD file has no closed solid");
    assert!(inventory.targets.is_empty());
    assert!(
        inventory
            .transfers
            .iter()
            .any(|t| t.reason == "fcstd_sketch_omitted")
    );
}

#[test]
fn damaged_files_are_refused_by_the_reader_of_their_format() {
    let source = open(pair().as_bytes());
    let refusal = |name: &str, bytes: &[u8]| match Exchange::open(
        Inputs::new(name, bytes),
        Limits::default(),
    ) {
        Err(ExchangeError::Refused(Refusal::InvalidInput { message })) => message,
        other => panic!("{name}: {other:?}"),
    };
    for (target, name, word) in [
        (Target::Xt, "a.x_t", "Parasolid"),
        (Target::Xb, "a.x_b", "Parasolid"),
        (Target::Iges, "a.igs", "IGES"),
        (Target::Fcstd, "a.FCStd", "FreeCAD"),
    ] {
        let (bytes, _) = convert(&source, Selection::Whole, target);
        let half = refusal(name, &bytes[..bytes.len() / 2]);
        assert!(half.contains(word), "{name}: {half}");
        let junk = refusal(name, b"\x01\x02 this is something else");
        assert!(junk.contains(word), "{name}: {junk}");
        let empty = refusal(name, b"");
        assert!(empty.contains(word), "{name}: {empty}");
        let mut inputs = Inputs::new(name, &bytes);
        inputs.unit = Some(FileUnit::Inch);
        let unit = Exchange::open(inputs, Limits::default()).unwrap_err();
        assert!(unit.to_string().contains("units come from the file"));
    }
    // the content decides when the name says something else
    let (xt, _) = convert(&source, Selection::Whole, Target::Xt);
    let renamed = Exchange::open(Inputs::new("a.fcstd", &xt), Limits::default()).unwrap();
    assert_eq!(renamed.inspect().format, Format::Xt);
    let (package, _) = convert(&source, Selection::Whole, Target::Threemf);
    let renamed = Exchange::open(Inputs::new("a.fcstd", &package), Limits::default()).unwrap();
    assert_eq!(renamed.inspect().format, Format::Threemf);
    // an archive that leads out of its folder
    let (document, _) = convert(&source, Selection::Whole, Target::Fcstd);
    let files = unzip(&document);
    let mut entries: Vec<_> = files.iter().map(|(n, d)| (n.as_str(), &d[..])).collect();
    entries.push(("../escape", b"x"));
    assert!(refusal("a.fcstd", &zip(&entries)).contains("archive"));
}

#[test]
fn limits_and_cancellation_hold_for_every_new_source_and_target() {
    let source = pair();
    let model = read_step(source.as_bytes(), Tolerance::STANDARD).unwrap();
    let triangles = model.bodies[0].solid().unwrap().triangle_count();
    let limited = |bytes: &[u8], limits: Limits| {
        Exchange::open(Inputs::new("source", bytes), limits).unwrap()
    };
    for target in EXACT {
        let plan = |limits: Limits| {
            let session = limited(source.as_bytes(), limits);
            let selected = session.select(Selection::Whole).unwrap();
            session.plan(selected, target, Policy::Standard).err()
        };
        let exact = Limits {
            triangles: 2 * triangles,
            ..Limits::default()
        };
        assert_eq!(plan(exact.clone()), None);
        let less = Limits {
            triangles: 2 * triangles - 1,
            ..exact.clone()
        };
        assert_eq!(plan(less), Some(Refusal::LimitExceeded));
        // a shared shape counts once where the format shares it
        let once = Limits {
            encoded_triangles: triangles,
            ..exact.clone()
        };
        let shared = !matches!(target, Target::Iges | Target::Fcstd);
        assert_eq!(plan(once).is_none(), shared, "{target:?}");
        let none = Limits {
            encoded_triangles: triangles - 1,
            ..exact
        };
        assert_eq!(plan(none), Some(Refusal::LimitExceeded));

        let mut output = vec![42];
        let small = limited(
            source.as_bytes(),
            Limits {
                output_bytes: 100,
                ..Limits::default()
            },
        );
        let selected = small.select(Selection::Whole).unwrap();
        let result = small
            .plan(selected, target, Policy::Standard)
            .unwrap()
            .execute(&mut output, |_| {});
        assert!(matches!(
            result,
            Err(ExchangeError::Refused(Refusal::LimitExceeded))
        ));
        assert_eq!(output, [42]);

        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Limits {
            budget: Budget {
                stop: Some(stop.clone()),
                ..Budget::default()
            },
            ..Limits::default()
        };
        let session = limited(source.as_bytes(), stopped.clone());
        let selected = session.select(Selection::Whole).unwrap();
        let result = session
            .plan(selected, target, Policy::Standard)
            .unwrap()
            .execute(&mut output, |event| {
                stop.store(event == Progress::Readback, Ordering::Relaxed);
            });
        assert!(matches!(result, Err(ExchangeError::Budget(Limit::Stopped))));
        assert_eq!(output, [42]);

        // the same bounds apply when the file is a source
        let (bytes, _) = convert(&open(source.as_bytes()), Selection::Whole, target);
        let short = Limits {
            input_bytes: bytes.len() - 1,
            ..Limits::default()
        };
        let refused = |limits| Exchange::open(Inputs::new("a", &bytes), limits).unwrap_err();
        assert!(matches!(
            refused(short),
            ExchangeError::Refused(Refusal::LimitExceeded)
        ));
        stop.store(true, Ordering::Relaxed);
        assert!(matches!(
            refused(stopped),
            ExchangeError::Budget(Limit::Stopped)
        ));
        let few = Limits {
            budget: Budget {
                triangles: Some(10),
                ..Budget::default()
            },
            ..Limits::default()
        };
        assert!(matches!(
            refused(few),
            ExchangeError::Budget(Limit::Triangles)
        ));
    }
}

#[test]
fn expanded_byte_limits_apply_to_3mf_and_fcstd() {
    use std::io::{Cursor, Write};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    let source = open(pair().as_bytes());
    let (threemf, _) = convert(&source, Selection::Whole, Target::Threemf);
    let files = unzip(&threemf);
    let pad = " ".repeat(2 << 20);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, mut data) in files {
        if name.eq_ignore_ascii_case("3d/3dmodel.model") {
            let xml = String::from_utf8(data).unwrap();
            let bloated = xml.replace("<resources>", &format!("<!--{pad}--><resources>"));
            data = bloated.into_bytes();
        }
        writer.start_file(&name, deflated).unwrap();
        writer.write_all(&data).unwrap();
    }
    let bomb = writer.finish().unwrap().into_inner();
    assert!(bomb.len() < 64 << 10, "compressed 3MF size {}", bomb.len());
    let tight = Limits {
        expanded_bytes: 128 << 10,
        ..Limits::default()
    };
    assert!(matches!(
        Exchange::open(Inputs::new("bomb.3mf", &bomb), tight.clone()),
        Err(ExchangeError::Refused(Refusal::LimitExceeded))
    ));
    let wide = Limits {
        expanded_bytes: 4 << 20,
        ..Limits::default()
    };
    assert!(Exchange::open(Inputs::new("bomb.3mf", &bomb), wide).is_ok());

    let (fcstd, _) = convert(&source, Selection::Whole, Target::Fcstd);
    let tiny = Limits {
        expanded_bytes: 1024,
        ..Limits::default()
    };
    assert!(matches!(
        Exchange::open(Inputs::new("part.FCStd", &fcstd), tiny),
        Err(ExchangeError::Refused(Refusal::LimitExceeded))
    ));
}

#[cfg(all(feature = "fusion", feature = "inventor"))]
#[path = "../../cli/tests/shared/fusion.rs"]
mod fusion;

#[cfg(all(feature = "fusion", feature = "inventor"))]
#[test]
fn fusion_solids_and_placed_copies_reach_every_exact_format() {
    let cube = fusion::cube();
    let placed = fusion::assembly(&cube, Some(&cube));
    for (name, bytes, copies) in [("cube.f3d", &cube, 1), ("placed.f3z", &placed, 2)] {
        let source = Exchange::open(Inputs::new(name, bytes), Limits::default()).unwrap();
        let (volume, low, high) = measured(&source, Selection::Whole);
        assert!((volume - 1000. * f64::from(copies)).abs() < 1e-2);
        for target in EXACT {
            let (bytes, report) = convert(&source, Selection::Whole, target);
            assert_eq!(report["target"]["format"], target.format().name());
            assert_eq!(report["selection"]["occurrences"], copies);
            let session = open(&bytes);
            assert_eq!(session.inspect().format, target.format());
            let own = measured(&session, Selection::Whole);
            assert!((own.0 - volume).abs() < 1e-2, "{target:?}: {}", own.0);
            assert!(own.1.distance_to(low) < 1e-4, "{target:?}");
            assert!(own.2.distance_to(high) < 1e-4, "{target:?}");
        }
    }
}
