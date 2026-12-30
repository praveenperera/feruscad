//! Export, edit and reopen lofts between parallel sections
#![cfg(feature = "fusion")]

use std::f64::consts::TAU;

use feruscad_exchange::{
    Exchange, FusionDimension, FusionDistanceAxis,
    FusionEditability::{CheckedFixedSolid, EditableHistory},
    FusionExport, FusionExportError, FusionExpression, FusionHistory, FusionNode, FusionOperand,
    FusionOperation, FusionParameter, FusionPrincipal, FusionReference, Inputs, Limits, Outcome,
    Policy, Selection, Target, Transfer, write_fusion,
};
use feruscad_files::parametric::{
    Boolean, FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Operand, Parameters,
    ParametricModel, PlannedDirection, PlannedFeature, PlannedLoop, PlannedPart, PlannedPlane,
    PlannedPoint, PlannedProfile2d, PlannedRule, PlannedSection, PlannedShape, PlannedSketch,
    StepOrigin, Work,
};
use feruscad_kernel::trig::{cos, sin};
use feruscad_kernel::{
    Bounds, Drawing, Loop, Plane, PlaneName, Profile, Solid, Tolerance, V2, V3, v2,
};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

/// A loop of straight sides whose corners are all stated, with the values that they have at first
fn polygon(corners: Vec<([Formula; 2], [f64; 2])>) -> PlannedSketch {
    let names: Vec<Key> = (0..corners.len()).map(|n| key(&format!("p{n}"))).collect();
    let (mut points, mut rules) = (Vec::new(), Vec::new());
    for (name, ([x, y], near)) in names.iter().zip(corners) {
        points.push(PlannedPoint {
            name: name.clone(),
            near: v2(near[0], near[1]),
        });
        rules.push(PlannedRule::At {
            point: name.clone(),
            x,
            y,
        });
    }
    PlannedSketch::new(points, rules, PlannedLoop::Polygon(names), vec![]).unwrap()
}

/// Constant corners on a circle, with the first one at an angle in degrees
fn ring(count: usize, radius: f64, first: f64, [x, y]: [f64; 2]) -> PlannedSketch {
    let corners = (0..count).map(|n| {
        let angle = first.to_radians() + TAU * n as f64 / count as f64;
        let at = [x + radius * cos(angle), y + radius * sin(angle)];
        (at.map(mm), at)
    });
    polygon(corners.collect())
}

fn circle(x: f64, radius: f64) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(x, 0.),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(x),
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

/// A square with a driven side, turned by degrees around a place
fn square(side: &str, now: f64, turn: f64, [x, y]: [f64; 2]) -> PlannedSketch {
    let corners = (0..4).map(|n| {
        let angle = (45.0 + turn + 90.0 * f64::from(n)).to_radians();
        let far = 0.5_f64.sqrt();
        let way = [cos(angle) * far, sin(angle) * far];
        let at = [x + way[0] * now, y + way[1] * now];
        ([mm(x) + of(side) * way[0], mm(y) + of(side) * way[1]], at)
    });
    polygon(corners.collect())
}

fn section(on: PlannedPlane, sketch: PlannedSketch) -> PlannedSection {
    PlannedSection { on, sketch }
}

fn at(level: f64) -> PlannedPlane {
    PlannedPlane::xy_offset(mm(level))
}

fn lofted(sections: Vec<PlannedSection>) -> FirstFeature {
    FirstFeature {
        name: key("body"),
        work: FirstWork::Shape(PlannedShape::Loft { sections }),
    }
}

fn model(
    parameters: &[(&str, f64)],
    first: FirstFeature,
    then: Vec<PlannedFeature>,
) -> ParametricModel {
    let parameters = parameters.iter().map(|&(name, own)| (key(name), mm(own)));
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(parameters.collect()).unwrap(),
            parts: vec![PlannedPart::single(key("part"), first, then)],
            ..Default::default()
        },
    )
    .unwrap()
}

/// A square that gets smaller, turns and shifts over three sections
fn tower() -> ParametricModel {
    let upper = PlannedPlane::xy_offset(of("lift") + of("rise"));
    let sections = vec![
        section(PlannedPlane::xy(), square("base", 40., 0., [0., 0.])),
        section(
            PlannedPlane::xy_offset(of("lift")),
            square("middle", 30., 15., [2., 1.]),
        ),
        section(upper, square("top", 20., 30., [5., 3.])),
    ];
    let sizes = [
        ("base", 40.),
        ("middle", 30.),
        ("top", 20.),
        ("lift", 15.),
        ("rise", 25.),
    ];
    model(&sizes, lofted(sections), vec![])
}

