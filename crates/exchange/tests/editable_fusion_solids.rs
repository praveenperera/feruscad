//! Edit, rebuild and reopen parts with drill heads, raised and tilted planes, motions and solid tools
#![cfg(feature = "fusion")]

#[path = "editable_fusion_solids/corners.rs"]
mod corners;
#[path = "editable_fusion_solids/shapes.rs"]
mod shapes;

use std::f64::consts::PI;

use feruscad_exchange::{
    Exchange, FusionEditability::EditableHistory, FusionExport, FusionExportError, FusionHistory,
    FusionValue, Inputs, Limits, Outcome, Policy, Selection, Target, Transfer, write_fusion,
};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, Check, Depth, EdgeName, FirstFeature, FirstWork, Formula, HistoryMode,
    Key, Limit, ModelParts, Operand, Parameters, ParametricModel, PlannedBody, PlannedDirection,
    PlannedDrillHead, PlannedFeature, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint,
    PlannedProfile2d, PlannedRequirement, PlannedRule, PlannedSketch, PlannedTransform, Purpose,
    StepOrigin, Support, Work,
};
use feruscad_kernel::{FaceName, PlaneName, Solid, Surface, Tolerance, V3, v2, v3};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

fn face(feature: &str) -> FaceName {
    FaceName::feature(feature)
}

/// A rectangle from its corner `a`, drawn close to the given place and size
fn rectangle(corner: [Formula; 2], size: [Formula; 2], near: [f64; 4]) -> PlannedSketch {
    let [x, y, w, h] = near;
    let [a, b, c, d] = ["a", "b", "c", "d"].map(key);
    let points = [
        (a.clone(), x, y),
        (b.clone(), x + w, y),
        (c.clone(), x + w, y + h),
        (d.clone(), x, y + h),
    ];
    let [width, height] = size;
    let [left, front] = corner;
    let pair = |a: &Key, b: &Key| (a.clone(), b.clone());
    let level = |(a, b)| PlannedRule::Horizontal { a, b };
    let upright = |(a, b)| PlannedRule::Vertical { a, b };
    let long = |(a, b), length| PlannedRule::Distance { a, b, length };
    PlannedSketch::new(
        points
            .into_iter()
            .map(|(name, x, y)| PlannedPoint {
                name,
                near: v2(x, y),
            })
            .collect(),
        vec![
            PlannedRule::At {
                point: a.clone(),
                x: left,
                y: front,
            },
            level(pair(&a, &b)),
            upright(pair(&b, &c)),
            level(pair(&d, &c)),
            upright(pair(&a, &d)),
            long(pair(&a, &b), width),
            long(pair(&a, &d), height),
        ],
        PlannedLoop::Polygon(vec![a, b, c, d]),
        vec![],
    )
    .unwrap()
}

fn fixed_rectangle(x: f64, y: f64, w: f64, h: f64) -> PlannedSketch {
    rectangle([mm(x), mm(y)], [mm(w), mm(h)], [x, y, w, h])
}

fn circle(x: Formula, y: Formula, radius: Formula) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x,
            y,
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius,
        },
        vec![],
    )
    .unwrap()
}

fn first(name: &str, on: PlannedPlane, sketch: PlannedSketch, height: Formula) -> FirstFeature {
    FirstFeature {
        name: key(name),
        work: FirstWork::Pad {
            on,
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
    }
}

fn later(name: &str, work: Work) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work,
        origin: StepOrigin::Authored,
    }
}

fn combine(name: &str, op: Boolean, tool: Operand) -> PlannedFeature {
    later(name, Work::Boolean { op, tool })
}

fn drill(
    name: &str,
    on: Support,
    sketch: PlannedSketch,
    depth: Option<Formula>,
    head: PlannedDrillHead,
) -> PlannedFeature {
    later(
        name,
        Work::Pocket {
            on,
            sketch,
            depth: Depth::Drill { depth, head },
        },
    )
}

fn translate(x: Formula, y: Formula, z: Formula) -> PlannedTransform {
    PlannedTransform::Translate([x, y, z])
}

fn turn(axis: CardinalAxis, angle: Formula) -> PlannedTransform {
    PlannedTransform::RotateAxis { axis, angle }
}

/// The plate of the tests, 60 by 40 with a height that the parameter `thick` drives
fn plate() -> FirstFeature {
    first(
        "stock",
        PlannedPlane::xy(),
        fixed_rectangle(0., 0., 60., 40.),
        of("thick").positive_length(),
    )
}

fn model(
    parameters: &[(&str, Formula)],
    first: FirstFeature,
    then: Vec<PlannedFeature>,
) -> ParametricModel {
    limited(parameters, &[], first, then)
}

