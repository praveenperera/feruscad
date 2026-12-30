//! Steps on a face, which follow what made the face and nothing that is as high now

use super::*;
use crate::{FusionExportError, write_fusion};
use feruscad_files::parametric::{PatternLayout, PatternOp, PlannedPattern, PlannedShape};
use feruscad_kernel::{Direction, FaceName, Surface};

/// A circle around a fixed place
fn disc(x: f64, y: f64, radius: f64) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(x, y),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(x),
            y: mm(y),
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(radius),
        },
        vec![],
    )
    .unwrap()
}

fn boss(name: &str, x: f64, height: Formula) -> PlannedFeature {
    let tool = Operand::Prism {
        on: PlannedPlane::xy(),
        sketch: disc(x, 0., 6.),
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

/// A pin of 2 mm on a face
fn pin(name: &str, on: FaceName, x: f64) -> PlannedFeature {
    step(
        name,
        Work::Pad {
            on: Support::Face(on),
            sketch: disc(x, 0., 3.),
            height: mm(2.),
        },
    )
}

fn plate(then: Vec<PlannedFeature>, sizes: Vec<(&str, Formula)>) -> ParametricModel {
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch: square(60.),
            height: mm(4.),
            origin: StepOrigin::Authored,
        },
    };
    part(first, then, sizes)
}

fn assert_same(label: &str, model: &ParametricModel, name: &str, values: &[f64]) {
    super::assert_near(label, model, (name, values), 1e-3);
}

#[test]
fn a_step_stays_on_its_own_one_of_two_equal_bosses() {
    let end = |name: &str| FaceName::feature(name).end();
    let model = plate(
        vec![
            boss("left", -15., of("h1")),
            boss("right", 15., of("h2")),
            pin("on_left", end("left"), -15.),
            pin("on_right", end("right"), 15.),
        ],
        vec![("h1", mm(10.)), ("h2", mm(10.))],
    );
    assert_same("left", &model, "h1", &[10., 15., 7.]);
    assert_same("right", &model, "h2", &[10., 15., 7.]);

    // only the left boss and its pin go up
    let [_, before] = after(&model, "h1", 10.);
    let [_, file] = after(&model, "h1", 15.);
    let area = |radius: f64| std::f64::consts::PI * radius * radius;
    let grown = file.volume() - before.volume();
    let wanted = area(6.) * 5.;
    assert!((grown - wanted).abs() < wanted * 4e-3, "{grown}");
    let is_in = |x: f64, z: f64| file.contains(v3(x, 0., z));
    assert!(is_in(-15., 16.9) && !is_in(-15., 17.1));
    assert!(is_in(15., 11.9) && !is_in(15., 12.1));

    let rebuilt = edited(&model, "h1", 15.).rebuild().unwrap();
    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, crate::FusionEditability::EditableHistory);
}

/// The names of the flat faces of a solid that look straight up
fn upward(solid: &Solid) -> Vec<FaceName> {
    facing(solid, Direction::Z)
}

fn facing(solid: &Solid, way: Direction) -> Vec<FaceName> {
    let topology = solid.topology().unwrap();
    let mut names = Vec::new();
    for face in topology.faces() {
        if let Surface::Flat { outward, .. } = face.surface()
            && outward.vector().dot(way.vector()) > 1. - 1e-9
        {
            names.extend(topology.names_of(face).unwrap());
        }
    }
    names
}

fn built(model: &ParametricModel) -> Solid {
    let rebuilt = model.rebuild().unwrap();
    Solid::clone(&rebuilt.parts()[0].single_body().unwrap().solid)
}

/// An outline from `a` to `f`, or the same one the other way
fn stepped(is_backwards: bool) -> PlannedLoop {
    let mut names = ["a", "b", "c", "d", "e", "f"].map(key).to_vec();
    if is_backwards {
        names.reverse();
        PlannedLoop::UnorientedPolygon(names)
    } else {
        PlannedLoop::Polygon(names)
    }
}