/// The area of a square and those of its corners in order
fn corners(side: f64, turn: f64, [x, y]: [f64; 2]) -> [[f64; 2]; 4] {
    std::array::from_fn(|n| {
        let angle = (45.0 + turn + 90.0 * n as f64).to_radians();
        let far = side * 0.5_f64.sqrt();
        [x + far * cos(angle), y + far * sin(angle)]
    })
}

/// The volume between two loops with straight lines between their corners, by Simpson's rule, which
/// is exact for an area that is quadratic in the height
fn between(low: &[[f64; 2]], high: &[[f64; 2]], tall: f64) -> f64 {
    let area = |at: f64| {
        let points: Vec<_> = low.iter().zip(high).collect();
        let points: Vec<[f64; 2]> = points
            .into_iter()
            .map(|(a, b)| [0, 1].map(|i| a[i] + (b[i] - a[i]) * at))
            .collect();
        let next = points.iter().cycle().skip(1);
        let twice = points.iter().zip(next);
        twice.map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum::<f64>() / 2.
    };
    tall * (area(0.) + 4. * area(0.5) + area(1.)) / 6.
}

/// The volume of the tower for the values of its parameters
fn tower_volume(model: &ParametricModel) -> f64 {
    let value = |name: &str| model.parameters().value(&key(name)).unwrap().value;
    let base = corners(value("base"), 0., [0., 0.]);
    let middle = corners(value("middle"), 15., [2., 1.]);
    let top = corners(value("top"), 30., [5., 3.]);
    between(&base, &middle, value("lift")) + between(&middle, &top, value("rise"))
}

fn source(model: &ParametricModel) -> Solid {
    let rebuilt = model.rebuild().unwrap();
    Solid::clone(&rebuilt.parts()[0].single_body().unwrap().solid)
}

fn export(label: &str, model: &ParametricModel) -> FusionExport {
    let out = write_fusion(&model.rebuild().unwrap(), &key("part"), HistoryMode::Strict)
        .unwrap_or_else(|error| panic!("{label}: {error:?}"));
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        let path = std::path::Path::new(&dir).join(format!("{label}.f3d"));
        std::fs::write(path, &out.bytes).unwrap();
    }
    assert_eq!(out.editability, EditableHistory, "{label}");
    out
}

/// The solid that the file holds, read by another program and written as STEP
fn saved(bytes: &[u8]) -> Solid {
    let session = Exchange::open(Inputs::new("part.f3d", bytes), Limits::default()).unwrap();
    let mut step = vec![];
    session
        .plan(
            session.select(Selection::Whole).unwrap(),
            Target::Step,
            Policy::default(),
        )
        .unwrap()
        .execute(&mut step, |_| {})
        .unwrap();
    let decoded = feruscad_files::read_step(&step, Tolerance::new(0.001, 3.).unwrap()).unwrap();
    let mut solids = decoded.solids().unwrap();
    assert_eq!(solids.len(), 1);
    solids.remove(0)
}

fn timeline(out: &FusionExport) -> Vec<&str> {
    let steps = out.transfers.iter();
    steps
        .filter(|own| own.property == "timeline")
        .filter_map(|own| own.consequence.as_deref())
        .collect()
}

fn far(a: Bounds, b: Bounds) -> f64 {
    let apart = |a: V3, b: V3| a.distance_to(b);
    apart(a.low, b.low).max(apart(a.high, b.high))
}

/// Compares solids by their volume, size, faces and how far their surfaces are apart
fn assert_same(label: &str, found: &Solid, wanted: &Solid) {
    let (a, b) = (found.topology().unwrap(), wanted.topology().unwrap());
    assert_eq!(a.faces().len(), b.faces().len(), "{label}: faces");
    assert_eq!(a.edges().len(), b.edges().len(), "{label}: edges");
    let (a, b) = (found.volume(), wanted.volume());
    assert!((a - b).abs() < b * 1e-3, "{label}: {a} and not {b}");
    let (a, b) = (found.bounds(), wanted.bounds());
    assert!(far(a, b) < 1e-3, "{label}: {a:?} and not {b:?}");
    // both follow curved walls with facets, so a corner of one is only near those of the other
    for (own, other) in [(found, wanted), (wanted, found)] {
        let near = other.nearby();
        for &point in own.points().iter() {
            let gap = near.nearest(point).distance_to(point);
            assert!(gap < 0.02, "{label}: {point:?} is {gap} mm off");
        }
    }
}

