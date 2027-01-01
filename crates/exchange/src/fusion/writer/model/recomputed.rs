//! Changes a size of a written recipe, as an edit in Fusion does, and compares the result with a
//! rebuild of the source that has the same change

mod axial;
mod gears;
mod lofts;
mod outlines;
mod rings;
mod rounds;
mod signs;
mod threads;
mod worms;

use super::super::assembly::replay;
use super::super::formula::Kind;
use super::super::recipe::{Recipe, Step};
use super::{Translated, translate, with_through_drills};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, Check, Depth, FirstFeature, FirstWork, Formula, HistoryMode, Key, Limit,
    ModelParts, Operand, Parameters, ParametricModel, PlannedDirection, PlannedDrillHead,
    PlannedFeature, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint, PlannedRequirement,
    PlannedRule, PlannedSketch, PlannedTransform, Purpose, StepOrigin, Support, Work,
};
use feruscad_kernel::{Solid, v2};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn plain_drill() -> Depth {
    Depth::Drill {
        depth: None,
        head: PlannedDrillHead::Plain,
    }
}

/// A square around the origin
fn square(side: f64) -> PlannedSketch {
    strip(side, mm(side / 2.))
}

/// A rectangle around the origin with a driven half of its size along y, which is near that of a square
fn strip(side: f64, deep: Formula) -> PlannedSketch {
    let half = side / 2.;
    let corners = [
        ("a", -half, -half),
        ("b", half, -half),
        ("c", half, half),
        ("d", -half, half),
    ];
    let along_y = |y: f64| if y < 0. { -deep.clone() } else { deep.clone() };
    PlannedSketch::new(
        corners
            .map(|(name, x, y)| PlannedPoint {
                name: key(name),
                near: v2(x, y),
            })
            .to_vec(),
        corners
            .map(|(name, x, y)| PlannedRule::At {
                point: key(name),
                x: mm(x),
                y: along_y(y),
            })
            .to_vec(),
        PlannedLoop::Polygon(corners.map(|own| key(own.0)).to_vec()),
        vec![],
    )
    .unwrap()
}

fn circle(radius: f64) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(radius),
        },
        vec![],
    )
    .unwrap()
}

fn step(name: &str, work: Work) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work,
        origin: StepOrigin::Authored,
    }
}

fn joined(name: &str, from: Formula, height: Formula) -> PlannedFeature {
    let tool = Operand::Prism {
        on: PlannedPlane::xy_offset(from),
        sketch: square(20.),
        height,
    };
    step(
        name,
        Work::Boolean {
            op: Boolean::Join,
            tool,
        },
    )
}

fn pocket(on: PlannedPlane, sketch: PlannedSketch, depth: Depth) -> PlannedFeature {
    step(
        "opening",
        Work::Pocket {
            on: Support::Plane(on),
            sketch,
            depth,
        },
    )
}

fn plate(from: Formula, sizes: &[(&str, f64)], then: Vec<PlannedFeature>) -> ParametricModel {
    grown(square(60.), from, sizes, then)
}

fn grown(
    sketch: PlannedSketch,
    from: Formula,
    sizes: &[(&str, f64)],
    then: Vec<PlannedFeature>,
) -> ParametricModel {
    let sizes = sizes.iter().map(|&(name, value)| (key(name), mm(value)));
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy_offset(from),
            sketch,
            height: of("thick"),
            origin: StepOrigin::Authored,
        },
    };
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(sizes.collect()).unwrap(),
            parts: vec![PlannedPart::single(key("part"), first, then)],
            ..Default::default()
        },
    )
    .unwrap()
}

/// The recipe that an export of the model writes
fn written(model: &ParametricModel) -> Recipe {
    let rebuilt = model.rebuild().unwrap();
    let (cuts, built) = rebuilt.extrusions(&key("part")).unwrap();
    let source = model.parts()[0].single_body().unwrap();
    let plan = with_through_drills(&cuts, source);
    let Translated { recipe, .. } = translate(model, source, &plan, &built, 0).unwrap();
    recipe
}

/// The recipe with another value for one size, and all others computed again
fn changed(recipe: &Recipe, name: &str, value: f64) -> Recipe {
    assert!(recipe.find(name).is_some(), "the file has no size {name}");
    replay::changed(recipe, name, value).unwrap()
}

