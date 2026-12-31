//! Parts that end with motions, sizes that share a name, and what a whole model loses

use feruscad_files::parametric::{Operand, PlannedPrintSettings, PlannedProfile2d, PlannedSolid};

use super::*;
use feruscad_exchange::{
    FusionExpression, FusionParameter, FusionReference, Transfer, write_fusion,
};

fn moved(name: &str, by: PlannedTransform) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work: Work::Move(by),
        origin: StepOrigin::Authored,
    }
}

fn disc(radius: Formula, near: f64) -> PlannedSketch {
    circle([mm(0.), mm(0.)], [near, 0.], radius)
}

/// The sizes of a file as a reader of the format finds them, and how many joints it has
pub(super) fn stored(file: &FusionAssembly) -> (Vec<FusionParameter>, usize) {
    let inputs = Inputs::new("own.f3d", &file.export.bytes);
    let session = Exchange::open(inputs, Limits::default()).unwrap();
    let history = session.inspect().fusion_history.as_ref().unwrap();
    (history.parameters.clone(), history.joints.len())
}

/// The words of the only size with a name
pub(super) fn equation(all: &[FusionParameter], name: &str) -> String {
    let named = all.iter().filter(|own| own.name.as_deref() == Some(name));
    let named: Vec<_> = named.collect();
    let [own] = named.as_slice() else {
        panic!("{name} is there {} times", named.len());
    };
    match &own.expression {
        FusionExpression::Literal { value, unit } => format!("{value} {unit}"),
        FusionExpression::Formula {
            text, references, ..
        } => {
            let words = references.iter().enumerate();
            words.fold(text.clone(), |text, (place, of)| {
                let FusionReference::Parameter(id) = of else {
                    panic!("{name} follows another file");
                };
                let of = all.iter().find(|own| own.id == *id).unwrap();
                text.replace(&format!("${place}"), of.name.as_deref().unwrap())
            })
        }
        other => panic!("{name} is {other:?}"),
    }
}

/// The parts that keep a model from being written, with the reasons of each
fn refused(model: &ParametricModel, mode: HistoryMode) -> Vec<(String, Vec<Transfer>)> {
    match write_fusion_assembly(&model.rebuild().unwrap(), mode) {
        Err(why @ FusionExportError::AssemblyRefused(_)) => {
            let words = why.to_string();
            let FusionExportError::AssemblyRefused(parts) = why else {
                unreachable!()
            };
            let parts = parts.into_iter().map(|own| {
                assert!(words.contains(own.part.as_str()), "{words}");
                (own.part.to_string(), own.reasons)
            });
            parts.collect()
        }
        other => panic!("{other:?}"),
    }
}

/// Compares the bodies where they stand. A part whose last motions became its place stands elsewhere
/// in the file than in the model
fn assert_same_bodies(label: &str, found: &[FusionOccurrence], wanted: &Rebuilt) {
    assert_eq!(found.len(), wanted.placed().len(), "{label}");
    for (own, placed) in found.iter().zip(wanted.placed()) {
        assert_eq!(own.name, placed.name, "{label}");
        let solid = wanted.solid(&placed.name).unwrap().unwrap();
        let label = format!("{label}, {}", own.name);
        assert_same_solid(&label, &own.solid, &solid, FACETS);
    }
}

fn assert_bodies_follow(label: &str, model: &ParametricModel, file: &FusionAssembly, edit: Edit) {
    let (sample, (name, value, unit)) = (label, edit);
    let edited = model.with_parameter(&key(name), unit(value)).unwrap();
    let label = format!("{label}, {name} = {value}");
    let found = file.edited(name, value);
    let found = found.unwrap_or_else(|why| panic!("{label}: {why}"));
    let fresh = edited.rebuild().unwrap();
    assert_same_bodies(&label, &found, &fresh);
    let places: Vec<_> = found.iter().map(|own| own.place).collect();
    expect(sample, file, Some(edit), &fresh, (&places, FACETS));
}