/// The design of one saved file, whose own formulas say where the corners go after an edit
struct Saved(FusionHistory);

impl Saved {
    fn open(bytes: &[u8]) -> Self {
        let session = Exchange::open(Inputs::new("part.f3d", bytes), Limits::default()).unwrap();
        Self(session.inspect().fusion_history.clone().unwrap())
    }

    fn parameter(&self, id: &str) -> &FusionParameter {
        let mut all = self.0.parameters.iter();
        all.find(|own| own.id == id).unwrap()
    }

    /// The value of a size in mm after an edit
    fn value(&self, id: &str, edit: (&str, f64)) -> f64 {
        let own = self.parameter(id);
        match &own.expression {
            FusionExpression::Literal { value, unit } => {
                assert_eq!(unit, "mm");
                if own.name.as_deref() == Some(edit.0) {
                    edit.1
                } else {
                    *value
                }
            }
            FusionExpression::Formula {
                text, references, ..
            } => {
                let names = references.iter().map(|own| match own {
                    FusionReference::Parameter(id) => self.value(id, edit),
                    other => panic!("a formula names {other:?}"),
                });
                let mut words = Words {
                    text,
                    names: names.collect(),
                };
                let found = words.sum();
                assert!(words.text.is_empty(), "{text} is unread");
                found
            }
            other => panic!("{id} is {other:?}"),
        }
    }

    /// The corners of a sketch in their order. Each lies a size beyond a helper, which has a size of
    /// its own to the origin on its other side
    fn corners(&self, feature: &str, edit: (&str, f64)) -> Vec<V2> {
        let mut sketches = self.0.sketches.iter();
        let sketch = sketches.find(|own| own.owner == feature).unwrap();
        let sizes = sketch.constraints.iter().filter_map(|own| {
            let Some(FusionDimension::Parameter(id)) = &own.dimension else {
                return None;
            };
            let [FusionOperand::Entity(helper), other] = &own.operands[..] else {
                panic!("{:?} are not two points", own.operands);
            };
            Some((
                helper,
                other,
                own.along.as_ref().unwrap(),
                self.value(id, edit),
            ))
        });
        let sizes: Vec<_> = sizes.collect();
        let mut corners: Vec<(&String, Vec<f64>)> = Vec::new();
        for (index, pair) in sizes.chunks(2).enumerate() {
            let [
                (helper, origin, along, back),
                (again, FusionOperand::Entity(corner), too, on),
            ] = pair
            else {
                panic!("a corner has another number of sizes");
            };
            assert_eq!(
                **origin,
                FusionOperand::Frame(FusionPrincipal::Origin),
                "{feature}"
            );
            assert!(helper == again && along == too);
            let wanted = [FusionDistanceAxis::Horizontal, FusionDistanceAxis::Vertical];
            assert_eq!(**along, wanted[index % 2]);
            if index % 2 == 0 {
                corners.push((corner, Vec::new()));
            }
            let (last, at) = corners.last_mut().unwrap();
            assert_eq!(*last, corner);
            at.push(on - back);
        }
        let corners = corners.iter().map(|(_, at)| v2(at[0], at[1]));
        corners.collect()
    }

    /// The level of a sketch, which is the size of the plane that comes before it
    fn level(&self, feature: &str, edit: (&str, f64)) -> f64 {
        let steps = &self.0.timelines[0].steps;
        let place = steps.iter().position(|own| own.feature == feature).unwrap();
        let Some(before) = place.checked_sub(1).map(|own| &steps[own].feature) else {
            return 0.;
        };
        let reads = self.reads(before);
        let [FusionNode::Parameter(id)] = &reads[..] else {
            panic!("{before} is no plane with one size: {reads:?}");
        };
        self.value(id, edit)
    }

    /// The sizes and steps that a step uses
    fn reads(&self, feature: &str) -> Vec<FusionNode> {
        let all = self.0.dependencies.as_ref().unwrap().iter();
        let own = all.filter(|own| own.reader == FusionNode::Feature(feature.into()));
        let own = own.filter(|own| !matches!(own.target, FusionNode::State(_)));
        own.map(|own| own.target.clone()).collect()
    }