/// The source with another value for a size
fn edited(model: &ParametricModel, name: &str, value: f64) -> ParametricModel {
    let recipe = written(model);
    let id = recipe.parameter(name).expect("the file has the parameter");
    let value = match recipe.named(id).kind() {
        Kind::Length => mm(value),
        Kind::Angle => Formula::degrees(value),
        Kind::Number => Formula::number(value),
    };
    model.with_parameter(&key(name), value).unwrap()
}

/// The solid of the source and that of the file after one size changed in both
fn after(model: &ParametricModel, name: &str, value: f64) -> [Solid; 2] {
    let now = written(model);
    let id = now.parameter(name).expect("the file has the parameter");
    let recipe = changed(&now, now.named(id).name(), value);
    let file = replay::solid(&recipe).unwrap_or_else(|why| panic!("{name} = {value}: {why:?}"));
    let source = edited(model, name, value).rebuild().unwrap();
    let source = Solid::clone(&source.parts()[0].single_body().unwrap().solid);
    [source, file]
}

fn assert_follows(label: &str, model: &ParametricModel, name: &str, value: f64, volume: f64) {
    for (own, solid) in ["source", "file"].iter().zip(after(model, name, value)) {
        let found = solid.volume();
        assert!(
            (found - volume).abs() < volume * 1e-4,
            "{label}, {own}: {found} and not {volume}"
        );
    }
}

const AREA: f64 = 60. * 60.;
const BORE: f64 = std::f64::consts::PI * 16.;

#[test]
fn through_pockets_keep_the_material_behind_their_plane() {
    for (label, sketch, open) in [("round", circle(4.), BORE), ("square", square(8.), 64.)] {
        let on = PlannedPlane::xy_offset(mm(8.));
        let model = plate(
            mm(0.),
            &[("thick", 6.)],
            vec![pocket(on, sketch, Depth::Through)],
        );
        assert_follows(label, &model, "thick", 7., (AREA - open) * 7.);
        assert_follows(label, &model, "thick", 12., AREA * 12. - open * 8.);
    }
}

#[test]
fn through_cuts_pass_a_pad_that_outgrows_the_base() {
    let square_area = 400.;
    for (label, sketch, depth, open) in [
        ("round", circle(4.), Depth::Through, BORE),
        ("square", square(8.), Depth::Through, 64.),
        ("drill", circle(4.), plain_drill(), BORE),
    ] {
        // a pad that grows through the top of the base
        let on = PlannedPlane::xy_offset(mm(20.));
        let grown = pocket(on, sketch.clone(), depth.clone());
        let up = plate(
            mm(0.),
            &[("thick", 10.), ("tall", 6.)],
            vec![joined("boss", mm(2.), of("tall")), grown],
        );
        let wanted = AREA * 10. + square_area * 4. - open * 14.;
        assert_follows(&format!("{label} up"), &up, "tall", 12., wanted);
        // a pad that sinks through the bottom of the base, and below the ground
        for (way, normal) in [("down", 1.), ("from below", -1.)] {
            let on = PlannedPlane::facing(
                [mm(0.), mm(0.), mm(normal * 20.)],
                PlannedDirection::Vector([mm(0.), mm(0.), mm(normal)]),
            );
            let down = plate(
                mm(0.),
                &[("thick", 10.), ("foot", 4.)],
                vec![
                    joined("post", of("foot") - mm(1.), mm(6.)),
                    pocket(on, sketch.clone(), depth.clone()),
                ],
            );
            let wanted = AREA * 10. + square_area * 0.5 - open * 10.5;
            assert_follows(&format!("{label} {way}"), &down, "foot", 0.5, wanted);
        }
    }
}