/// Two discs with steps and sizes of the same names, which move in themselves
fn twins() -> ParametricModel {
    let tall = || of("floor") * 2.;
    let low = part(
        "low",
        pad("base", disc(of("wide") / 2. + mm(1.), 0.), tall()),
        vec![moved("up", shift(mm(0.), mm(0.), of("lift")))],
        None,
    );
    let high = part(
        "high",
        pad("base", disc(of("wide") / 3., 0.), of("floor") + mm(2.)),
        vec![
            moved("out", shift(of("wide"), mm(0.), mm(0.))),
            moved("around", turn(CardinalAxis::PosZ, of("spin") * 4.)),
            moved("up", shift(mm(0.), mm(0.), of("lift") * 2.)),
        ],
        None,
    );
    model(
        "twins",
        &[
            ("wide", mm(24.)),
            ("floor", mm(3.)),
            ("lift", mm(5.)),
            ("spin", degrees(20.)),
        ],
        vec![low, high],
    )
}

#[test]
fn parts_that_move_in_themselves_need_no_joint() {
    let model = twins();
    let now = model.rebuild().unwrap();
    let file = write_fusion_assembly(&now, HistoryMode::Strict).unwrap();
    save("twins", &file, &now);
    assert_eq!(file.export.editability, EditableHistory);
    assert_eq!(file.components().collect::<Vec<_>>(), ["low", "high"]);
    assert_eq!(stored(&file).1, 0);
    let edits: [Edit; 5] = [
        ("wide", 33., mm),
        ("floor", 4., mm),
        ("lift", 9., mm),
        ("spin", 35., degrees),
        ("spin", 200., degrees),
    ];
    for edit in edits {
        assert_follows("twins", &model, &file, edit, FACETS);
        let (name, value, _) = edit;
        for own in file.edited(name, value).unwrap() {
            assert_eq!(off(own.place, Placement::STILL), 0., "{}", own.name);
        }
    }
}

#[test]
fn equal_names_of_sizes_stay_with_their_parts() {
    let model = twins();
    let file = write_fusion_assembly(&model.rebuild().unwrap(), HistoryMode::Strict).unwrap();
    let (sizes, _) = stored(&file);
    assert_eq!(equation(&sizes, "low_base_radius"), "wide / 2 + 1[mm]");
    assert_eq!(equation(&sizes, "high_base_radius"), "wide / 3");

    let names: Vec<String> = sizes
        .iter()
        .filter_map(|own| own.name.as_deref().map(str::to_ascii_lowercase))
        .collect();
    let mut once = names.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), names.len(), "{names:?}");
    let floors: Vec<_> = names.iter().filter(|own| own.contains("floor")).collect();
    assert_eq!(floors, ["floor_value"], "the reserved name changes once");
    assert_eq!(equation(&sizes, "floor_value"), "3 mm");
    let renamed = file.export.transfers.iter();
    let renamed = renamed.filter(|own| own.reason == "renamed_reserved_parameter");
    assert_eq!(renamed.count(), 1);
}

#[test]
fn a_model_reports_each_loss_once() {
    let mut parts = twins().parts().to_vec();
    parts[1].print_settings = Some(PlannedPrintSettings {
        brim: Some(mm(4.)),
        ..Default::default()
    });
    let parameters = twins().parameters().clone();
    let labels = ["Short", "Long"].map(String::from).to_vec();
    let check = Check::Clearance {
        between: [key("low"), key("high")],
        gap: mm(1.),
        within: mm(100.),
        pulled: None,
    };
    let limit = Check::Formula {
        left: of("wide"),
        limit: Limit::AtLeast,
        right: mm(10.),
    };
    let requirements =
        [("apart", check), ("wide_enough", limit)].map(|(name, check)| PlannedRequirement {
            name: key(name),
            purpose: Purpose::Functional,
            reason: "they have to turn".into(),
            check,
        });
    let own = ModelParts {
        parameters: parameters.with_choice(key("size"), labels, "Long").unwrap(),
        parts,
        requirements: requirements.to_vec(),
        ..Default::default()
    };
    let model = ParametricModel::new(key("twins"), own).unwrap();
    let file = write_fusion_assembly(&model.rebuild().unwrap(), HistoryMode::Strict).unwrap();
    let all = &file.export.transfers;
    for wrong in [
        "other_definition",
        "local_definition_only",
        "not_used_by_part",
    ] {
        assert!(all.iter().all(|own| own.reason != wrong), "{wrong}");
    }
    for (item, property, reason) in [
        ("size", "choice", "choice_selector"),
        ("high", "print", "print_settings"),
        ("wide", "parameter", "driving_parameter"),
    ] {
        let same = |own: &&Transfer| own.item == item && own.property == property;
        let found: Vec<_> = all.iter().filter(same).collect();
        assert_eq!(found.len(), 1, "{item}: {found:?}");
        assert_eq!(found[0].reason, reason);
    }
    for name in ["apart", "wide_enough"] {
        let found = all
            .iter()
            .filter(|own| own.item == name)
            .collect::<Vec<_>>();
        assert_eq!(found.len(), 1, "{name}: {found:?}");
        assert_eq!(found[0].outcome, Outcome::Invalidated);
    }
    for step in ["low/base", "high/base"] {
        assert!(
            all.iter()
                .any(|own| own.item == step && own.reason == "resolved_feature"),
            "{step}"
        );
    }
}