    /// Makes each loft of the file between its two sketches and joins them
    fn rebuilt(&self, edit: (&str, f64)) -> Solid {
        let lofts =
            self.0.features.iter().filter(
                |own| matches!(&own.operation, FusionOperation::Typed(kind) if kind == "loft"),
            );
        let spans = lofts.map(|own| {
            let reads = self.reads(&own.id);
            let sheets = reads.iter().map(|own| {
                let FusionNode::Feature(id) = own else {
                    panic!("a loft uses {own:?}");
                };
                let outline = Loop::polygon(&self.corners(id, edit)).unwrap();
                let on = Plane::named(PlaneName::Xy, self.level(id, edit)).unwrap();
                Drawing::from(Profile::new(outline).unwrap()).on(on)
            });
            let sheets: Vec<_> = sheets.collect();
            let [low, high] = &sheets[..] else {
                panic!("a loft has {} sections", sheets.len());
            };
            low.loft(std::slice::from_ref(high), &Default::default())
                .unwrap()
        });
        let spans: Vec<Solid> = spans.collect();
        Solid::join_all(&spans.iter().collect::<Vec<_>>()).unwrap()
    }

    /// Compares this file after an edit with the edited source
    fn assert_replays(&self, label: &str, edited: &ParametricModel, name: &str, value: f64) {
        let (found, wanted) = (self.rebuilt((name, value)), source(edited));
        assert_same(label, &found, &wanted);
        let exact = tower_volume(edited);
        let own = found.volume();
        assert!(
            (own - exact).abs() < exact * 1e-3,
            "{label}: {own} not {exact}"
        );
    }
}

/// A formula of the file from where it is still unread, in mm
struct Words<'a> {
    text: &'a str,
    names: Vec<f64>,
}

impl Words<'_> {
    fn eat(&mut self, word: &str) -> bool {
        let rest = self.text.trim_start().strip_prefix(word);
        if let Some(rest) = rest {
            self.text = rest;
        }
        rest.is_some()
    }

    fn number(&mut self) -> f64 {
        let own = self.text.trim_start();
        let is_part = |own: char| own.is_ascii_digit() || matches!(own, '.' | 'e' | '-');
        let end = own.find(|own| !is_part(own)).unwrap_or(own.len());
        let (number, rest) = own.split_at(end);
        self.text = rest;
        number.parse().unwrap()
    }

    fn sum(&mut self) -> f64 {
        let mut all = self.product();
        loop {
            if self.eat("+") {
                all += self.product();
            } else if self.eat("- ") {
                all -= self.product();
            } else {
                return all;
            }
        }
    }

    fn product(&mut self) -> f64 {
        let mut all = self.part();
        while self.eat("*") {
            all *= self.part();
        }
        all
    }

    fn part(&mut self) -> f64 {
        if self.eat("abs(") {
            let own = self.sum().abs();
            assert!(self.eat(")"));
            own
        } else if self.eat("(") {
            let own = self.sum();
            assert!(self.eat(")"));
            own
        } else if self.eat("$") {
            let index = self.number();
            self.names[index as usize]
        } else {
            let own = self.number();
            self.eat("[mm]");
            own
        }
    }
}

fn check(label: &str, model: &ParametricModel) -> FusionExport {
    let out = export(label, model);
    assert_same(label, &saved(&out.bytes), &source(model));
    out
}

fn refusal(model: &ParametricModel) -> Vec<Transfer> {
    let built = model.rebuild().unwrap();
    match write_fusion(&built, &key("part"), HistoryMode::Strict) {
        Err(FusionExportError::StrictHistoryRefused { reasons, .. }) => reasons,
        other => panic!(
            "expected a refusal and not {:?}",
            other.map(|out| out.editability)
        ),
    }
}

fn assert_refused(model: &ParametricModel, words: &str) {
    let reasons = refusal(model);
    let is_said = |own: &Transfer| {
        let text = own.consequence.as_deref();
        own.outcome == Outcome::Unsupported && text.is_some_and(|text| text.contains(words))
    };
    assert!(reasons.iter().any(is_said), "{reasons:#?}");
}

#[test]
fn a_tower_keeps_a_loft_for_each_two_sections() {
    let model = tower();
    let wanted = tower_volume(&model);
    let own = source(&model).volume();
    assert!((own - wanted).abs() < wanted * 1e-3, "{own} not {wanted}");
    let out = check("tower", &model);
    assert_eq!(
        timeline(&out),
        [
            "Sketch", "Plane", "Sketch", "Plane", "Sketch", "Sketch", "Extrude", "Loft", "Loft"
        ]
    );
}

#[test]
fn a_tower_follows_each_size() {
    for (name, value) in [("lift", 22.), ("rise", 12.), ("top", 14.), ("base", 55.)] {
        let model = tower().with_parameter(&key(name), mm(value)).unwrap();
        check(&format!("tower_{name}"), &model);
    }
}

