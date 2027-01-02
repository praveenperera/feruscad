//! Checks of finished assemblies: what they accept, what an edit does to them, and what they find

#[path = "checks_extra/mod.rs"]
mod fixture;

use std::collections::BTreeSet;

use feruscad_files::parametric::*;
use feruscad_units::Dimension;
use fixture::{
    checks, edited, grip, install, key, mm, model, needs, nozzle, of, pad, parts, quantity,
    rectangle, sweep,
};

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

/// Why the only check of a model does not hold. Empty if it does
fn failure(own: ModelParts, check: AssemblyCheck) -> String {
    let requirements = vec![needs("own", check)];
    let model = ParametricModel::new(
        key("assembly"),
        ModelParts {
            requirements,
            ..own
        },
    );
    match status_of(&model.unwrap().rebuild().unwrap(), "own") {
        Status::Measured => String::new(),
        Status::Failed { reason, .. } => reason,
        other => panic!("{other:?}"),
    }
}

fn grams(value: f64) -> Formula {
    Formula::fixed(quantity(value * 1e-6, Dimension::MASS))
}

/// A part named "pair" of two slabs of 16 x 16 x 10 mm, which share a half of each
fn doubled(reference: bool) -> ModelParts {
    let slab = |name: &str, z| pad(name, rectangle(100., mm(16.), None), mm(10.), mm(z));
    let bodies = vec![slab("low", 0.), slab("high", 5.)];
    let mut part = PlannedPart::new_bodies(key("pair"), bodies).unwrap();
    part.reference = reference;
    let mut own = parts();
    own.parts.push(part);
    own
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
        "seated", "pressed", "stopped", "roomy", "locked", "free", "glued", "deep", "swept",
    ];
    let expected: [(&str, &[&str]); 15] = [
        ("lift", &placed_lid),
        ("overlap", &["pressed", "glued", "swept"]),
        ("plug_height", &["pressed", "glued", "swept"]),
        ("room", &["swept"]),
        ("seam", &["met", "screwed"]),
        ("bore", &["met", "screwed", "spaced"]),
        ("wall", &["screwed", "spaced"]),
        ("sink", &["whole"]),
        ("backlash", &["toothed", "paired", "running"]),
        ("stroke", &["drawn"]),
        ("relief", &["raised"]),
        ("pitch", &["grippy"]),
        ("slack", &["glued"]),
        ("apart", &["spaced"]),
        ("give", &["deep"]),
    ];
    for (size, all) in expected {
        let affected = model.affected_by(&key(size)).unwrap().requirements;
        let mut wanted: BTreeSet<Key> = all.iter().copied().map(key).collect();
        if size == "lift" {
            // these measure the lid as well
            wanted.extend(["light", "whole", "spaced"].map(key));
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
    let of: [(&str, &[&str]); 11] = [
        ("seated", &["lid", "base"]),
        ("pressed", &["plug", "lid"]),
        ("stopped", &["lid", "base", "roof"]),
        ("glued", &["lid", "plug"]),
        ("deep", &["lid", "roof"]),
        ("swept", &["base", "lid", "plug", "roof"]),
        ("screwed", &["cover", "post", "base", "roof"]),
        ("spaced", &["base", "lid", "roof"]),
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
        deeper_than: None,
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
            member: PlannedTrainMember::Sun { bore: None },
        },
        ..fixture::gear(12.)
    };
    assert!(PlannedMesh::new([sun, fixture::gear(30.)]).is_none());
}

#[test]
fn a_seat_needs_a_part_that_nobody_prints() {
    let seats = |a, b| AssemblyCheck::Held {
        between: [key(a), key(b)],
        fit: HeldFit::Seat,
    };
    assert!(with(seats("lid", "base")).is_ok());
    assert!(with(seats("base", "lid")).is_ok());
    refuse(seats("lid", "plug"));

    // an occurrence has the role of its part, whatever its own name is
    let placed = |name, part| Occurrence {
        name: key(name),
        part: key(part),
        place: feruscad_kernel::Placement::STILL,
        is_held: true,
    };
    let with_places = |a, b| {
        ParametricModel::new(
            key("assembly"),
            ModelParts {
                occurrences: vec![
                    placed("first", "lid"),
                    placed("base", "plug"),
                    placed("third", "base"),
                ],
                requirements: vec![needs("own", seats(a, b))],
                ..parts()
            },
        )
    };
    assert!(with_places("first", "third").is_ok());
    assert!(with_places("first", "base").is_err());
}