/// A headless screw that is made upright, and set into the side of something at a named angle
fn screw(name: &str, angle: Formula) -> PlannedPart {
    let socket = PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(PlannedProfile2d::RegularPolygon {
            center: [mm(0.), mm(0.)],
            radius: of("key_size") / 3_f64.sqrt(),
            sides: number(6.),
            rotation: degrees(0.),
        })),
        vec![],
    );
    part(
        name,
        pad("shank", disc(mm(2.), 0.), of("shank_length")),
        vec![
            PlannedFeature {
                name: key("socket"),
                work: Work::Pocket {
                    on: Support::Face(FaceName::feature("shank").end()),
                    sketch: socket.unwrap(),
                    depth: Depth::Blind(mm(2.)),
                },
                origin: StepOrigin::Authored,
            },
            moved("lay", turn(CardinalAxis::PosX, degrees(90.))),
            moved("around", turn(CardinalAxis::PosZ, angle)),
            moved("up", shift(mm(0.), mm(0.), of("height") / 2.)),
        ],
        None,
    )
}

fn set_screws() -> ParametricModel {
    let hub = part(
        "hub",
        pad("body", disc(mm(3.), 0.), of("height")),
        vec![],
        None,
    );
    model(
        "hub",
        &[
            ("height", mm(12.)),
            ("shank_length", mm(9.)),
            ("key_size", mm(2.)),
            ("screw_angle", degrees(35.)),
        ],
        vec![
            hub,
            screw("first", of("screw_angle")),
            screw("second", of("screw_angle") + degrees(120.)),
        ],
    )
}

#[test]
fn a_socket_screw_turns_with_its_named_angle() {
    let model = set_screws();
    let now = model.rebuild().unwrap();
    // no sketch can lean with an angle around such a socket, so the file of the part alone fails
    let alone = write_fusion(&now, &key("first"), HistoryMode::Strict);
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) = alone else {
        panic!("the sketch of the socket followed the turn");
    };
    assert!(
        reasons
            .iter()
            .any(|own| own.item == "socket" && own.reason == "stored_body"),
        "{reasons:?}"
    );

    let file = written("set-screws", &now, 2, 2);
    assert_eq!(file.components().collect::<Vec<_>>(), ["hub", "first"]);
    let lifted = file.export.transfers.iter();
    let lifted = lifted.filter(|own| own.reason == "motions_as_placement");
    assert_eq!(
        lifted.map(|own| own.item.as_str()).collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_same_bodies("set-screws", &file.edited("height", 12.).unwrap(), &now);
    let edits: [Edit; 6] = [
        ("screw_angle", 80., degrees),
        ("screw_angle", -50., degrees),
        ("screw_angle", 400., degrees),
        ("height", 20., mm),
        ("shank_length", 6., mm),
        ("key_size", 2.5, mm),
    ];
    for edit in edits {
        assert_bodies_follow("set-screws", &model, &file, edit);
    }
    // the axis of the upright screw points to the angle that the model names, a quarter turn on
    let turned = file.edited("screw_angle", 80.).unwrap();
    let [_, _, along, at] = turned[1].place.map().columns();
    let (sin, cos) = feruscad_trig::sin_cos(80_f64.to_radians());
    assert!(along.distance_to(v3(sin, -cos, 0.)) < 1e-9, "{along:?}");
    assert!(at.distance_to(v3(0., 0., 6.)) < 1e-9, "{at:?}");
}