/// A part whose source refuses sizes that break one of some comparisons
fn limited(
    parameters: &[(&str, Formula)],
    limits: &[(Formula, Limit, Formula)],
    first: FirstFeature,
    then: Vec<PlannedFeature>,
) -> ParametricModel {
    let limits = limits.iter().cloned().enumerate();
    let limits = limits.map(|(place, (left, limit, right))| PlannedRequirement {
        name: key(&format!("limit_{place}")),
        purpose: Purpose::Functional,
        reason: "the range of an input".into(),
        check: Check::Formula { left, limit, right },
    });
    let parameters = parameters
        .iter()
        .map(|(name, own)| (key(name), own.clone()));
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(parameters.collect()).unwrap(),
            parts: vec![PlannedPart::single(key("part"), first, then)],
            requirements: limits.collect(),
            ..Default::default()
        },
    )
    .unwrap()
}

/// A saved part with the solid that it was built from
struct Reopened {
    out: FusionExport,
    history: FusionHistory,
    built: Solid,
    saved: Solid,
}

impl Reopened {
    fn timeline(&self) -> Vec<&str> {
        let steps = self.out.transfers.iter();
        steps
            .filter(|t| t.property == "timeline")
            .filter_map(|t| t.consequence.as_deref())
            .collect()
    }

    /// Whether some dimension of the file is computed in these words
    fn has_equation(&self, words: &str) -> bool {
        let words: Vec<u8> = words.encode_utf16().flat_map(u16::to_le_bytes).collect();
        self.out.bytes.windows(words.len()).any(|own| own == words)
    }

    fn inferred(&self, reason: &str) -> usize {
        let all = self.out.transfers.iter();
        all.filter(|t| t.reason == reason).count()
    }

    /// The levels between which a hollow cylinder with a radius runs upright around a place
    fn bore(&self, [x, y]: [f64; 2], radius: f64) -> [f64; 2] {
        let topology = self.saved.topology().unwrap();
        let mut found = topology.faces().iter().filter(|face| {
            matches!(face.surface(), Surface::Cylinder { axis, radius: own, hollow: true }
                if (axis.through.x - x).abs() < 1e-6
                    && (axis.through.y - y).abs() < 1e-6
                    && (own - radius).abs() < 1e-6)
        });
        let bounds = found
            .next()
            .unwrap_or_else(|| panic!("no bore of {radius} at {x}, {y}"))
            .bounds();
        assert!(found.next().is_none(), "two bores of {radius} at {x}, {y}");
        [bounds.low.z, bounds.high.z]
    }
}

fn close(a: f64, b: f64, slack: f64, what: &str) {
    assert!((a - b).abs() < slack, "{what}: {a} and not {b}");
}

fn reopen(label: &str, model: &ParametricModel) -> Reopened {
    let rebuilt = model.rebuild().unwrap();
    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict)
        .unwrap_or_else(|error| panic!("{label}: {error:?}"));
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        let path = std::path::Path::new(&dir).join(format!("{label}.f3d"));
        std::fs::write(path, &out.bytes).unwrap();
    }
    assert_eq!(out.editability, EditableHistory, "{label}");
    let session = Exchange::open(Inputs::new("part.f3d", &out.bytes), Limits::default()).unwrap();
    let history = session.inspect().fusion_history.clone().unwrap();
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
    assert_eq!(solids.len(), 1, "{label}");
    let saved = solids.remove(0);
    let built = Solid::clone(&rebuilt.parts()[0].single_body().unwrap().solid);
    let (a, b) = (saved.topology().unwrap(), built.topology().unwrap());
    assert_eq!(a.faces().len(), b.faces().len(), "{label}: faces");
    assert_eq!(a.edges().len(), b.edges().len(), "{label}: edges");
    let (a, b) = (saved.bounds(), built.bounds());
    assert!(
        a.low.distance_to(b.low) < 0.03 && a.high.distance_to(b.high) < 0.03,
        "{label}: {a:?} and not {b:?}"
    );
    close(saved.volume(), built.volume(), built.volume() * 6e-3, label);
    for (name, _) in model.parameters().formulas() {
        let mut found = history.parameters.iter();
        let found = found.find(|own| own.name.as_deref() == Some(name.as_str()));
        let Some(FusionValue::Number(value)) = found.and_then(|own| own.value.clone()) else {
            panic!("{label}: {name} is not in the file");
        };
        let wanted = model.parameters().value(name).unwrap().value;
        assert!(
            (value - wanted).abs() < 1e-6 || (value.to_degrees() - wanted).abs() < 1e-6,
            "{label}: {name} is {value} and not {wanted}"
        );
    }
    Reopened {
        out,
        history,
        built,
        saved,
    }
}