#[test]
fn one_export_of_a_tower_follows_each_size() {
    let model = tower();
    let once = Saved::open(&export("tower_once", &model).bytes);
    once.assert_replays("tower as saved", &model, "top", 20.);
    for (name, value) in [
        ("lift", 22.),
        ("rise", 12.),
        ("rise", 41.),
        ("top", 14.),
        ("top", 33.),
        ("middle", 24.),
        ("base", 55.),
    ] {
        let model = model.with_parameter(&key(name), mm(value)).unwrap();
        once.assert_replays(&format!("tower with {name} {value}"), &model, name, value);
    }
}

#[test]
fn five_sections_stay_straight_between_neighbors() {
    let radii = [20., 12., 18., 9., 14.];
    let sections = radii.iter().enumerate().map(|(n, &radius)| {
        let shift = [n as f64, -0.5 * n as f64];
        section(at(10. * n as f64), ring(6, radius, 10. * n as f64, shift))
    });
    let model = model(&[], lofted(sections.collect()), vec![]);
    let out = check("five", &model);
    let lofts = timeline(&out).iter().filter(|own| **own == "Loft").count();
    assert_eq!(lofts, 4);
}

#[test]
fn untwisted_sections_have_flat_walls() {
    let sections = vec![
        section(PlannedPlane::xy(), square("base", 40., 0., [0., 0.])),
        section(
            PlannedPlane::xy_offset(of("lift")),
            square("top", 20., 0., [3., 0.]),
        ),
    ];
    let sizes = [("base", 40.), ("top", 20.), ("lift", 15.)];
    let model = model(&sizes, lofted(sections), vec![]);
    check("flat", &model);
    for (name, value) in [("base", 25.), ("top", 40.), ("lift", 3.)] {
        let model = model.with_parameter(&key(name), mm(value)).unwrap();
        check(&format!("flat_{name}"), &model);
    }
}

#[test]
fn driven_regular_polygons_keep_a_loft() {
    let around = |radius: Formula| {
        let own = PlannedProfile2d::RegularPolygon {
            center: [mm(0.), mm(0.)],
            radius,
            sides: Formula::number(6.),
            rotation: Formula::degrees(0.),
        };
        let own = PlannedLoop::Profile2d(Box::new(own));
        PlannedSketch::new(vec![], vec![], own, vec![]).unwrap()
    };
    let sections = vec![
        section(PlannedPlane::xy(), around(of("wide"))),
        section(at(12.), around(of("wide") / 2.)),
        section(at(30.), around(mm(15.))),
    ];
    let model = model(&[("wide", 25.)], lofted(sections), vec![]);
    check("hexagons", &model);
    let model = model.with_parameter(&key("wide"), mm(32.)).unwrap();
    check("hexagons_wide", &model);
}

#[test]
fn a_loft_joins_and_cuts_a_body() {
    let tool = |low: f64, high: f64| {
        Operand::Shape(PlannedShape::Loft {
            sections: vec![
                section(at(low), ring(4, 8., 45., [0., 0.])),
                section(at(high), ring(4, 5., 45., [1., 0.])),
            ],
        })
    };
    for (label, op, low, high) in [
        ("joined", Boolean::Join, 25., 40.),
        ("cut", Boolean::Cut, 20., 35.),
    ] {
        let sections = vec![
            section(PlannedPlane::xy(), ring(4, 30., 45., [0., 0.])),
            section(at(30.), ring(4, 20., 45., [0., 0.])),
        ];
        let then = PlannedFeature {
            name: key("more"),
            work: Work::Boolean {
                op,
                tool: tool(low, high),
            },
            origin: StepOrigin::Authored,
        };
        check(label, &model(&[], lofted(sections), vec![then]));
    }
}

#[test]
fn two_circles_on_one_axis_keep_a_loft() {
    let sections = [(0., 20.), (15., 8.)].map(|(level, r)| section(at(level), circle(3., r)));
    let model = model(&[], lofted(sections.into()), vec![]);
    let own = check("cone", &model);
    assert_eq!(timeline(&own).last(), Some(&"Loft"));
}

#[test]
fn three_circles_are_refused() {
    let sections = [0., 15., 20.].map(|level| section(at(level), circle(3., 20. - level / 2.)));
    assert_refused(
        &model(&[], lofted(sections.into()), vec![]),
        "a loft goes through more than two circles",
    );
}