#[test]
fn a_motion_around_a_kernel_recipe_is_its_place() {
    let peg = peg("peg", None).single_body().unwrap().clone();
    let stock = PlannedSolid::stock(Operand::Construction(Box::new(peg)));
    let out = stock
        .moved(turn(CardinalAxis::PosX, of("tilt")))
        .moved(shift(mm(0.), of("far"), mm(0.)));
    let own = PlannedPart::from_steps(key("peg"), key("shape"), out, vec![]);
    let sizes = [("tilt", degrees(25.)), ("far", mm(12.))];
    let model = model("kernel", &sizes, vec![own]);
    let now = model.rebuild().unwrap();
    let alone = write_fusion(&now, &key("peg"), HistoryMode::Strict);
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) = alone else {
        panic!("a kernel recipe has no steps, and strict mode took {alone:?}");
    };
    assert!(!reasons.is_empty());
    let file = written("kernel", &now, 1, 1);
    for edit in [("tilt", 70., degrees as fn(f64) -> _), ("far", -4., mm)] {
        assert_bodies_follow("kernel", &model, &file, edit);
    }
}

#[test]
fn strict_mode_names_every_part_that_it_refuses() {
    let gimbal = PlannedTransform::Compose(vec![
        turn(CardinalAxis::PosX, of("screw_angle")),
        turn(CardinalAxis::PosZ, of("screw_angle")),
    ]);
    let mut leaning = screw("leaning", of("screw_angle"));
    let body = leaning.single_body_mut().unwrap();
    body.then.insert(
        2,
        moved("lean", turn(CardinalAxis::PosX, of("screw_angle"))),
    );
    let mut bought = hardware();
    bought.place = None;
    let mut model = set_screws();
    for more in [bought, peg("loose", Some(gimbal)), leaning] {
        model = with_part(&model, more);
    }

    let strict = refused(&model, HistoryMode::Strict);
    let names: Vec<_> = strict.iter().map(|own| own.0.as_str()).collect();
    assert_eq!(names, ["hardware", "leaning", "loose"]);
    let has = |of: usize, item: &str, reason: &str| {
        let mut reasons = strict[of].1.iter();
        assert!(
            reasons.any(|own| own.item == item && own.reason == reason),
            "{:?}",
            strict[of]
        );
    };
    has(0, "bought", "imported_body");
    has(1, "socket", "stored_body");
    has(2, "loose", "fixed_placement");

    let kept = write_fusion_assembly(&model.rebuild().unwrap(), HistoryMode::AllowFixed).unwrap();
    assert_eq!(kept.export.editability, CheckedIntermediateSolid);
    assert_eq!(kept.components().count(), 5);
}

#[test]
fn a_lifted_component_keeps_its_divisor_limit() {
    let parts = set_screws().parts().to_vec();
    let sizes = [
        ("height", mm(12.)),
        ("spacing", mm(3.)),
        ("shank_length", mm(9.) * (mm(3.) / of("spacing"))),
        ("key_size", mm(2.)),
        ("screw_angle", degrees(35.)),
    ];
    let limit = PlannedRequirement {
        name: key("minimum"),
        purpose: Purpose::Functional,
        reason: "minimum spacing".into(),
        check: Check::Formula {
            left: of("spacing"),
            limit: Limit::GreaterOrEqual,
            right: mm(2.),
        },
    };
    let free = model("unbounded", &sizes, parts.clone());
    let losses = refused(&free, HistoryMode::Strict);
    assert!(losses.iter().any(|(_, reasons)| reasons.iter().any(|loss| {
        loss.consequence
            .as_deref()
            .is_some_and(|s| s.contains("divides by spacing"))
    })));
    let bounded = model_with("bounded", &sizes, parts, vec![limit]);
    let file = written("bounded_fasteners", &bounded.rebuild().unwrap(), 2, 2);
    assert_bodies_follow("bounded_fasteners", &bounded, &file, ("spacing", 4., mm));
}