#[test]
fn native_holes_report_only_the_limits_that_keep_the_plate_above_ground() {
    let bounds = || {
        vec![
            (of("margin"), Limit::GreaterOrEqual, mm(0.)),
            (of("margin"), Limit::LessOrEqual, mm(8.)),
        ]
    };
    let plate = |from, limits, opening| {
        let first = FirstFeature {
            name: key("stock"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy_offset(from),
                sketch: square(60.),
                height: mm(6.),
                origin: StepOrigin::Authored,
            },
        };
        limited((first, vec![opening]), vec![("margin", mm(2.))], limits)
    };
    let drill = || pocket(PlannedPlane::xy_offset(mm(20.)), circle(4.), plain_drill());
    let check = |model: &ParametricModel, native: bool, edits: &[f64]| {
        let recipe = written(model);
        let hole = recipe.steps().any(|step| matches!(step, Step::Hole { .. }));
        let cut = recipe.steps().any(|step| {
            matches!(
                step,
                Step::Raised {
                    op: Boolean::Cut,
                    ..
                }
            )
        });
        assert_eq!((hole, cut), (native, !native));
        assert_same("drilled plate", model, "margin", edits);
        let rebuilt = model.rebuild().unwrap();
        let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
        file.transfers
            .into_iter()
            .filter(|own| own.reason == "source_limits")
            .collect::<Vec<_>>()
    };

    let signed = plate(mm(10.) - of("margin"), bounds(), drill());
    assert_eq!(check(&signed, true, &[0., 8.]).len(), 1);
    let drilled = plate(of("margin"), bounds(), drill());
    let notes = check(&drilled, true, &[0., 8.]);
    let [note] = notes.as_slice() else {
        panic!("expected one source limit, got {notes:?}");
    };
    assert_eq!(note.item, "margin");
    assert_eq!(note.property, "equation");
    assert_eq!(note.origin, crate::Origin::Inferred);
    assert_eq!(note.outcome, crate::Outcome::Translated);
    assert_eq!(
        note.consequence.as_deref(),
        Some(
            "The equations rely on a limit of the source: stock at or above ground for the Hole was established using the declared range 0 mm <= margin <= 8 mm"
        )
    );
    assert_eq!(note.remedy, None);

    let through = step(
        "opening",
        Work::Pocket {
            on: Support::Face(feruscad_kernel::FaceName::feature("stock").end()),
            sketch: circle(4.),
            depth: Depth::Through,
        },
    );
    let pocketed = plate(of("margin"), bounds(), through);
    let limits = check(&pocketed, true, &[0., 8.]);
    assert_eq!(limits.len(), 1);
    assert_eq!(limits[0].item, note.item);
    assert_eq!(limits[0].consequence, note.consequence);

    let free = plate(of("margin"), vec![], drill());
    assert!(check(&free, false, &[-5., 8.]).is_empty());
    let clamped = plate(of("margin").max(mm(0.)) + mm(1.), bounds(), drill());
    assert!(check(&clamped, true, &[0., 8.]).is_empty());
}

#[test]
fn drills_pass_a_plate_that_sinks_below_the_ground() {
    let on = PlannedPlane::xy_offset(of("lift") + of("thick"));
    let model = plate(
        of("lift") - mm(5.),
        &[("lift", 9.), ("thick", 6.)],
        vec![pocket(on, circle(4.), plain_drill())],
    );
    assert_follows("sunk", &model, "lift", 1., (AREA - BORE) * 6.);
}

#[test]
fn drills_go_on_through_stock_that_grows_past_their_mouth() {
    let on = || PlannedPlane::xy_offset(mm(8.));
    let sizes = [("thick", 6.)];
    let model = plate(
        mm(0.),
        &sizes,
        vec![pocket(on(), circle(4.), plain_drill())],
    );
    assert_follows("grounded", &model, "thick", 12., (AREA - BORE) * 12.);
    // the level of the stock follows a size, so the drill is no native hole
    let model = plate(
        of("lift") - mm(5.),
        &[("thick", 6.), ("lift", 5.)],
        vec![pocket(on(), circle(4.), plain_drill())],
    );
    assert_follows("raised", &model, "lift", 11., (AREA - BORE) * 6.);
    assert_follows("sunk", &model, "lift", 1., (AREA - BORE) * 6.);
}

fn turned(degrees: f64, [y, z]: [f64; 2]) -> PlannedFeature {
    let turn = PlannedTransform::RotateAxis {
        axis: CardinalAxis::PosX,
        angle: Formula::degrees(degrees),
    };
    let shift = PlannedTransform::Translate([0., y, z].map(mm));
    step(
        "turned",
        Work::Move(PlannedTransform::Compose(vec![turn, shift])),
    )
}