#[test]
fn circles_beside_each_other_are_refused() {
    let sections = [(0., 0.), (20., 4.)].map(|(level, x)| section(at(level), circle(x, 10.)));
    assert_refused(
        &model(&[], lofted(sections.into()), vec![]),
        "not around one axis",
    );
}

#[test]
fn many_small_edges_are_written() {
    let sections = (0..4).map(|n| {
        let n = f64::from(n);
        section(at(8. * n), ring(128, 30. - 2. * n, n, [0., 0.]))
    });
    check("many", &model(&[], lofted(sections.collect()), vec![]));
}

#[test]
fn another_number_of_edges_is_refused() {
    let sections = vec![
        section(PlannedPlane::xy(), ring(4, 20., 45., [0., 0.])),
        section(at(20.), ring(6, 12., 0., [0., 0.])),
    ];
    assert_refused(
        &model(&[], lofted(sections), vec![]),
        "section 2 of the loft has 6 edges and the first one has 4",
    );
}

#[test]
fn tilted_sections_are_refused() {
    let way = [mm(0.), mm(1.), mm(5.)];
    let tilted = PlannedPlane::facing([0., 0., 25.].map(mm), PlannedDirection::Vector(way));
    let sections = vec![
        section(PlannedPlane::xy(), ring(4, 20., 45., [0., 0.])),
        section(tilted, ring(4, 12., 45., [0., 0.])),
    ];
    assert_refused(
        &model(&[], lofted(sections), vec![]),
        "section 2 of the loft is not parallel to the first one",
    );
}

#[test]
fn a_refused_loft_with_flat_walls_is_stored_as_a_solid() {
    let way = [mm(0.), mm(1.), mm(5.)];
    let tilted = PlannedPlane::facing([0., 0., 25.].map(mm), PlannedDirection::Vector(way));
    let sections = vec![
        section(PlannedPlane::xy(), ring(4, 20., 45., [0., 0.])),
        section(tilted, ring(4, 20., 45., [0., 0.])),
    ];
    let model = model(&[], lofted(sections), vec![]);
    let built = model.rebuild().unwrap();
    let out = write_fusion(&built, &key("part"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedFixedSolid);
    let is_said = |own: &Transfer| {
        let text = own.consequence.as_deref().unwrap_or_default();
        own.item == "body" && text.contains("is not parallel to the first one")
    };
    assert!(out.transfers.iter().any(is_said), "{:#?}", out.transfers);
    assert_same("tilted", &saved(&out.bytes), &source(&model));
}

#[test]
fn holes_and_curved_sides_are_refused() {
    let own = circle(0., 20.);
    let hole = PlannedSketch::new(
        own.points().to_vec(),
        own.rules().to_vec(),
        own.outline().clone(),
        vec![PlannedLoop::Circle {
            center: key("m"),
            radius: mm(5.),
        }],
    )
    .unwrap();
    let sections = vec![
        section(PlannedPlane::xy(), hole.clone()),
        section(at(20.), hole),
    ];
    assert_refused(
        &model(&[], lofted(sections), vec![]),
        "section 1 of the loft has a hole",
    );
}

#[test]
fn too_many_sections_or_edges_are_refused() {
    let sections = (0..33).map(|n| section(at(f64::from(n)), ring(4, 10., 45., [0., 0.])));
    assert_refused(
        &model(&[], lofted(sections.collect()), vec![]),
        "a loft has 33 sections, and at most 32 are supported",
    );
    let sections = [0., 5.].map(|level| section(at(level), ring(513, 50., 0., [0., 0.])));
    assert_refused(
        &model(&[], lofted(sections.into()), vec![]),
        "section 1 of the loft has 513 edges, and at most 512 are supported",
    );
    let sections = [0., 5., 10.].map(|level| section(at(level), ring(400, 50., 0., [0., 0.])));
    assert_refused(
        &model(&[], lofted(sections.into()), vec![]),
        "the sections of the loft have more than 1024 edges together",
    );
    let corners = (0..129).map(|n| {
        let angle = TAU * f64::from(n) / 129.;
        let way = [cos(angle), sin(angle)];
        (way.map(|own| of("wide") * own), way.map(|own| own * 50.))
    });
    let sections = vec![
        section(PlannedPlane::xy(), ring(129, 50., 0., [0., 0.])),
        section(at(5.), polygon(corners.collect())),
    ];
    assert_refused(
        &model(&[("wide", 50.)], lofted(sections), vec![]),
        "section 2 of the loft has 129 edges that follow parameters, and at most 128 are supported",
    );
}
