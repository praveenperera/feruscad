//! Checks of finished assemblies: what they accept, what an edit does to them, and what they find

#[path = "checks_extra/mod.rs"]
mod fixture;

use std::collections::BTreeSet;

use feruscad_files::parametric::*;
use fixture::{checks, edited, install, key, mm, model, needs, nozzle, parts, sweep};

fn status_of(built: &Rebuilt, name: &str) -> Status {
    built.model().status(&key(name)).unwrap().clone()
}

/// The model with one check alone
fn with(check: AssemblyCheck) -> Result<ParametricModel, ModelError> {
    let requirements = vec![needs("own", check)];
    ParametricModel::new(
        key("assembly"),
        ModelParts {
            requirements,
            ..parts()
        },
    )
}

#[track_caller]
fn refuse(check: AssemblyCheck) {
    if let Ok(own) = with(check) {
        let (own, _) = own.requirements().next().unwrap();
        panic!("accepted {own:?}");
    }
}

#[test]
fn every_check_fails_and_holds_again() {
    let built = model().rebuild().unwrap();
    for (own, status) in built.model().requirements() {
        assert_eq!(*status, Status::Measured, "{}", own.name);
    }
    for (name, _, [breaks, keeps]) in checks() {
        let (what, value) = breaks;
        let broken = edited(built.model(), what, value);
        for (own, status) in broken.requirements() {
            assert!(matches!(status, Status::Invalidated { .. }), "{}", own.name);
        }
        let broken = broken.rebuild().unwrap();
        let status = status_of(&broken, name);
        assert!(
            matches!(status, Status::Failed { .. }),
            "{name} with {what} = {value}: {status:?}"
        );

        let before = built.model().parameters().value(&key(what)).unwrap().value;
        let mended = edited(broken.model(), what, before).rebuild().unwrap();
        assert_eq!(status_of(&mended, name), Status::Measured, "{name}");

        let (what, value) = keeps;
        let kept = edited(built.model(), what, value).rebuild().unwrap();
        assert_eq!(
            status_of(&kept, name),
            Status::Measured,
            "{name} with {what} = {value}"
        );
    }
}

/// Which checks each size matters to, through a part, a tool, a place, a gear or a limit
#[test]
fn an_edit_affects_all_checks_that_depend_on_it() {
    let model = model();
    let placed_lid = [
        "seated", "pressed", "stopped", "roomy", "locked", "free", "glued", "swept",
    ];
    let expected: [(&str, &[&str]); 12] = [
        ("lift", &placed_lid),
        ("overlap", &["pressed", "glued", "swept"]),
        ("plug_height", &["pressed", "glued", "swept"]),
        ("room", &["swept"]),
        ("bore", &["screwed"]),
        ("wall", &["screwed"]),
        ("sink", &["whole"]),
        ("backlash", &["toothed", "paired", "running"]),
        ("stroke", &["drawn"]),
        ("relief", &["raised"]),
        ("pitch", &["grippy"]),
        ("slack", &["glued"]),
    ];
    for (size, all) in expected {
        let affected = model.affected_by(&key(size)).unwrap().requirements;
        let mut wanted: BTreeSet<Key> = all.iter().copied().map(key).collect();
        if size == "lift" {
            // these measure the lid as well
            wanted.extend([key("light"), key("whole")]);
        }
        assert_eq!(
            affected.into_iter().collect::<BTreeSet<_>>(),
            wanted,
            "{size}"
        );
    }
}

#[test]
fn an_incremental_rebuild_gives_the_same_verdicts() {
    let built = model().rebuild().unwrap();
    for (name, _, edits) in checks() {
        for (what, value) in edits {
            let next = edited(built.model(), what, value);
            let (quick, report) = next.rebuild_from(&built).unwrap();
            let full = next.rebuild().unwrap();
            assert!(quick.model().requirements().eq(full.model().requirements()));
            assert!(
                report.rechecked_requirements.contains(&key(name)),
                "{name} with {what}"
            );
            let affected = built.model().affected_by(&key(what)).unwrap().requirements;
            for own in &report.reused_requirements {
                assert!(!affected.contains(own), "{own} depends on {what}");
            }
            assert!(!report.reused_requirements.is_empty(), "{what}");
        }
    }
}

#[test]
fn all_named_parts_have_to_be_there() {
    let of: [(&str, &[&str]); 9] = [
        ("seated", &["lid", "base"]),
        ("pressed", &["plug", "lid"]),
        ("stopped", &["lid", "base", "roof"]),
        ("glued", &["lid", "plug"]),
        ("swept", &["base", "lid", "plug", "roof"]),
        ("screwed", &["cover", "post", "base", "roof"]),
        ("light", &["lid"]),
        ("whole", &["base", "lid"]),
        ("running", &["ledge", "roof"]),
    ];
    for (name, all) in of {
        for missing in all {
            let mut own = parts();
            own.parts.retain(|part| part.name != key(missing));
            own.requirements.retain(|own| own.name == key(name));
            assert!(
                ParametricModel::new(key("assembly"), own).is_err(),
                "{name} without {missing}"
            );
        }
    }
}