#[test]
fn walls_of_a_turned_sketch_have_the_names_of_the_source() {
    for side in [1., -1.] {
        for is_backwards in [false, true] {
            // counterclockwise on either side of the axis
            let mut corners = vec![
                ("a", 0., mm(0.)),
                ("b", 14., mm(0.)),
                ("c", 14., of("low")),
                ("d", 8., of("low")),
                ("e", 8., of("high")),
                ("f", 0., of("high")),
            ];
            if side < 0. {
                let mut names: Vec<_> = corners.iter().map(|own| own.0).collect();
                names.reverse();
                for (own, name) in corners.iter_mut().zip(names) {
                    own.0 = name;
                }
            }
            let points = corners.iter().map(|(name, ..)| PlannedPoint {
                name: key(name),
                near: v2(0., 0.),
            });
            let rules = corners.iter().map(|(name, x, y)| PlannedRule::At {
                point: key(name),
                x: mm(x * side),
                y: y.clone(),
            });
            let outline = stepped(is_backwards);
            let sketch =
                PlannedSketch::new(points.collect(), rules.collect(), outline, vec![]).unwrap();
            let first = || FirstFeature {
                name: key("stock"),
                work: FirstWork::Shape(PlannedShape::Revolve {
                    on: PlannedPlane::facing(
                        [0.; 3].map(mm),
                        PlannedDirection::Vector([0., -1., 0.].map(mm)),
                    ),
                    sketch: sketch.clone(),
                    axis_origin: [mm(0.), mm(0.)],
                    axis_dir: [0., 1.].map(Formula::number),
                    angle: Formula::degrees(360.),
                }),
            };
            let sizes = || vec![("low", mm(6.)), ("high", mm(11.))];
            let bare = part(first(), vec![], sizes());
            let names = upward(&built(&bare));
            assert_eq!(names.len(), 2, "{names:?}");
            for name in names {
                let label = format!("{side} {is_backwards} {name}");
                // the pin is in the middle of the ledge or of the top
                let is_ledge = built(&bare).named_surface(&name).is_ok_and(
                    |own| matches!(own, Surface::Flat { through, .. } if through.z < 7.),
                );
                let x = if is_ledge { 11. } else { 0. };
                let own = step(
                    "pin",
                    Work::Pad {
                        on: Support::Face(name),
                        sketch: disc(x, 0., 2.),
                        height: mm(8.),
                    },
                );
                let model = part(first(), vec![own], sizes());
                assert_same(&label, &model, "low", &[6., 4.]);
                assert_same(&label, &model, "high", &[14.]);
            }
        }
    }
}

#[test]
fn a_pin_stands_on_the_only_post_of_a_pattern() {
    let layout = PatternLayout::Ring {
        count: Formula::number(1.),
        radius: mm(18.),
        start_angle: Formula::degrees(0.),
        step_angle: Formula::degrees(120.),
    };
    let post = Operand::Prism {
        on: PlannedPlane::xy_offset(mm(3.)),
        sketch: circle(5.),
        height: of("tall"),
    };
    let posts = step(
        "posts",
        Work::Pattern(PlannedPattern::new(layout, PatternOp::Join(post))),
    );
    let on = FaceName::feature("posts").end();
    let model = plate(
        vec![boss("boss", -5., of("other")), posts, pin("pin", on, 18.)],
        vec![("tall", mm(8.)), ("other", mm(11.))],
    );
    assert_same("post", &model, "tall", &[8., 12.]);
    assert_same("boss", &model, "other", &[7., 15.]);
}

#[test]
fn a_face_that_only_shares_a_height_is_refused() {
    // the side of the plate is up after the turn, just as high as the boss
    let turned = step(
        "turned",
        Work::Move(PlannedTransform::RotateAxis {
            axis: CardinalAxis::PosX,
            angle: Formula::degrees(90.),
        }),
    );
    let sizes = vec![("tall", mm(30.))];
    let then = vec![turned, boss("boss", 0., of("tall"))];
    let bare = plate(then.clone(), sizes.clone());
    let wall = upward(&built(&bare));
    let wall = wall.into_iter().find(|own| own.feature_name() == "stock");
    let wall = wall.expect("the wall is a face of its own");
    let mut then = then;
    then.push(pin("pin", wall, 20.));
    let rebuilt = plate(then, sizes).rebuild().unwrap();
    let why = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap_err();
    let FusionExportError::StrictHistoryRefused { reasons, .. } = why else {
        panic!("{why:?}")
    };
    let mut details = reasons.iter().filter_map(|own| own.consequence.as_deref());
    assert!(details.any(|own| own.contains("level cap of an earlier feature")));
}

#[test]
fn a_bar_that_tilts_has_the_names_of_the_source_at_its_ends() {
    // such a bar is drawn from its end, so its ends are level faces while the file grows
    let first = || slab([of("away"), mm(-6.)], mm(-4.));
    let sizes = || vec![("away", mm(2.)), ("angle", Formula::degrees(0.))];
    let bare = part(first(), vec![], sizes());
    for way in [Direction::X, Direction::X.reversed()] {
        let [end] = &facing(&built(&bare), way)[..] else {
            panic!("the bar has one face to each side")
        };
        let steps = vec![
            pin("pin", end.clone(), 0.),
            spun(CardinalAxis::PosX, of("angle")),
        ];
        let model = part(first(), steps, sizes());
        assert_same("away", &model, "away", &[2., 9., -3.]);
        assert_same("angle", &model, "angle", &[0., 40., -75.]);
    }
}