#[test]
fn drills_pass_bodies_that_stand_on_a_side() {
    let drill = || pocket(PlannedPlane::xy(), circle(4.), plain_drill());
    let is_hole = |model: &ParametricModel| {
        let recipe = written(model);
        recipe.steps().any(|step| matches!(step, Step::Hole { .. }))
    };
    let fixed = plate(
        mm(0.),
        &[("thick", 30.)],
        vec![turned(90., [10., 40.]), drill()],
    );
    assert!(is_hole(&fixed));
    assert_follows("fixed", &fixed, "thick", 40., AREA * 40. - BORE * 60.);
    // its lower side goes below the ground
    let driven = grown(
        strip(60., of("half")),
        mm(0.),
        &[("thick", 30.), ("half", 30.)],
        vec![turned(90., [10., 40.]), drill()],
    );
    assert!(!is_hole(&driven));
    let wanted = 60. * 100. * 30. - BORE * 100.;
    assert_follows("driven", &driven, "half", 50., wanted);
    let round = grown(
        circle(30.),
        mm(0.),
        &[("thick", 30.)],
        vec![turned(-90., [-10., 40.]), drill()],
    );
    assert!(is_hole(&round));
}

#[test]
fn drills_pass_tilted_bodies() {
    let drill = pocket(PlannedPlane::xy(), circle(4.), plain_drill());
    let tilted = plate(
        mm(0.),
        &[("thick", 10.)],
        vec![turned(30., [10., 40.]), drill],
    );
    let steep = 0.75_f64.sqrt();
    let wanted = (AREA - BORE / steep) * 14.;
    assert_follows("tilted", &tilted, "thick", 14., wanted);
}

/// Compares places as well as the volume, for the value now and for others, and writes a file for
/// each value
fn assert_same(label: &str, model: &ParametricModel, name: &str, values: &[f64]) {
    assert_near(label, model, (name, values), 1e-4);
}

/// The same for bodies whose facets start at another angle, which moves their volume by a part
fn assert_near(label: &str, model: &ParametricModel, (name, values): (&str, &[f64]), part: f64) {
    for &value in values {
        let [source, file] = after(model, name, value);
        let (a, b) = (source.volume(), file.volume());
        assert!(
            (a - b).abs() < a * part,
            "{label}, {name} = {value}: volume {b} and not {a}"
        );
        let far = source.centroid().distance_to(file.centroid());
        assert!(
            far < part.max(1e-3),
            "{label}, {name} = {value}: center off by {far}"
        );
        let both = source.intersect(&file).unwrap().volume();
        assert!(
            (a - both).abs() < a * part,
            "{label}, {name} = {value}: only {both} of {a} is shared"
        );
        let rebuilt = edited(model, name, value).rebuild().unwrap();
        let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict);
        let file = file.unwrap_or_else(|why| panic!("{label}, {name} = {value}: {why:?}"));
        assert_eq!(file.editability, crate::FusionEditability::EditableHistory);
    }
}

/// A block with sizes that names cannot mix up, off the origin
fn slab(place: [Formula; 2], from: Formula) -> FirstFeature {
    let corners = [
        ("a", 0., 0.),
        ("b", 30., 0.),
        ("c", 30., 12.),
        ("d", 0., 12.),
    ];
    let [left, front] = place;
    let sketch = PlannedSketch::new(
        corners
            .map(|(name, x, y)| PlannedPoint {
                name: key(name),
                near: v2(x + 7., y + 3.),
            })
            .to_vec(),
        corners
            .map(|(name, x, y)| PlannedRule::Coordinates {
                point: key(name),
                x: left.clone() + mm(x),
                y: front.clone() + mm(y),
            })
            .to_vec(),
        PlannedLoop::Polygon(corners.map(|own| key(own.0)).to_vec()),
        vec![],
    )
    .unwrap();
    FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy_offset(from),
            sketch,
            height: mm(5.),
            origin: StepOrigin::Authored,
        },
    }
}

fn part(
    first: FirstFeature,
    then: Vec<PlannedFeature>,
    sizes: Vec<(&str, Formula)>,
) -> ParametricModel {
    limited((first, then), sizes, vec![])
}