#[test]
fn motions_and_plays_that_make_no_sense() {
    let pair = |a, b| [key(a), key(b)];
    let joined = |motion, pressed| AssemblyCheck::Joined {
        motion: Box::new(motion),
        pressed,
    };
    assert!(
        with(joined(
            sweep(),
            vec![pair("lid", "plug"), pair("base", "roof")]
        ))
        .is_ok()
    );
    refuse(joined(sweep(), vec![pair("lid", "lid")]));
    refuse(joined(sweep(), vec![pair("lid", "cover")]));
    refuse(joined(
        sweep(),
        vec![pair("lid", "plug"), pair("plug", "lid")],
    ));
    // the sweep says already how deep these may be in each other
    refuse(joined(sweep(), vec![pair("lid", "base")]));
    let nested = MotionCheck::Assembly(Box::new(joined(sweep(), vec![pair("lid", "plug")])));
    refuse(joined(nested, vec![pair("lid", "plug")]));

    let play = |moving: &[&str], obstacles: &[&str], pressed| AssemblyCheck::Play {
        moving: moving.iter().copied().map(key).collect(),
        obstacles: obstacles.iter().copied().map(key).collect(),
        pressed,
        way: Travel::Along(PlannedDirection::Cardinal(CardinalAxis::PosZ)),
        limit: PlayLimit::Free,
    };
    assert!(with(play(&["lid"], &["roof"], vec![pair("lid", "roof")])).is_ok());
    refuse(play(&[], &["roof"], Vec::new()));
    refuse(play(&["lid", "lid"], &["roof"], Vec::new()));
    refuse(play(&["lid"], &["roof", "lid"], Vec::new()));
    refuse(play(&["lid"], &["roof"], vec![pair("lid", "base")]));
    refuse(play(&["lid"], &["roof"], vec![pair("roof", "lid")]));
}

#[test]
fn sizes_of_the_wrong_kind_and_solids_that_nest_too_deep() {
    let degrees = || Formula::degrees(5.);
    let between = || [key("lid"), key("base")];
    refuse(AssemblyCheck::Held {
        between: [key("lid"), key("lid")],
        fit: HeldFit::Seat,
    });
    for (overlap, within) in [(degrees(), mm(0.1)), (mm(0.2), degrees())] {
        let fit = HeldFit::Press { overlap, within };
        refuse(AssemblyCheck::Held {
            between: between(),
            fit,
        });
    }
    refuse(AssemblyCheck::MassAtMost {
        part: key("lid"),
        limit: mm(3.),
        density: mm(1.),
    });
    let mut screwed = install();
    screwed.screw.length = degrees();
    refuse(AssemblyCheck::Fastener(Box::new(screwed)));
    let mut loose = install();
    loose.stack.clear();
    refuse(AssemblyCheck::Fastener(Box::new(loose)));
    let mut doubled = install();
    doubled.around.push(key("cover"));
    refuse(AssemblyCheck::Fastener(Box::new(doubled)));
    refuse(nozzle(NozzleTest::Relief {
        depth: degrees(),
        face: PlannedPrintedFace::Up,
    }));

    refuse(AssemblyCheck::Solids(Vec::new()));
    let mut compare = fixture::journal_is_whole();
    // a volume is not a length
    compare.right = SolidMeasure::Size(mm(1.));
    refuse(AssemblyCheck::Solids(vec![compare.clone()]));
    let mut deep = SolidTerm::Part(key("base"));
    for _ in 0..40 {
        deep = SolidTerm::Common(Box::new([deep, SolidTerm::Part(key("base"))]));
    }
    compare.left = SolidMeasure::High(deep, BoxAxis::Z);
    refuse(AssemblyCheck::Solids(vec![compare]));
}

#[test]
fn teeth_are_whole_and_belong_to_single_gears() {
    let mesh = |teeth| AssemblyCheck::Mesh {
        mesh: PlannedMesh::new([fixture::gear(teeth), fixture::gear(30.)]).unwrap(),
        measure: MeshMeasure::Contact,
        limit: Limit::AtLeast,
        size: Formula::number(1.),
    };
    assert!(with(mesh(18.)).is_ok());
    refuse(mesh(18.5));
    refuse(mesh(1.));

    let sun = PlannedGear {
        kind: PlannedGearKind::Planetary {
            train: PlannedTrain {
                sun_teeth: Formula::number(12.),
                planet_teeth: Formula::number(12.),
                planets: Formula::number(3.),
                sun_shift: Formula::number(0.),
                planet_shift: Formula::number(0.),
                gives_way: Default::default(),
            },
            member: PlannedTrainMember::Sun,
        },
        ..fixture::gear(12.)
    };
    assert!(PlannedMesh::new([sun, fixture::gear(30.)]).is_none());
}