#[test]
fn a_mesh_follows_the_rules_of_its_gears() {
    let contact = |gears| AssemblyCheck::Mesh {
        mesh: PlannedMesh::new(gears).unwrap(),
        measure: MeshMeasure::Contact,
        limit: Limit::AtLeast,
        size: Formula::number(1.),
    };
    let leaning = |teeth, hand, lean: fn(Formula, _) -> PlannedLean, thickness| {
        let own = fixture::gear(teeth);
        PlannedGear {
            thickness: mm(thickness),
            tooth: PlannedTooth {
                lean: lean(Formula::degrees(20.), hand),
                ..own.tooth
            },
            ..own
        }
    };
    let turning = |by, hand| PlannedLean::Herringbone { by, hand };
    let helical = |by, hand| PlannedLean::Helical { by, hand };
    let pair = |lean: fn(Formula, _) -> PlannedLean, thickness| {
        [
            leaning(18., feruscad_kernel::GearHand::Left, lean, 6.),
            leaning(30., feruscad_kernel::GearHand::Right, lean, thickness),
        ]
    };
    assert_eq!(failure(parts(), contact(pair(turning, 6.))), "");
    let told = failure(parts(), contact(pair(turning, 8.)));
    assert!(told.contains("as thick"), "{told}");
    assert_eq!(failure(parts(), contact(pair(helical, 8.))), "");

    let few = |undercut| {
        let own = fixture::gear(10.);
        PlannedGear {
            tooth: PlannedTooth {
                undercut,
                ..own.tooth
            },
            ..own
        }
    };
    let told = failure(
        parts(),
        contact([few(PlannedUndercut::Refused), fixture::gear(30.)]),
    );
    assert!(told.contains("lose a part of the flanks"), "{told}");
    let told = failure(
        parts(),
        contact([fixture::gear(30.), few(PlannedUndercut::Refused)]),
    );
    assert!(told.contains("lose a part of the flanks"), "{told}");
    let allowed = contact([few(PlannedUndercut::Allowed), fixture::gear(30.)]);
    assert_eq!(failure(parts(), allowed), "");

    let raised = PlannedGear {
        on: PlannedPlane::xy_offset(mm(1.)),
        ..fixture::gear(18.)
    };
    assert!(PlannedMesh::new([raised, fixture::gear(30.)]).is_none());
}

#[test]
fn a_mass_counts_what_the_bodies_of_a_reference_share_once() {
    let light = |limit| AssemblyCheck::MassAtMost {
        part: key("pair"),
        limit: grams(limit),
        density: Formula::fixed(quantity(1e-9, Dimension::DENSITY)),
    };
    // 16 x 16 x 15 mm as one, and 16 x 16 x 10 mm twice
    let (whole, sum) = (3.84, 5.12);
    for (reference, mass) in [(true, whole), (false, sum)] {
        assert_eq!(failure(doubled(reference), light(mass + 0.01)), "");
        let told = failure(doubled(reference), light(mass - 0.01));
        assert!(told.contains("weighs"), "{told}");
    }

    let relieved = |relief| {
        let mut own = doubled(false);
        let settings = PlannedPrintSettings {
            first_layer_relief: Some(mm(relief)),
            ..PlannedPrintSettings::default()
        };
        own.parts.last_mut().unwrap().print_settings = Some(settings);
        own
    };
    // what the relief takes away only helps
    assert_eq!(failure(relieved(0.2), light(sum + 0.01)), "");
    let told = failure(relieved(0.2), light(sum - 0.01));
    assert!(told.contains("nobody can tell"), "{told}");
    let told = failure(relieved(0.), light(sum - 0.01));
    assert!(told.contains("are allowed"), "{told}");
}

