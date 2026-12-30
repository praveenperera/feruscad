//! Changes a size of a written recipe, as an edit in Fusion does, and compares the result with a
//! rebuild of the source that has the same change

use super::super::build::states;
use super::super::formula::{Formula as Equation, Kind};
use super::super::recipe::{Recipe, Stated, Step};
use super::{Translated, translate};
use feruscad_files::parametric::{
    Boolean, Depth, FirstFeature, FirstWork, Formula, Key, ModelParts, Operand, Parameters,
    ParametricModel, PlannedDirection, PlannedDrillHead, PlannedFeature, PlannedLoop, PlannedPart,
    PlannedPlane, PlannedPoint, PlannedRule, PlannedSketch, StepOrigin, Support, Work,
};
use feruscad_kernel::{Solid, Tolerance, v2};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

/// A square around the origin
fn square(side: f64) -> PlannedSketch {
    let half = side / 2.;
    let corners = [
        ("a", -half, -half),
        ("b", half, -half),
        ("c", half, half),
        ("d", -half, half),
    ];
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
                y: mm(y),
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
    let sizes = sizes.iter().map(|&(name, value)| (key(name), mm(value)));
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy_offset(from),
            sketch: square(60.),
            height: Formula::of(&key("thick")),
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

fn written(model: &ParametricModel) -> Recipe {
    let rebuilt = model.rebuild().unwrap();
    let built = rebuilt.parts()[0].single_body().unwrap();
    let plan = model.parts()[0].single_body().unwrap();
    let Translated { recipe, .. } = translate(model, plan, built, 0).unwrap();
    recipe
}

/// The recipe with another value for one size, and all others computed again
fn changed(recipe: &Recipe, name: &str, value: f64) -> Recipe {
    let mut now = Recipe::default();
    let mut is_known = false;
    for (id, size) in recipe.sizes() {
        let formula = if size.name() == name {
            is_known = true;
            Equation::amount(value, Kind::Length).unwrap()
        } else {
            size.formula().clone()
        };
        assert_eq!(now.add_size(size.name(), formula).unwrap(), id);
    }
    assert!(is_known, "the file has no size {name}");
    let stated = |now: &Recipe, own: &Option<Stated>, kind| {
        let own = own.as_ref();
        own.map(|own| now.stated(own.formula().clone(), kind).unwrap())
    };
    for step in recipe.steps() {
        match step {
            Step::Sketch(id) => {
                assert_eq!(now.sketch(recipe.sketch_of(*id).clone()).unwrap(), *id);
            }
            Step::Extrude {
                body,
                sketch,
                start,
                height,
            } => {
                let start = stated(&now, start, Kind::Length);
                assert_eq!(now.extrude(*sketch, start, *height).unwrap(), *body);
            }
            Step::Pocket {
                body,
                sketch,
                start,
                depth,
                lean,
            } => {
                let start = stated(&now, start, Kind::Length);
                let lean = stated(&now, lean, Kind::Angle);
                now.pocket(*body, *sketch, start, *depth, lean).unwrap();
            }
            Step::Hole {
                body,
                sketch,
                center,
                diameter,
            } => now.hole(*body, *sketch, *center, *diameter).unwrap(),
            Step::Combine { body, tool, op } => now.combine(*body, *tool, *op).unwrap(),
            Step::Fillet { .. } | Step::Chamfer { .. } | Step::Move { .. } => {
                unreachable!("no test here has {step:?}")
            }
        }
    }
    now
}

/// The solid of the source and that of the file after one size changed in both
fn after(model: &ParametricModel, name: &str, value: f64) -> [Solid; 2] {
    let recipe = changed(&written(model), name, value);
    let mut left = recipe.bodies().filter(|&body| !recipe.is_used_up(body));
    let (Some(body), None) = (left.next(), left.next()) else {
        panic!("one body has to be left");
    };
    let shapes = states(&recipe, Tolerance::STANDARD).unwrap();
    let file = shapes.states().last().unwrap()[body.index()].clone();
    let source = model.with_parameter(&key(name), mm(value)).unwrap();
    let source = source.rebuild().unwrap();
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
    let drill = Depth::Drill {
        depth: None,
        head: PlannedDrillHead::Plain,
    };
    for (label, sketch, depth, open) in [
        ("round", circle(4.), Depth::Through, BORE),
        ("square", square(8.), Depth::Through, 64.),
        ("drill", circle(4.), drill, BORE),
    ] {
        // a pad that grows through the top of the base
        let on = PlannedPlane::xy_offset(mm(20.));
        let grown = pocket(on, sketch.clone(), depth.clone());
        let of = |name| Formula::of(&key(name));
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
fn drills_pass_a_plate_that_sinks_below_the_ground() {
    let depth = Depth::Drill {
        depth: None,
        head: PlannedDrillHead::Plain,
    };
    let of = |name| Formula::of(&key(name));
    let on = PlannedPlane::xy_offset(of("lift") + of("thick"));
    let model = plate(
        of("lift") - mm(5.),
        &[("lift", 9.), ("thick", 6.)],
        vec![pocket(on, circle(4.), depth)],
    );
    assert_follows("sunk", &model, "lift", 1., (AREA - BORE) * 6.);
}