/// Changes one parameter after the other and gives each part to a check
fn edits(
    label: &str,
    mut model: ParametricModel,
    changes: &[(&str, Formula)],
    check: impl Fn(&str, &ParametricModel, &Reopened),
) {
    check(label, &model, &reopen(label, &model));
    for (name, value) in changes {
        model = model.with_parameter(&key(name), value.clone()).unwrap();
        let label = format!("{label}_{name}");
        check(&label, &model, &reopen(&label, &model));
    }
}

fn value(model: &ParametricModel, name: &str) -> f64 {
    model.parameters().value(&key(name)).unwrap().value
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

fn assert_refused(model: &ParametricModel, step: &str, words: &str) {
    let reasons = refusal(model);
    assert!(
        reasons.iter().any(|own| own.item == step
            && own.outcome == Outcome::Unsupported
            && own
                .consequence
                .as_deref()
                .is_some_and(|text| text.contains(words))),
        "{reasons:#?}"
    );
}

fn top() -> Support {
    Support::Face(face("stock").end())
}

fn cone_volume(wide: f64, narrow: f64, height: f64) -> f64 {
    PI * height / 3. * (wide * wide + wide * narrow + narrow * narrow)
}

#[test]
fn counterbore_follows_its_sizes() {
    let head = || PlannedDrillHead::Counterbore {
        radius: of("wide"),
        depth: of("shoulder"),
    };
    let steps = vec![
        drill(
            "bolt",
            top(),
            circle(mm(20.), of("place"), of("bore") / 2.),
            None,
            head(),
        ),
        drill(
            "stud",
            top(),
            circle(mm(44.), of("place"), of("bore") / 2.),
            Some(of("deep")),
            head(),
        ),
    ];
    let source = model(
        &[
            ("thick", mm(12.)),
            ("place", mm(18.)),
            ("bore", mm(5.)),
            ("wide", mm(4.5)),
            ("shoulder", mm(3.)),
            ("deep", mm(8.)),
        ],
        plate(),
        steps,
    );
    let changes = [
        ("wide", mm(6.)),
        ("shoulder", mm(4.5)),
        ("bore", mm(6.4)),
        ("deep", mm(9.)),
        ("thick", mm(15.)),
        ("place", mm(23.)),
    ];
    edits("counterbore", source, &changes, |label, model, part| {
        let size = |name| value(model, name);
        let (thick, place, bore) = (size("thick"), size("place"), size("bore"));
        let (wide, shoulder, deep) = (size("wide"), size("shoulder"), size("deep"));
        let floor = thick - shoulder;
        for (x, bottom) in [(20., 0.), (44., thick - deep)] {
            let shank = part.bore([x, place], bore / 2.);
            close(shank[0], bottom, 1e-6, label);
            close(shank[1], floor, 1e-6, label);
            let head = part.bore([x, place], wide);
            close(head[0], floor, 1e-6, label);
            close(head[1], thick, 1e-6, label);
        }
        let shanks = PI * bore * bore / 4. * (floor + deep - shoulder);
        let wanted = 2400. * thick - shanks - 2. * PI * wide * wide * shoulder;
        close(part.saved.volume(), wanted, 1., label);
        assert_eq!(part.inferred("head_as_concentric_cut"), 2);
        assert!(part.has_equation("thick - shoulder"), "{label}");
        assert!(part.has_equation("thick - deep"), "{label}");
    });
}

#[test]
fn countersink_follows_its_sizes() {
    let head = || PlannedDrillHead::Countersink {
        radius: of("wide"),
        angle: of("cone"),
    };
    let steps = vec![
        drill(
            "screw",
            top(),
            circle(mm(18.), mm(20.), of("bore") / 2.),
            None,
            head(),
        ),
        drill(
            "under",
            Support::Face(face("stock").start()),
            circle(mm(42.), mm(-20.), of("bore") / 2.),
            Some(mm(8.)),
            head(),
        ),
    ];
    let source = model(
        &[
            ("thick", mm(12.)),
            ("bore", mm(5.)),
            ("wide", mm(5.)),
            ("cone", Formula::degrees(90.)),
        ],
        plate(),
        steps,
    );
    let changes = [
        ("wide", mm(6.)),
        ("cone", Formula::degrees(82.)),
        ("bore", mm(6.)),
        ("thick", mm(14.)),
    ];
    edits("countersink", source, &changes, |label, model, part| {
        let size = |name| value(model, name);
        let (thick, shank, wide) = (size("thick"), size("bore") / 2., size("wide"));
        let half = size("cone") / 2.;
        let sink = (wide - shank) / feruscad_trig::tan(half.to_radians());
        let through = part.bore([18., 20.], shank);
        close(through[0], 0., 1e-6, label);
        close(through[1], thick - sink, 1e-6, label);
        let blind = part.bore([42., 20.], shank);
        close(blind[0], sink, 1e-6, label);
        close(blind[1], 8., 1e-6, label);
        let topology = part.saved.topology().unwrap();
        let cones: Vec<f64> = topology
            .faces()
            .iter()
            .filter_map(|face| match face.surface() {
                Surface::Cone {
                    degrees,
                    hollow: true,
                    ..
                } => Some(degrees),
                _ => None,
            })
            .collect();
        assert_eq!(cones.len(), 2, "{label}");
        for degrees in cones {
            close(degrees, half, 1e-6, label);
        }
        let heads = 2. * (cone_volume(wide, shank, sink) - PI * shank * shank * sink);
        let wanted = 2400. * thick - PI * shank * shank * (thick + 8.) - heads;
        close(part.saved.volume(), wanted, 1., label);
        assert_eq!(part.inferred("head_as_concentric_cut"), 2);
    });
}

fn sloped(origin: [Formula; 3]) -> PlannedPlane {
    let normal = [0., -0.5, 0.75_f64.sqrt()].map(mm);
    PlannedPlane::facing(origin, PlannedDirection::Vector(normal))
}

#[test]
fn pads_and_pockets_stand_on_offset_planes() {
    let stock = first(
        "stock",
        PlannedPlane::xy_offset(of("lift")),
        fixed_rectangle(-5., -8., 60., 40.),
        of("thick"),
    );
    let steps = vec![
        later(
            "boss",
            Work::Pad {
                on: Support::Plane(PlannedPlane::xy_offset(of("lift") + of("thick") - mm(1.))),
                sketch: circle(mm(15.), mm(12.), mm(6.)),
                height: of("tall"),
            },
        ),
        later(
            "recess",
            Work::Pocket {
                on: Support::face_with_offset(face("stock").end(), mm(-2.)),
                sketch: fixed_rectangle(32., 4., 12., 10.),
                depth: Depth::AlongNormal(mm(9.)),
            },
        ),
        later(
            "bore",
            Work::Pocket {
                on: Support::Plane(PlannedPlane::xy_offset(of("lift"))),
                sketch: circle(mm(15.), mm(12.), mm(2.)),
                depth: Depth::AlongNormal(of("thick") + of("tall")),
            },
        ),
    ];
    let source = model(
        &[("lift", mm(7.)), ("thick", mm(6.)), ("tall", mm(9.))],
        stock,
        steps,
    );
    let changes = [
        ("lift", mm(11.)),
        ("thick", mm(8.)),
        ("tall", mm(12.)),
        ("lift", mm(-3.)),
    ];
    edits("offset", source, &changes, |label, model, part| {
        let size = |name| value(model, name);
        let (lift, thick, tall) = (size("lift"), size("thick"), size("tall"));
        close(part.saved.bounds().low.z, lift, 1e-6, label);
        close(
            part.saved.bounds().high.z,
            lift + thick + tall - 1.,
            1e-6,
            label,
        );
        let ring = PI * 36. * (tall - 1.) - PI * 4. * (thick + tall - 1.);
        let wanted = 2400. * thick - 120. * 2. + ring;
        close(part.saved.volume(), wanted, 1.5, label);
        let roof = lift + thick;
        assert!(part.saved.contains(v3(38., 9., roof - 2.1)), "{label}");
        assert!(!part.saved.contains(v3(38., 9., roof - 1.9)), "{label}");
    });
}

/// The planes, motions and a corner that keep the file upright until a step turns it
fn tilted() -> ParametricModel {
    // the sketch on a face starts at the foot of the world origin, and not at that of the stock
    let foot = 4. * 0.75_f64.sqrt();
    let stock = first(
        "wedge",
        sloped([of("side"), mm(4.), of("lift")]),
        rectangle([mm(0.), mm(0.)], [of("wide"), mm(20.)], [0., 0., 40., 20.]),
        of("thick"),
    );
    let steps = vec![
        later(
            "slot",
            Work::Pocket {
                on: Support::Face(face("wedge").end()),
                sketch: rectangle(
                    [of("side") + mm(8.), of("lift") * 0.5 + mm(foot + 5.)],
                    [mm(10.), mm(8.)],
                    [13., 14.5, 10., 8.],
                ),
                depth: Depth::Blind(of("deep")),
            },
        ),
        later(
            "edge",
            Work::Round {
                edges: vec![EdgeName([
                    face("wedge").side(1, 4),
                    face("wedge").side(2, 4),
                ])],
                radius: mm(2.),
            },
        ),
        later(
            "placed",
            Work::Move(PlannedTransform::Compose(vec![
                turn(CardinalAxis::PosZ, Formula::degrees(90.)),
                translate(of("travel"), mm(-6.), mm(3.)),
            ])),
        ),
    ];
    model(
        &[
            ("side", mm(5.)),
            ("lift", mm(12.)),
            ("wide", mm(40.)),
            ("thick", mm(8.)),
            ("deep", mm(3.)),
            ("travel", mm(16.)),
        ],
        stock,
        steps,
    )
}

#[test]
fn tilted_pads_move_after_their_cuts() {
    let changes = [
        ("side", mm(9.)),
        ("lift", mm(-4.)),
        ("wide", mm(46.)),
        ("thick", mm(10.)),
        ("deep", mm(5.)),
        ("travel", mm(-21.)),
    ];
    edits("tilted", tilted(), &changes, |label, model, part| {
        let size = |name| value(model, name);
        let (wide, thick, deep) = (size("wide"), size("thick"), size("deep"));
        let corner = 4. - PI;
        let wanted = wide * 20. * thick - 80. * deep - corner * thick;
        close(part.saved.volume(), wanted, 0.5, label);
        let cosine = 0.75_f64.sqrt();
        let up = v3(0.5, 0., cosine);
        let across = v3(-cosine, 0., 0.5);
        let along = v3(0., 1., 0.);
        let origin = v3(size("travel") - 4., size("side") - 6., size("lift") + 3.);
        let at = |x: f64, y: f64, z: f64| -> V3 { origin + along * x + across * y + up * z };
        for solid in [&part.saved, &part.built] {
            assert!(solid.contains(at(1., 1., 0.1)), "{label}");
            assert!(solid.contains(at(wide - 1., 1., thick - 0.1)), "{label}");
            assert!(solid.contains(at(13., 9., thick - deep - 0.1)), "{label}");
            assert!(!solid.contains(at(13., 9., thick - deep + 0.1)), "{label}");
            assert!(!solid.contains(at(wide + 0.1, 1., 1.)), "{label}");
        }
        assert!(part.timeline().contains(&"Move"), "{label}");
        assert_eq!(part.inferred("translation_in_sketch_positions"), 1);
    });
}

#[test]
fn cuts_on_a_moved_body_find_its_new_levels() {
    let steps = vec![
        later(
            "laid",
            Work::Move(PlannedTransform::Compose(vec![
                turn(CardinalAxis::PosX, Formula::degrees(180.)),
                turn(CardinalAxis::PosZ, Formula::degrees(30.)),
                translate(mm(4.), mm(9.), of("lift")),
            ])),
        ),
        drill(
            "bore",
            Support::Face(face("stock").start()),
            circle(mm(20.), mm(10.), mm(2.)),
            None,
            PlannedDrillHead::Counterbore {
                radius: mm(4.),
                depth: of("shoulder"),
            },
        ),
    ];
    let source = model(
        &[("thick", mm(9.)), ("lift", mm(20.)), ("shoulder", mm(2.))],
        plate(),
        steps,
    );
    let changes = [("shoulder", mm(3.5)), ("lift", mm(14.)), ("thick", mm(11.))];
    edits("moved", source, &changes, |label, model, part| {
        let size = |name| value(model, name);
        let (thick, lift, shoulder) = (size("thick"), size("lift"), size("shoulder"));
        close(part.saved.bounds().high.z, lift, 1e-6, label);
        close(part.saved.bounds().low.z, lift - thick, 1e-6, label);
        let wanted = 2400. * thick - PI * 4. * (thick - shoulder) - PI * 16. * shoulder;
        close(part.saved.volume(), wanted, 1., label);
    });
}

/// A block with a hole of its own, which later becomes a tool
fn block_with_bore(on: PlannedPlane) -> Operand {
    Operand::Construction(Box::new(PlannedBody {
        name: key("insert"),
        first: first(
            "core",
            on,
            rectangle(
                [of("place"), mm(10.)],
                [mm(20.), mm(20.)],
                [20., 10., 20., 20.],
            ),
            of("tall"),
        ),
        then: vec![later(
            "eye",
            Work::Pocket {
                on: Support::Face(face("core").end()),
                sketch: circle(of("place") + mm(10.), mm(20.), mm(3.)),
                depth: Depth::Through,
            },
        )],
    }))
}

#[test]
fn solid_tools_join_cut_and_intersect() {
    let bored = 400. - PI * 9.;
    for (op, word) in [
        (Boolean::Join, "joined"),
        (Boolean::Cut, "taken"),
        (Boolean::Common, "shared"),
    ] {
        let tool = block_with_bore(PlannedPlane::xy_offset(of("level")));
        let source = model(
            &[
                ("thick", mm(10.)),
                ("place", mm(20.)),
                ("level", mm(4.)),
                ("tall", mm(14.)),
            ],
            plate(),
            vec![combine(word, op, tool)],
        );
        let changes = [
            ("place", mm(26.)),
            ("level", mm(6.)),
            ("tall", mm(17.)),
            ("thick", mm(12.)),
        ];
        edits(word, source, &changes, |label, model, part| {
            let size = |name| value(model, name);
            let (thick, level, tall) = (size("thick"), size("level"), size("tall"));
            let x = size("place") + 10.;
            let shared = bored * (thick - level);
            let wanted = match op {
                Boolean::Join => 2400. * thick + bored * tall - shared,
                Boolean::Cut => 2400. * thick - shared,
                Boolean::Common => shared,
            };
            close(part.saved.volume(), wanted, 1., label);
            let is_there = |at: V3| part.saved.contains(at);
            assert_eq!(is_there(v3(2., 2., 1.)), op != Boolean::Common, "{label}");
            assert_eq!(
                is_there(v3(x + 8., 20., thick + 1.)),
                op == Boolean::Join,
                "{label}"
            );
            assert_eq!(
                is_there(v3(x + 8., 20., thick - 1.)),
                op != Boolean::Cut,
                "{label}"
            );
            assert_eq!(
                part.timeline(),
                [
                    "Sketch", "Extrude", "Sketch", "Extrude", "Sketch", "Extrude", "Combine"
                ],
                "{label}"
            );
            assert!(part.history.features.len() >= 7, "{label}");
        });
    }
}

#[test]
fn tilted_prism_cuts_an_upright_body() {
    let prism = Operand::Prism {
        on: sloped([mm(10.), mm(12.), of("level")]),
        sketch: fixed_rectangle(0., 0., 15., 9.),
        height: mm(30.),
    };
    let source = model(
        &[("thick", mm(10.)), ("level", mm(5.))],
        plate(),
        vec![combine("chute", Boolean::Cut, prism)],
    );
    let changes = [("level", mm(3.)), ("thick", mm(12.))];
    edits("chute", source, &changes, |label, model, part| {
        let level = value(model, "level");
        assert!(!part.saved.contains(v3(17., 14., level + 2.)), "{label}");
        assert!(part.saved.contains(v3(17., 14., level - 2.)), "{label}");
        assert_eq!(
            part.timeline(),
            ["Sketch", "Extrude", "Sketch", "Extrude", "Move", "Combine"],
            "{label}"
        );
    });
}

#[test]
fn slanted_pocket_ends_inside_of_an_upright_body() {
    let slot = |depth| {
        later(
            "slot",
            Work::Pocket {
                on: Support::Plane(sloped([mm(30.), mm(10.), of("thick")])),
                sketch: fixed_rectangle(-5., 0., 10., 10.),
                depth,
            },
        )
    };
    let sizes = [("thick", mm(10.)), ("deep", mm(6.))];
    let blind = model(&sizes, plate(), vec![slot(Depth::Blind(of("deep")))]);
    let changes = [("deep", mm(8.)), ("thick", mm(13.))];
    edits("slanted", blind, &changes, |label, model, part| {
        let size = |name| value(model, name);
        let inward = v3(0., 0.5, -(0.75_f64.sqrt()));
        let middle = v3(30., 10. + 5. * 0.75_f64.sqrt(), size("thick") + 2.5);
        let at = |far: f64| part.saved.contains(middle + inward * far);
        assert!(!at(size("deep") - 0.1), "{label}");
        assert!(at(size("deep") + 0.1), "{label}");
        assert_eq!(
            part.timeline(),
            ["Sketch", "Extrude", "Sketch", "Extrude", "Move", "Combine"],
            "{label}"
        );
    });
    let through = model(&sizes, plate(), vec![slot(Depth::Through)]);
    assert_refused(&through, "slot", "enters the body at an angle");
}

#[test]
fn heads_motion_and_solid_cut_work_together() {
    let bar = Operand::Prism {
        on: PlannedPlane::canonical_offset(PlaneName::Xz, mm(-8.)),
        sketch: rectangle(
            [mm(24.), of("thick") - mm(3.)],
            [mm(12.), mm(9.)],
            [24., 9., 12., 9.],
        ),
        height: mm(-24.),
    };
    let steps = vec![
        drill(
            "bolt",
            top(),
            circle(mm(10.), mm(20.), of("bore") / 2.),
            None,
            PlannedDrillHead::Counterbore {
                radius: of("wide"),
                depth: of("shoulder"),
            },
        ),
        drill(
            "screw",
            top(),
            circle(mm(50.), mm(20.), of("bore") / 2.),
            None,
            PlannedDrillHead::Countersink {
                radius: of("wide"),
                angle: Formula::degrees(90.),
            },
        ),
        later("placed", Work::Move(translate(mm(0.), mm(0.), mm(-2.)))),
        combine("channel", Boolean::Cut, bar),
        later(
            "stood",
            Work::Move(turn(CardinalAxis::PosX, Formula::degrees(90.))),
        ),
    ];
    let source = model(
        &[
            ("thick", mm(12.)),
            ("bore", mm(5.)),
            ("wide", mm(5.)),
            ("shoulder", mm(3.)),
        ],
        plate(),
        steps,
    );
    let changes = [
        ("wide", mm(6.)),
        ("shoulder", mm(4.)),
        ("bore", mm(6.)),
        ("thick", mm(14.)),
    ];
    edits("together", source, &changes, |label, model, part| {
        let size = |name| value(model, name);
        let (thick, wide, shank) = (size("thick"), size("wide"), size("bore") / 2.);
        let (shoulder, sink) = (size("shoulder"), size("wide") - shank);
        let bolt = PI * shank * shank * (thick - shoulder) + PI * wide * wide * shoulder;
        let screw = PI * shank * shank * (thick - sink) + cone_volume(wide, shank, sink);
        let channel = 12. * 24. * 1.;
        let wanted = 2400. * thick - bolt - screw - channel;
        close(part.saved.volume(), wanted, 1.5, label);
        close(part.saved.bounds().low.y, 2. - thick, 1e-6, label);
        close(part.saved.bounds().high.z, 40., 1e-6, label);
        let kinds = part.timeline();
        let count = |kind| kinds.iter().filter(|own| **own == kind).count();
        assert_eq!(count("Hole"), 2, "{label}");
        assert_eq!(count("Combine"), 1, "{label}");
        assert_eq!(part.inferred("head_as_concentric_cut"), 2, "{label}");
    });
}

#[test]
fn steps_after_a_combination_keep_their_faces() {
    let post = later(
        "post",
        Work::Pad {
            on: top(),
            sketch: fixed_rectangle(10., 10., 16., 16.),
            height: of("tall"),
        },
    );
    let steps = vec![
        post,
        later(
            "well",
            Work::Pocket {
                on: Support::Face(face("post").end()),
                sketch: circle(mm(18.), mm(18.), mm(4.)),
                depth: Depth::Blind(of("deep")),
            },
        ),
        later(
            "edge",
            Work::Chamfer {
                edges: vec![EdgeName([
                    face("stock").side(1, 4),
                    face("stock").side(2, 4),
                ])],
                size: mm(2.),
            },
        ),
        combine(
            "notch",
            Boolean::Cut,
            Operand::Prism {
                on: PlannedPlane::xy(),
                sketch: fixed_rectangle(40., -5., 10., 15.),
                height: of("thick"),
            },
        ),
    ];
    let source = model(
        &[("thick", mm(8.)), ("tall", mm(10.)), ("deep", mm(6.))],
        plate(),
        steps,
    );
    let changes = [("deep", mm(8.)), ("tall", mm(13.)), ("thick", mm(9.))];
    edits("after", source, &changes, |label, model, part| {
        let size = |name| value(model, name);
        let (thick, tall, deep) = (size("thick"), size("tall"), size("deep"));
        let wanted = (2400. - 2. - 100.) * thick + 256. * tall - PI * 16. * deep;
        close(part.saved.volume(), wanted, 1., label);
        let well = part.bore([18., 18.], 4.);
        close(well[0], thick + tall - deep, 1e-6, label);
        close(well[1], thick + tall, 1e-6, label);
    });
}

#[test]
fn forms_without_a_known_record_are_refused() {
    let sizes = [("thick", mm(10.)), ("angle", Formula::degrees(20.))];
    let one = |step| model(&sizes, plate(), vec![step]);
    let hexagon = PlannedLoop::Profile2d(Box::new(PlannedProfile2d::RegularPolygon {
        center: [mm(0.), mm(0.)],
        radius: mm(20.),
        sides: Formula::number(6.),
        rotation: Formula::degrees(10.),
    }));
    let hexagon = PlannedSketch::new(vec![], vec![], hexagon, vec![]).unwrap();
    let turned = model(
        &sizes,
        first("stock", PlannedPlane::xy(), hexagon, of("thick")),
        vec![later(
            "turned",
            Work::Move(turn(CardinalAxis::PosX, of("angle"))),
        )],
    );
    assert_refused(&turned, "turned", "tilts the sketch");

    let normal = [
        mm(0.),
        of("angle").sin() * mm(1.),
        of("angle").cos() * mm(1.),
    ];
    let leaning = one(combine(
        "leaning",
        Boolean::Cut,
        Operand::Prism {
            on: PlannedPlane::facing([10., 10., 5.].map(mm), PlannedDirection::Vector(normal)),
            sketch: fixed_rectangle(0., 0., 10., 10.),
            height: mm(20.),
        },
    ));
    assert_refused(&leaning, "leaning", "tilts with a parameter");

    let shallow = one(drill(
        "shallow",
        top(),
        circle(mm(20.), mm(20.), mm(2.)),
        Some(mm(3.)),
        PlannedDrillHead::Countersink {
            radius: mm(4.5),
            angle: Formula::degrees(90.),
        },
    ));
    assert_refused(&shallow, "shallow", "reaches the floor");
}

/// A round plate with round posts and bores, whose bodies all have the same number of faces
fn hub(count: u8, on: PlannedPlane) -> ParametricModel {
    let place = |index: u8| {
        let turn = Formula::degrees(120.) * f64::from(index) + Formula::degrees(20.);
        [of("arm") * turn.clone().cos(), of("arm") * turn.sin()]
    };
    let prism =
        |[x, y]: [Formula; 2], radius: Formula, from: Formula, height: Formula| Operand::Prism {
            on: PlannedPlane::canonical_offset(PlaneName::Xy, from),
            sketch: circle(x, y, radius),
            height,
        };
    let mut steps = Vec::new();
    for index in 0..count {
        let post = prism(place(index), mm(5.), mm(2.), of("tall"));
        steps.push(combine(&format!("post_{index}"), Boolean::Join, post));
    }
    for index in 0..count {
        let bore = prism(place(index), mm(2.), mm(5.), of("tall"));
        steps.push(combine(&format!("bore_{index}"), Boolean::Cut, bore));
    }
    let disc = first("stock", on, circle(mm(0.), mm(0.), mm(25.)), of("thick"));
    let sizes = [("thick", mm(6.)), ("arm", mm(16.)), ("tall", mm(15.))];
    model(&sizes, disc, steps)
}

#[test]
fn round_tools_join_a_round_body() {
    let changes = [("tall", mm(18.)), ("thick", mm(7.)), ("arm", mm(14.))];
    for count in [1, 3] {
        let source = hub(count, PlannedPlane::xy_offset(mm(2.)));
        let label = format!("hub_{count}");
        edits(&label, source, &changes, |label, model, part| {
            let size = |name| value(model, name);
            let (thick, tall) = (size("thick"), size("tall"));
            let post = PI * 25. * (tall - thick) - PI * 4. * (tall - 3.);
            let wanted = PI * 625. * thick + f64::from(count) * post;
            close(part.saved.volume(), wanted, wanted * 1e-3, label);
            let kinds = part.timeline();
            let combined = kinds.iter().filter(|own| **own == "Combine");
            assert_eq!(combined.count(), usize::from(count), "{label}: {kinds:?}");
        });
    }
}

#[test]
fn drills_and_pockets_above_the_stock_stay_apart() {
    let above = || Support::Plane(PlannedPlane::xy_offset(mm(12.)));
    let bore = || circle(mm(20.), mm(20.), mm(3.));
    let drilled = drill("bore", above(), bore(), None, PlannedDrillHead::Plain);
    let depth = Depth::Through;
    let sunk = later(
        "bore",
        Work::Pocket {
            on: above(),
            sketch: bore(),
            depth,
        },
    );
    for (label, step, kind) in [("drill", drilled, "Hole"), ("pocket", sunk, "Extrude")] {
        let limits = [(of("thick"), Limit::LessOrEqual, mm(12.))];
        let sizes = [("thick", mm(10.))];
        let part = reopen(label, &limited(&sizes, &limits, plate(), vec![step]));
        assert_eq!(
            part.timeline(),
            ["Sketch", "Extrude", "Sketch", kind],
            "{label}"
        );
        assert_eq!(part.bore([20., 20.], 3.), [0., 10.], "{label}");
    }
}

#[test]
fn a_block_on_its_side_takes_an_upright_drill() {
    let on = Support::Plane(PlannedPlane::xy());
    let bore = circle(mm(20.), mm(5.), mm(3.));
    let steps = vec![
        later(
            "side",
            Work::Move(PlannedTransform::Compose(vec![
                turn(CardinalAxis::PosX, Formula::degrees(90.)),
                translate(mm(0.), mm(10.), mm(5.)),
            ])),
        ),
        drill("bore", on, bore, None, PlannedDrillHead::Plain),
    ];
    let part = reopen("side", &model(&[("thick", mm(12.))], plate(), steps));
    assert_eq!(
        part.timeline(),
        ["Sketch", "Extrude", "Sketch", "Move", "Hole"]
    );
    assert_eq!(part.bore([20., 5.], 3.), [5., 45.]);
}