#[test]
fn a_part_of_two_bodies_measures_the_sum_of_their_volumes() {
    let pair = || SolidTerm::Part(key("pair"));
    let volume = |own: f64| Formula::fixed(quantity(own, Dimension::VOLUME));
    let is = |left, limit, right| {
        let right = SolidMeasure::Size(right);
        AssemblyCheck::Solids(vec![SolidCompare { left, limit, right }])
    };
    let sum = is(
        SolidMeasure::Volume(pair()),
        Limit::GreaterOrEqual,
        volume(5119.),
    );
    assert_eq!(failure(doubled(false), sum), "");
    let high = is(
        SolidMeasure::High(pair(), BoxAxis::Z),
        Limit::Equal,
        mm(15.),
    );
    assert_eq!(failure(doubled(false), high), "");
    // whatever moves is one solid first, and what the bodies share counts once in it
    let shift = PlannedTransform::Translate([mm(1.), mm(0.), mm(0.)]);
    let moved = SolidTerm::Moved(Box::new(pair()), shift);
    let moved = is(
        SolidMeasure::Volume(moved),
        Limit::LessOrEqual,
        volume(3841.),
    );
    assert_eq!(failure(doubled(false), moved), "");
}

#[test]
fn play_looks_at_its_limit_and_its_axis_first() {
    let turn = |x, limit| AssemblyCheck::Play {
        moving: vec![key("lid")],
        obstacles: vec![key("plug")],
        pressed: vec![[key("lid"), key("plug")]],
        way: Travel::Around(
            [mm(x), mm(0.), mm(0.)],
            PlannedDirection::Cardinal(CardinalAxis::PosZ),
        ),
        limit,
        deeper_than: None,
    };
    let at_most = |own| PlayLimit::AtMost(Formula::degrees(own));
    assert_eq!(failure(parts(), turn(0., at_most(1.))), "");
    let told = failure(parts(), turn(0., at_most(360.)));
    assert!(told.contains("0 to 360 degrees"), "{told}");
    assert_eq!(failure(parts(), turn(-1e6, at_most(1.))), "");
    let told = failure(parts(), turn(-1.1e6, at_most(1.)));
    assert!(told.contains("more than 1 km away"), "{told}");
}

#[test]
fn a_stop_is_as_deep_as_it_has_to_be_or_tells_why_not() {
    let play = |pressed: &[[&str; 2]], limit, give| AssemblyCheck::Play {
        moving: vec![key("lid")],
        obstacles: vec![key("roof"), key("plug")],
        pressed: pressed.iter().map(|own| own.map(key)).collect(),
        way: Travel::Along(PlannedDirection::Cardinal(CardinalAxis::PosZ)),
        limit,
        deeper_than: Some(give),
    };
    let at_most = || PlayLimit::AtMost(mm(20.));
    let told = failure(parts(), play(&[["lid", "plug"]], at_most(), mm(1.)));
    assert!(told.contains("a press fit holds them"), "{told}");
    let told = failure(parts(), play(&[], at_most(), mm(10.)));
    assert!(told.contains("no stop is known to be deeper"), "{told}");
    for limit in [PlayLimit::Free, PlayLimit::AtLeast(mm(1.))] {
        refuse(play(&[], limit, mm(1.)));
    }
    for give in [mm(0.), mm(-1.), Formula::degrees(1.)] {
        refuse(play(&[], at_most(), give));
    }
}