/// A part whose source refuses sizes that break one of some comparisons
fn limited(
    (first, then): (FirstFeature, Vec<PlannedFeature>),
    sizes: Vec<(&str, Formula)>,
    limits: Vec<(Formula, Limit, Formula)>,
) -> ParametricModel {
    let requirements = limits
        .into_iter()
        .enumerate()
        .map(|(i, (left, limit, right))| PlannedRequirement {
            name: key(&format!("limit_{i}")),
            purpose: Purpose::Functional,
            reason: "the range of an input".into(),
            check: Check::Formula { left, limit, right },
        });
    let sizes = sizes.into_iter().map(|(name, own)| (key(name), own));
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(sizes.collect()).unwrap(),
            parts: vec![PlannedPart::single(key("part"), first, then)],
            requirements: requirements.collect(),
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn offsets_of_zero_go_to_both_sides() {
    let edits = [0., 4., -4., 0.25, -60.];
    let shifted = part(
        slab([of("drop"), mm(3.)], mm(0.)),
        vec![],
        vec![("drop", mm(0.))],
    );
    assert_same("sketch", &shifted, "drop", &edits);
    let lifted = part(
        slab([mm(1.), mm(3.)], of("drop")),
        vec![],
        vec![("drop", mm(0.))],
    );
    assert_same("plane", &lifted, "drop", &edits);
    let by = PlannedTransform::Translate([of("drop"), -of("drop"), of("drop") * 2.]);
    let moved = part(
        slab([mm(1.), mm(3.)], mm(0.)),
        vec![step("gone", Work::Move(by))],
        vec![("drop", mm(0.))],
    );
    assert_same("motion", &moved, "drop", &edits);
}

#[test]
fn places_between_two_sizes_go_to_both_sides() {
    let middle = (of("high") + of("low")) / 2.;
    let model = part(
        slab([middle, mm(3.)], mm(0.)),
        vec![],
        vec![("high", mm(62.)), ("low", mm(-61.))],
    );
    assert_same("high", &model, "high", &[60., 61., 65.]);
    assert_same("low", &model, "low", &[-64., -62., -58.]);
}

#[test]
fn a_place_that_crosses_zero_between_its_sizes_goes_to_both_sides() {
    let aside = (of("width") - mm(11.)).abs() - mm(0.5);
    let model = part(
        slab([aside, mm(3.)], mm(0.)),
        vec![],
        vec![("width", mm(10.))],
    );
    assert_same("dip", &model, "width", &[10., 11., 10.7, 11.5, 13.]);
}

fn spun(axis: CardinalAxis, angle: Formula) -> PlannedFeature {
    step(
        "spun",
        Work::Move(PlannedTransform::RotateAxis { axis, angle }),
    )
}

#[test]
fn rotations_in_the_plane_follow_their_angle() {
    let angles = [0., 35., 90., 135., 180., 250., -80., 400.];
    for axis in [CardinalAxis::PosZ, CardinalAxis::NegZ] {
        let shift = || {
            step(
                "gone",
                Work::Move(PlannedTransform::Translate([of("way"), mm(2.), mm(1.)])),
            )
        };
        let model = part(
            slab([of("way"), mm(3.)], mm(2.)),
            vec![
                shift(),
                spun(axis, of("angle")),
                step("again", shift().work),
                pocket(PlannedPlane::xy_offset(mm(30.)), circle(4.), Depth::Through),
            ],
            vec![("way", mm(0.)), ("angle", Formula::degrees(0.))],
        );
        assert_same("spun", &model, "angle", &angles);
        assert_same("spun", &model, "way", &[-9., 8.]);
    }
}

#[test]
fn turned_sketches_keep_their_relations() {
    let sketch = PlannedSketch::new(
        [
            ("a", 0., 0.),
            ("b", 20., 0.),
            ("c", 20., 10.),
            ("d", 0., 10.),
        ]
        .map(|(name, x, y)| PlannedPoint {
            name: key(name),
            near: v2(x, y),
        })
        .to_vec(),
        vec![
            PlannedRule::At {
                point: key("a"),
                x: mm(0.),
                y: mm(0.),
            },
            PlannedRule::Horizontal {
                a: key("a"),
                b: key("b"),
            },
            PlannedRule::Vertical {
                a: key("b"),
                b: key("c"),
            },
            PlannedRule::Horizontal {
                a: key("c"),
                b: key("d"),
            },
            PlannedRule::Vertical {
                a: key("d"),
                b: key("a"),
            },
            PlannedRule::Distance {
                a: key("a"),
                b: key("b"),
                length: of("wide"),
            },
            PlannedRule::Distance {
                a: key("b"),
                b: key("c"),
                length: mm(10.),
            },
        ],
        PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
        vec![],
    )
    .unwrap();
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height: mm(5.),
            origin: StepOrigin::Authored,
        },
    };
    let model = part(
        first,
        vec![spun(CardinalAxis::PosZ, of("angle") + Formula::degrees(5.))],
        vec![("wide", mm(20.)), ("angle", Formula::degrees(10.))],
    );
    assert_same("relations", &model, "angle", &[10., 40., -30., 80.]);
    assert_same("relations", &model, "wide", &[25., 14.]);
}