#[test]
fn a_clearance_of_all_parts_names_the_pair_that_breaks_it() {
    let spaced = |members: &[&str], least, touching: &[[&str; 2]]| AssemblyCheck::ClearanceAll {
        members: members.iter().copied().map(key).collect(),
        tools: vec![],
        least,
        touching: touching.iter().map(|own| own.map(key)).collect(),
    };
    let all = ["base", "lid", "roof"];
    let lid_on_base = [["base", "lid"]];
    assert_eq!(failure(parts(), spaced(&all, mm(15.), &lid_on_base)), "");
    let told = failure(parts(), spaced(&all, mm(15.1), &lid_on_base));
    assert!(told.contains("lid and roof are only 15 mm apart"), "{told}");
    let told = failure(parts(), spaced(&all, mm(1.), &[]));
    assert!(told.contains("base and lid"), "{told}");
    // the plug is 0.2 mm deep in the lid, and no pair may overlap
    let pressed = ["lid", "plug"];
    let told = failure(parts(), spaced(&pressed, mm(0.), &[pressed]));
    assert!(told.contains("lid and plug share"), "{told}");
    let told = failure(parts(), spaced(&all, mm(-1.), &lid_on_base));
    assert!(told.contains("no clearance"), "{told}");
    assert_eq!(failure(parts(), spaced(&["base"], mm(1.), &[])), "");

    let with_tools = |least, tools: &[(&str, f64)], touching: &[[&str; 2]]| {
        let tool = |&(name, z): &(&str, f64)| pad(name, rectangle(0., mm(2.), None), mm(2.), mm(z));
        let AssemblyCheck::ClearanceAll { members, .. } = spaced(&["base"], mm(1.), &[]) else {
            unreachable!()
        };
        AssemblyCheck::ClearanceAll {
            members,
            tools: tools.iter().map(tool).collect(),
            least,
            touching: touching.iter().map(|own| own.map(key)).collect(),
        }
    };
    let far = [("key", 100.), ("driver", 110.)];
    assert_eq!(failure(parts(), with_tools(mm(8.), &far, &[])), "");
    let told = failure(parts(), with_tools(mm(8.1), &far, &[]));
    assert!(told.contains("key and driver are only 8 mm"), "{told}");
    let near = [("key", 100.), ("driver", 102.)];
    let told = failure(parts(), with_tools(mm(1.), &near, &[]));
    assert!(told.contains("key and driver"), "{told}");
    let bound = [["key", "driver"]];
    assert_eq!(failure(parts(), with_tools(mm(1.), &near, &bound)), "");
    refuse(with_tools(mm(1.), &[("base", 100.)], &[]));
    refuse(with_tools(mm(1.), &[("key", 100.), ("key", 110.)], &[]));
    refuse(with_tools(mm(1.), &far, &[["key", "lid"]]));

    refuse(spaced(&[], mm(1.), &[]));
    refuse(spaced(&["base", "base"], mm(1.), &[]));
    refuse(spaced(&["base", "nowhere"], mm(1.), &[]));
    refuse(spaced(&["base", "lid"], mm(1.), &[["base", "roof"]]));
    refuse(spaced(&["base", "lid"], mm(1.), &[["base", "base"]]));
    refuse(spaced(&all, Formula::degrees(1.), &lid_on_base));
}

/// Sizes that only a solid of a check has still make its verdict old
#[test]
fn a_size_within_a_tool_affects_its_check() {
    let body = |name: &str| pad(name, rectangle(0., of("bore"), None), of("wall"), mm(0.));
    let measure = SolidCompare {
        left: SolidMeasure::Volume(SolidTerm::Tool(Box::new(body("gauge")))),
        limit: Limit::AtLeast,
        right: SolidMeasure::Volume(SolidTerm::Part(key("base"))),
    };
    let grip = PlannedGrip {
        blank: body("blank"),
        ..grip()
    };
    let grip = nozzle(NozzleTest::Grip(Box::new(grip)));
    let other = AssemblyCheck::Held {
        between: [key("lid"), key("base")],
        fit: HeldFit::Seat,
    };
    let own = ModelParts {
        requirements: vec![
            needs("gauged", AssemblyCheck::Solids(vec![measure])),
            needs("held", grip),
            needs("other", other),
        ],
        ..parts()
    };
    let model = ParametricModel::new(key("assembly"), own).unwrap();
    // the first one is in a sketch, and the second one is a height
    for size in ["bore", "wall"] {
        let affected = model.affected_by(&key(size)).unwrap().requirements;
        assert_eq!(affected, BTreeSet::from(["gauged", "held"].map(key)));
    }
    let affected = model.affected_by(&key("pitch")).unwrap().requirements;
    assert_eq!(affected, BTreeSet::from([key("held")]));
}

/// The class of the fit between two parts decides whether they can slide on each other at all
#[test]
fn a_slide_follows_the_class_of_its_fit() {
    let pair = |a, b| [key(a), key(b)];
    let printer = Parameters::calibration(0.4, 0.2, 0.2, [-0.1, 0.1, 0.25, 0.4]).unwrap();
    let classes = ["Press", "Sliding"].map(String::from);
    let class = || key("class");
    let mut parameters = Parameters::for_printer(vec![(key("least"), mm(1.))], printer, vec![])
        .unwrap()
        .with_choice(class(), classes.to_vec(), "Sliding")
        .unwrap()
        .with_fit_gap(key("fit"), class())
        .unwrap()
        .with_lookup(
            key("asked"),
            class(),
            classes.map(|own| (own, of("least"))).to_vec(),
        )
        .unwrap();
    let slab = |name: &str, z| pad(name, rectangle(100., mm(16.), None), mm(10.), mm(z));
    let up = [mm(0.), mm(0.), mm(5.)];
    let fit = parameters
        .fit_of(key("fits"), pair("high", "low"), key("fit"), None)
        .unwrap();
    // a fit does not care which of the two comes first
    let slide = parameters
        .keeps_clear(key("slides"), pair("low", "high"), up.clone(), of("asked"))
        .unwrap();
    let other = parameters
        .keeps_clear(key("others"), pair("low", "top"), up, of("asked"))
        .unwrap();
    let parts = [("low", 0.), ("high", 12.), ("top", 40.)]
        .map(|(name, z)| PlannedPart::new_bodies(key(name), vec![slab(name, z)]).unwrap());
    let own = ModelParts {
        parameters,
        parts: parts.to_vec(),
        occurrences: Vec::new(),
        mates: Vec::new(),
        requirements: vec![fit, slide, other],
        outputs: Vec::new(),
    };
    let first = ParametricModel::new(key("pair"), own).unwrap();
    let first = first.rebuild().unwrap();
    assert_eq!(status_of(&first, "slides"), Status::Measured);

    let pressed = first.model().with_choice(&class(), "Press").unwrap();
    let (pressed, _) = pressed.rebuild_from(&first).unwrap();
    let Status::Failed { reason, .. } = status_of(&pressed, "slides") else {
        panic!("the two go as one");
    };
    assert!(reason.contains("are joined"), "{reason}");
    assert_eq!(status_of(&pressed, "others"), Status::Measured);

    let back = pressed.model().with_choice(&class(), "Sliding").unwrap();
    let (back, _) = back.rebuild_from(&pressed).unwrap();
    assert_eq!(status_of(&back, "slides"), Status::Measured);
}

#[test]
fn a_screw_that_no_standard_has_is_refused_before_it_gets_a_size() {
    let sized = |change: fn(&mut PlannedInstall)| {
        let mut own = install();
        own.rules.wall = None;
        change(&mut own);
        SizedScrew::of(&own, &Parameters::default())
    };
    let refused = |change: fn(&mut PlannedInstall)| sized(change).unwrap_err();
    sized(|_| {}).unwrap();
    sized(|own| own.screw.thread = ScrewThread::Length(mm(5.))).unwrap();

    let bolt = |own: &mut PlannedInstall| own.screw.kind = ScrewKind::HexBolt;
    sized(bolt).unwrap();
    assert_eq!(
        refused(|own| {
            own.screw.kind = ScrewKind::HexBolt;
            own.rules.tool = Some(ScrewTool::HexKey);
        }),
        "the head of a bolt has no socket for a hex key"
    );
    assert_eq!(
        refused(|own| own.rules.tool = Some(ScrewTool::Socket)),
        "a socket turns only the head of a hex bolt"
    );
    for (why, label) in [
        (
            refused(|own| own.screw.thread = ScrewThread::Length(mm(-1.))),
            "thread",
        ),
        (
            refused(|own| own.screw.thread = ScrewThread::Length(mm(0.))),
            "thread",
        ),
        (
            refused(|own| own.rules.tool = Some(ScrewTool::Round(mm(-4.)))),
            "tool",
        ),
        (
            refused(|own| {
                own.hold = ScrewHold::Anchor {
                    hole: mm(4.),
                    depth: mm(0.),
                };
            }),
            "anchor depth",
        ),
    ] {
        assert!(
            why.starts_with(&format!("the {label} of the screw")),
            "{why}"
        );
    }
}