/// Fusion takes the `min` of `14 mm * min(a; b)` for minutes, and keeps the old value after every edit
#[test]
fn an_amount_ends_before_a_function() {
    let many = || of("many");
    let least = || Formula::number(1.).min(many() - Formula::number(1.));
    for (label, own, text) in [
        (
            "times",
            mm(20.) + mm(14.) * least(),
            "20 mm + (14 mm) * min(1; many - 1)",
        ),
        (
            "over",
            mm(14.) / many().min(Formula::number(4.)),
            "(14 mm) / min(many; 4)",
        ),
        (
            "in parentheses",
            mm(14.) * (least() + Formula::number(1.)),
            "(14 mm) * (min(1; many - 1) + 1)",
        ),
        (
            "chain",
            of("wide") / mm(1.) * (least() + Formula::number(1.)) * mm(1.),
            "wide / (1 mm) * (min(1; many - 1) + 1) * 1 mm",
        ),
        ("root", mm(14.) * many().sqrt(), "(14 mm) * sqrt(many)"),
        ("size", mm(14.) * many(), "14 mm * many"),
        (
            "last",
            (least() + Formula::number(1.)) * mm(14.),
            "(min(1; many - 1) + 1) * 14 mm",
        ),
    ] {
        let mut first = slab([mm(1.), mm(3.)], mm(0.));
        let FirstWork::Pad { height, .. } = &mut first.work else {
            unreachable!()
        };
        *height = of("tall");
        let sizes = vec![
            ("wide", mm(7.)),
            ("many", Formula::number(3.)),
            ("tall", own),
        ];
        let at_least_one = (many(), Limit::GreaterOrEqual, Formula::number(1.));
        let model = limited((first, vec![]), sizes, vec![at_least_one]);
        let recipe = written(&model);
        assert_eq!(
            recipe.equation(recipe.parameter("tall").unwrap()),
            text,
            "{label}"
        );
        assert_same(label, &model, "many", &[2., 3., 6.]);
    }
}

/// The name of a parameter that Fusion reads as a unit gets another one, in the definition and in
/// all formulas
#[test]
fn a_parameter_with_the_name_of_a_unit_gets_another_one() {
    let mut first = slab([mm(1.), mm(3.)], mm(0.));
    let FirstWork::Pad { height, .. } = &mut first.work else {
        unreachable!()
    };
    *height = of("foot") / 2. + of("dam");
    let model = part(first, vec![], vec![("foot", mm(8.)), ("dam", mm(3.))]);
    let recipe = written(&model);
    let name = |source| recipe.named(recipe.parameter(source).unwrap()).name();
    assert_eq!([name("foot"), name("dam")], ["foot_value", "dam_value"]);
    assert_same("foot", &model, "foot", &[5., 8., 12.]);
}

#[test]
fn equations_follow_reserved_names_and_functions() {
    let height = |own: Formula| {
        let mut first = slab([mm(1.), mm(3.)], mm(0.));
        let FirstWork::Pad { height, .. } = &mut first.work else {
            unreachable!()
        };
        *height = own;
        first
    };
    let model = part(
        height(of("floor") + of("floor_value")),
        vec![],
        vec![("floor", mm(4.)), ("floor_value", of("floor") * 2.)],
    );
    let recipe = written(&model);
    let own = recipe.named(recipe.parameter("floor").unwrap()).name();
    assert_eq!(own, "floor_value_2");
    let other = recipe.parameter("floor_value").unwrap();
    assert_eq!(recipe.equation(other), "floor_value_2 * 2");
    assert_same("reserved", &model, "floor", &[4., 7.]);

    let (a, b) = (of("left"), of("right"));
    for (label, own, text) in [
        ("least", a.clone().min(b.clone()), "min(left; right)"),
        ("most", a.clone().max(b.clone()), "max(left; right)"),
        (
            "root",
            (a.clone() * a.clone() + b.clone() * b.clone()).sqrt(),
            "sqrt((left * left + right * right) / (1 mm * 1 mm)) * 1 mm",
        ),
    ] {
        let model = part(
            height(of("tall")),
            vec![],
            vec![("left", mm(3.)), ("right", mm(4.)), ("tall", own)],
        );
        let recipe = written(&model);
        assert_eq!(recipe.equation(recipe.parameter("tall").unwrap()), text);
        assert_same(label, &model, "left", &[3., 4., 9.]);
    }
}
