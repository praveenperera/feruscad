//! Curved outlines, composite wires, tool lists and split parts in the shared IR.
use std::cell::RefCell;

use feruscad_files::parametric::freeform_topo::{
    Closing, Curve, LoftBorder, Spot, Surface, Wiring,
};
use feruscad_files::parametric::solid_op::{
    EdgeChoice, Slope, Station, StationChange, StationWall,
};
use feruscad_files::parametric::terms::{
    Area, Distance, Number, Outline, Planned, Point, Positive, Turn, Way,
};
use feruscad_files::parametric::*;
use feruscad_kernel::v2;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

/// Gives each size a parameter of its own, so that a size that is not visited shows
#[derive(Default)]
struct Sizes(RefCell<Vec<(Key, Formula)>>);

impl Sizes {
    fn add(&self, own: Formula) -> Formula {
        let mut all = self.0.borrow_mut();
        let name = key(&format!("size_{}", all.len()));
        all.push((name.clone(), own));
        Formula::of(&name)
    }
    fn mm(&self, v: f64) -> Formula {
        self.add(Formula::mm(v))
    }
    fn number(&self, v: f64) -> Formula {
        self.add(Formula::number(v))
    }
    fn degrees(&self, v: f64) -> Formula {
        self.add(Formula::degrees(v))
    }
    fn at2(&self, p: [f64; 2]) -> [Formula; 2] {
        p.map(|v| self.mm(v))
    }
    fn at3(&self, p: [f64; 3]) -> [Formula; 3] {
        p.map(|v| self.mm(v))
    }
    fn point(&self, p: [f64; 3]) -> Point<Planned> {
        Point(self.at3(p))
    }
    fn spot(&self, p: [f64; 2]) -> Spot<Planned> {
        let [x, y] = self.at2(p).map(Distance);
        Spot { x, y }
    }
    fn way(&self, p: [f64; 3]) -> PlannedDirection {
        PlannedDirection::Vector(self.at3(p))
    }
    fn plane(&self, at: [f64; 3]) -> PlannedPlane {
        PlannedPlane::facing(self.at3(at), PlannedDirection::Cardinal(CardinalAxis::PosZ))
    }
    fn block(&self, [w, h]: [f64; 2], rise: f64, at: [f64; 3]) -> PlannedSolid {
        let outline = CurvedOutline::new(
            self.at2([-w, -h]),
            vec![
                PathStroke::Line(self.at2([w, -h])),
                PathStroke::Line(self.at2([w, h])),
                PathStroke::Line(self.at2([-w, h])),
            ],
        );
        extruded(self.plane(at), outline.unwrap(), self.mm(rise))
    }

    fn model(&self, body: PlannedSolid) -> ParametricModel {
        self.model_of(part("own", body)).unwrap()
    }
    fn model_of(&self, part: PlannedPart) -> Result<ParametricModel, ModelError> {
        self.model_with(Parameters::default(), part)
    }
    fn model_with(
        &self,
        own: Parameters,
        part: PlannedPart,
    ) -> Result<ParametricModel, ModelError> {
        ParametricModel::new(
            key("model"),
            ModelParts {
                parameters: own.with_equations(self.0.take()).unwrap(),
                parts: vec![part],
                ..Default::default()
            },
        )
    }
}

fn area(on: PlannedPlane, outline: CurvedOutline) -> Area<Planned> {
    Area(PlannedArea {
        on,
        drawing: outline.into(),
    })
}

fn extruded(on: PlannedPlane, outline: CurvedOutline, height: Formula) -> PlannedSolid {
    SolidOp::Extrude {
        area: area(on, outline),
        height: Distance(height),
        shaping: None,
    }
}

fn part(name: &str, body: PlannedSolid) -> PlannedPart {
    PlannedPart::from_steps(key(name), key("base"), body, vec![])
}

/// Every size drives the part, and an edit of any gives the same part as a full rebuild
fn follows_each_size(model: &ParametricModel) {
    let initial = model.rebuild().unwrap();
    let names: Vec<_> = model
        .parameters()
        .formulas()
        .iter()
        .map(|(k, _)| k.clone())
        .collect();
    assert!(!names.is_empty());
    let used = model.parts()[0].parameters();
    let mut followed = 0;
    let mut refused = vec![];
    for name in &names {
        assert!(used.contains(name), "{name} is not visited");
        assert!(model.parts()[0].affected_by(model.parameters(), name));
        let value = model.parameters().value(name).unwrap();
        let more = |by: f64| {
            let mut value = value;
            value.value += by;
            model.with_parameter(name, Formula::value(value))
        };
        // a number of pins only takes whole steps
        let edited = more(0.01 * value.value.abs().clamp(0.1, 1.)).or_else(|_| more(1.));
        let edited = edited.unwrap();
        // some sizes only fit together, and then both ways have to refuse the edit
        match (edited.rebuild_from(&initial), edited.rebuild()) {
            (Ok((some, report)), Ok(full)) => {
                assert_eq!(report.rebuilt_parts, [key("own")], "{name}");
                same(&some, &full);
                followed += 1;
            }
            (Err(_), Err(why)) => refused.push(format!("{name}: {why}")),
            (some, full) => panic!("{name}: {:?} {:?}", some.err(), full.err()),
        }
    }
    assert!(
        2 * followed > names.len(),
        "{followed} of {}: {refused:#?}",
        names.len()
    );
}

fn same(a: &Rebuilt, b: &Rebuilt) {
    let solid = |own: &Rebuilt| own.parts()[0].single_body().unwrap().solid.clone();
    let (own, other) = (solid(a), solid(b));
    assert_eq!(own.bounds(), other.bounds());
    assert_eq!(own.volume(), other.volume());
    assert_eq!(a.split(&key("own")), b.split(&key("own")));
}

fn volume(model: &ParametricModel) -> f64 {
    let built = model.rebuild().unwrap();
    built.parts()[0].single_body().unwrap().solid.volume()
}

fn mixed(s: &Sizes) -> CurvedOutline {
    CurvedOutline::new(
        s.at2([5., 0.]),
        vec![
            PathStroke::Line(s.at2([20., 0.])),
            PathStroke::Line(s.at2([20., 10.])),
            PathStroke::Round(s.mm(2.)),
            PathStroke::Arc {
                through: s.at2([17., 17.]),
                to: s.at2([10., 20.]),
            },
            PathStroke::TangentArc(s.at2([7., 18.])),
            PathStroke::Curve {
                leave: s.at2([5., 16.]),
                arrive: s.at2([4., 8.]),
                to: s.at2([5., 4.]),
            },
        ],
    )
    .unwrap()
}

#[test]
fn curved_profiles_follow_every_point() {
    let s = Sizes::default();
    let outline = mixed(&s);
    let revolve = SolidOp::Revolve {
        area: area(s.plane([0., 0., 1.]), outline),
        through: s.spot([0., 0.]),
        along: Slope {
            x: Number(s.number(0.1)),
            y: Number(s.number(1.)),
        },
        angle: Turn(s.degrees(120.)),
    };
    follows_each_size(&s.model(revolve));

    let s = Sizes::default();
    let extrude = extruded(s.plane([1., 2., 3.]), mixed(&s), s.mm(4.));
    follows_each_size(&s.model(extrude));
}

#[test]
fn an_arc_through_a_point_is_a_part_of_a_circle() {
    let s = Sizes::default();
    let half = CurvedOutline::new(
        s.at2([5., 0.]),
        vec![PathStroke::Arc {
            through: s.at2([0., 5.]),
            to: s.at2([-5., 0.]),
        }],
    );
    let model = s.model(extruded(PlannedPlane::xy(), half.unwrap(), Formula::mm(2.)));
    let exact = std::f64::consts::PI * 25.;
    assert!((volume(&model) - exact).abs() < 0.01 * exact);
}

/// The strokes share the sizes of the point where they meet
fn bent(s: &Sizes) -> Wiring<Planned> {
    let [x, y] = s.at2([0., 0.]);
    let corner = Point([x.clone(), y.clone(), s.mm(30.)]);
    vec![
        Curve::Lines {
            points: vec![Point([x, y, s.mm(0.)]), corner.clone()],
        },
        Curve::Tangent {
            from: corner,
            leave: Way(s.way([0., 0., 1.])),
            to: s.point([20., 0., 50.]),
        },
    ]
    .into()
}

fn sketch(s: &Sizes) -> PlannedSketch {
    let center = PlannedPoint {
        name: key("center"),
        near: v2(0., 0.),
    };
    let rule = PlannedRule::Coordinates {
        point: key("center"),
        x: s.mm(0.),
        y: s.mm(0.),
    };
    let outline = PlannedLoop::Circle {
        center: key("center"),
        radius: s.mm(4.),
    };
    PlannedSketch::new(vec![center], vec![rule], outline, vec![]).unwrap()
}

fn block_outline(s: &Sizes) -> CurvedOutline {
    CurvedOutline::new(
        s.at2([-4., -3.]),
        vec![
            PathStroke::Line(s.at2([4., -3.])),
            PathStroke::Curve {
                leave: s.at2([6., -1.]),
                arrive: s.at2([6., 1.]),
                to: s.at2([4., 3.]),
            },
            PathStroke::Line(s.at2([-4., 3.])),
        ],
    )
    .unwrap()
}

#[test]
fn sweeps_follow_every_station_and_wire() {
    for (change, has_wall) in [(0, false), (1, true), (2, true)] {
        let s = Sizes::default();
        let station = |share: f64, run: f64, outline| Station {
            share: Number(s.number(share)),
            run: Distance(s.mm(run)),
            outline: Outline(outline),
        };
        // a wall keeps its thickness only between outlines that are alike
        let curved = || -> PlannedDrawing {
            if has_wall {
                sketch(&s).into()
            } else {
                block_outline(&s).into()
            }
        };
        let stations = vec![
            station(0., 0., curved()),
            station(0., 12., sketch(&s).into()),
            station(1., 0., curved()),
        ];
        let path = bent(&s);
        let (change, wall) = match change {
            0 => (StationChange::Eased {}, StationWall::Solid {}),
            1 => {
                let wall = Positive(s.mm(1.));
                (StationChange::Straight {}, StationWall::Inside { wall })
            }
            _ => {
                let bulge = Some(Distance(s.mm(5.)));
                let wall = Positive(s.mm(1.));
                (
                    StationChange::Smooth { bulge },
                    StationWall::Outside { wall },
                )
            }
        };
        follows_each_size(&s.model(SolidOp::SweepBetween {
            stations,
            path,
            change,
            up: Some(Way(s.way([0., 1., 0.]))),
            wall,
        }));
    }
}

fn filled(surface: Surface<Planned>) -> PlannedSolid {
    SolidOp::Surface {
        surface,
        closing: Closing::Filled {},
    }
}

fn control_rings(rows: Vec<Vec<Point<Planned>>>, degree: usize) -> Surface<Planned> {
    Surface::Controls {
        rows,
        degree_along: degree,
        degree_up: 1,
        weights: None,
        knots_along: None,
        knots_up: None,
        closed_rows: true,
        closed_columns: false,
    }
}

#[test]
fn lofts_and_control_rings_follow_every_point() {
    let s = Sizes::default();
    let ring = |z: f64, r: f64| {
        let z = s.mm(z);
        let at = |p| {
            let [x, y] = s.at2(p);
            Point([x, y, z.clone()])
        };
        let [start, end] = [at([r, 0.]), at([-r, 0.])];
        vec![
            Curve::Arc {
                from: start.clone(),
                middle: at([0., r]),
                to: end.clone(),
            },
            Curve::Lines {
                points: vec![end, start],
            },
        ]
        .into()
    };
    let rings = vec![ring(0., 10.), ring(10., 12.), ring(20., 8.)];
    let ends = [LoftBorder::Free {}, LoftBorder::Free {}];
    follows_each_size(&s.model(filled(Surface::loft(rings, ends))));

    let s = Sizes::default();
    let row = |z: f64, r: f64| {
        [[r, 0.], [0., r], [-r, 0.], [0., -r]]
            .map(|[x, y]| s.point([x, y, z]))
            .to_vec()
    };
    let rows = vec![row(0., 10.), row(8., 12.), row(16., 9.)];
    follows_each_size(&s.model(filled(control_rings(rows, 1))));
}

#[test]
fn ridges_follow_every_size() {
    for (is_left, is_inward) in [(false, true), (true, false)] {
        let s = Sizes::default();
        follows_each_size(&s.model_of_ridge(is_left, is_inward));
    }
}

impl Sizes {
    fn model_of_ridge(&self, is_left: bool, is_inward: bool) -> ParametricModel {
        let ridge = SolidOp::Ridge {
            radius: Positive(self.mm(20.)),
            pitch: Positive(self.mm(4.)),
            height: Positive(self.mm(8.)),
            depth: Some(Positive(self.mm(1.5))),
            half_width: Some(Positive(self.mm(1.3))),
            crest: Distance(self.mm(0.4)),
            is_left,
            is_inward,
        };
        self.model(ridge)
    }
}

#[test]
fn tool_lists_take_all_tools_at_once() {
    let s = Sizes::default();
    let base = s.block([10., 10.], 5., [0., 0., 0.]);
    let tools = vec![
        s.block([1., 1.], 9., [5., 0., -1.]),
        s.block([1., 1.], 9., [-5., 0., -1.]),
    ];
    let list = SolidOp::Boolean {
        base: base.into(),
        op: Boolean::Cut,
        tools: tools.into_iter().map(Into::into).collect(),
    };
    let model = s.model(list);
    assert!((volume(&model) - (2000. - 2. * 20.)).abs() < 1e-9);
    follows_each_size(&model);

    // a list as long as this would be nested too deep as single steps
    let s = Sizes::default();
    let tools = (0..60).map(|i| {
        let at = Formula::mm(4. * f64::from(i));
        let outline = CurvedOutline::new(
            [Formula::mm(-1.), Formula::mm(-1.)],
            vec![
                PathStroke::Line([Formula::mm(1.), Formula::mm(-1.)]),
                PathStroke::Line([Formula::mm(0.), Formula::mm(1.)]),
            ],
        );
        let on = PlannedPlane::facing(
            [at, Formula::mm(0.), Formula::mm(0.)],
            PlannedDirection::Cardinal(CardinalAxis::PosZ),
        );
        extruded(on, outline.unwrap(), Formula::mm(1.))
    });
    let mut tools: Vec<_> = tools.collect();
    let base = tools.remove(0);
    let list = SolidOp::Boolean {
        base: base.into(),
        op: Boolean::Join,
        tools: tools.into_iter().map(Into::into).collect(),
    };
    let model = s.model(list);
    assert!((volume(&model) - 120.).abs() < 1e-9);
}

#[test]
fn finishes_need_an_edge_in_the_box() {
    let finish = |low: f64, high: f64| {
        let s = Sizes::default();
        let base = s.block([10., 10.], 5., [0., 0., 0.]);
        let edges = EdgeChoice::Within {
            a: s.point([-11., -11., low]),
            b: s.point([11., 11., high]),
        };
        let size = s.mm(0.5);
        s.model(base.edited(SolidEdit::Finish {
            finish: EdgeFinish::Chamfer,
            edges,
            size: Distance(size),
        }))
    };
    let model = finish(-0.1, 0.1);
    assert!((1980.0..1995.).contains(&volume(&model)));
    follows_each_size(&model);
    let none = finish(1., 2.).rebuild().unwrap_err().to_string();
    assert!(none.contains("no edges"), "{none}");
}

fn pins(s: &Sizes, count: f64) -> PlannedJoint {
    SeamJoint::Pins {
        diameter: s.mm(5.),
        depth: s.mm(12.),
        count: s.number(count),
        wall: s.mm(1.5),
        gap: FitClass::Snug,
        upright_holes: true,
        fixed: true,
    }
}

fn tails(s: &Sizes) -> PlannedJoint {
    SeamJoint::Dovetails {
        slide: s.way([0., 0., 1.]),
        width: s.mm(12.),
        depth: s.mm(6.),
        count: s.number(1.),
        wall: s.mm(2.),
        gap: FitClass::Press,
    }
}

fn split(s: &Sizes, seams: PlannedSeams) -> PlannedPart {
    let whole = s.block([50., 10.], 5., [0., 0., 0.]);
    part("own", whole).with_split(PlannedSplit::new(seams).unwrap())
}

#[test]
fn seams_follow_every_size() {
    let s = Sizes::default();
    let seams = PlannedSeams::Listed(vec![
        PlannedSeam {
            plane: s.plane([0., 0., 2.]),
            joint: Picked::always(pins(&s, 2.)),
        },
        PlannedSeam {
            plane: s.plane([0., 0., 3.]),
            joint: Picked::always(tails(&s)),
        },
    ]);
    let model = s.model_of(split(&s, seams)).unwrap();
    follows_each_size(&model);
    let own = model
        .rebuild()
        .unwrap()
        .split(&key("own"))
        .unwrap()
        .unwrap();
    assert_eq!(own.seams.len(), 2);
    assert_eq!(own.seams[1].plane.origin().z, 3.);
    assert_eq!(own.most_reach, None);

    for span in 0..2 {
        let s = Sizes::default();
        let span = if span == 0 {
            SeamSpan::Turned {
                axis: CardinalAxis::PosZ,
                angles: [s.degrees(-30.), s.degrees(30.)],
            }
        } else {
            SeamSpan::Shifted([s.at3([-50., 0., 0.]), s.at3([50., 0., 0.])])
        };
        let seams = PlannedSeams::Even {
            pieces: Formula::number(4.),
            seam: Box::new(PlannedSeam {
                plane: s.plane([10., 0., 0.]),
                joint: Picked::always(pins(&s, 1.)),
            }),
            span: Box::new(span),
        };
        follows_each_size(&s.model_of(split(&s, seams)).unwrap());
    }
}

fn printer(room: Option<f64>) -> PlannedPrinter {
    let own = Parameters::calibration(0.4, 0.2, 0.2, [0., 0.1, 0.2, 0.3]).unwrap();
    match room {
        Some(room) => own.with_bed_room(room).unwrap(),
        None => own,
    }
}

fn counted(length: f64) -> ParametricModel {
    let choice = key("tails");
    let labels = ["true", "false"].map(String::from);
    let table = |a: Formula, b: Formula| labels.clone().into_iter().zip([a, b]).collect();
    let own = Parameters::for_printer(
        vec![],
        printer(Some(246.)),
        vec![(key("room"), PrinterDerived::BedRoom)],
    )
    .unwrap()
    .with_choice(choice.clone(), labels.to_vec(), "false")
    .unwrap()
    .with_equations(vec![(key("length"), Formula::mm(length))])
    .unwrap()
    .with_lookup(
        key("option"),
        choice.clone(),
        table(Formula::number(0.), Formula::number(1.)),
    )
    .unwrap()
    .with_lookup(
        key("reach"),
        choice,
        table(Formula::mm(6.), Formula::mm(0.)),
    )
    .unwrap();
    let s = Sizes::default();
    let of = |name| Formula::of(&key(name));
    let seams = PlannedSeams::Even {
        pieces: Parameters::pieces(of("length"), of("room"), of("reach")),
        seam: Box::new(PlannedSeam {
            plane: s.plane([10., 0., 0.]),
            joint: Picked::new(of("option"), vec![tails(&s), SeamJoint::Flat]).unwrap(),
        }),
        span: Box::new(SeamSpan::Turned {
            axis: CardinalAxis::PosZ,
            angles: [Formula::degrees(0.), Formula::degrees(90.)],
        }),
    };
    let mut split = PlannedSplit::new(seams).unwrap();
    let limits = vec![None, Some(Formula::mm(2.5))];
    split.most_reach = Some(Picked::new(of("option"), limits).unwrap());
    let whole = s.block([50., 10.], 5., [0., 0., 0.]);
    let part = part("own", whole).with_split(split);
    s.model_with(own, part).unwrap()
}

#[test]
fn piece_counts_follow_the_bed_and_the_joint() {
    let resolved = |model: &ParametricModel| {
        let built = model.rebuild().unwrap();
        built.split(&key("own")).unwrap().unwrap()
    };
    // the same rule as `Printer::pieces_for`, written out
    let pieces = |length: f64, room: f64, reach: f64| {
        if length <= room + 1e-9 {
            return 1;
        }
        (length / (room - reach) - 1e-9).ceil() as usize
    };
    let model = counted(500.);
    for length in [
        1., 245.9, 246., 246.1, 480., 480.1, 492., 492.1, 733., 4000.,
    ] {
        let edited = model
            .with_parameter(&key("length"), Formula::mm(length))
            .unwrap();
        for (label, reach) in [("false", 0.), ("true", 6.)] {
            let edited = edited.with_choice(&key("tails"), label).unwrap();
            for room in [246., 170.] {
                let count = pieces(length, room, reach);
                let own = edited.with_printer(printer(Some(room)));
                if count > 21 {
                    assert!(own.is_err());
                    continue;
                }
                let own = resolved(&own.unwrap());
                assert_eq!(own.seams.len() + 1, count, "{length} {room} {reach}");
                let is_flat = own.seams.iter().all(|s| s.joint == SeamJoint::Flat);
                assert!(is_flat == (label == "false") || count == 1);
                assert_eq!(own.most_reach, (label == "false").then_some(2.5));
            }
        }
    }
    let turned = resolved(&model);
    assert_eq!(turned.seams.len(), 2);
    let at = turned.seams[0].plane.origin();
    let expected = [5. * 3f64.sqrt(), 5.];
    assert!((at.x - expected[0]).abs() < 1e-12 && (at.y - expected[1]).abs() < 1e-12);

    // a changed bed rebuilds the part that it cuts
    let small = model.with_printer(printer(Some(170.))).unwrap();
    let (_, report) = small.rebuild_from(&model.rebuild().unwrap()).unwrap();
    assert_eq!(report.rebuilt_parts, [key("own")]);
    let unknown = model.with_printer(printer(None)).unwrap_err().to_string();
    assert!(unknown.contains("bed"), "{unknown}");
}

#[test]
fn a_bed_needs_room() {
    for room in [0., -1., f64::NAN, f64::INFINITY] {
        assert!(printer(None).with_bed_room(room).is_err(), "{room}");
    }
}

#[test]
fn joints_outside_of_their_limits_are_refused() {
    let model = |count: f64, diameter: f64| {
        let s = Sizes::default();
        let mut joint = pins(&s, count);
        if let SeamJoint::Pins { diameter: own, .. } = &mut joint {
            *own = Formula::mm(diameter);
        }
        let seams = PlannedSeams::Listed(vec![PlannedSeam {
            plane: PlannedPlane::xy(),
            joint: Picked::always(joint),
        }]);
        s.model_of(split(&s, seams))
    };
    assert!(model(2., 5.).is_ok());
    for (count, diameter) in [(1.5, 5.), (0., 5.), (101., 5.), (2., 0.5), (2., 1001.)] {
        assert!(model(count, diameter).is_err(), "{count} {diameter}");
    }
}

#[test]
fn malformed_structures_have_no_model() {
    let s = Sizes::default();
    let point = || s.at2([1., 1.]);
    let fault = |outline: Result<CurvedOutline, _>| outline.unwrap_err();
    assert_eq!(
        fault(CurvedOutline::new(point(), vec![])),
        OutlineError::Empty
    );
    for first in [PathStroke::TangentArc(point()), PathStroke::Round(s.mm(1.))] {
        assert_eq!(
            fault(CurvedOutline::new(point(), vec![first])),
            OutlineError::NoStrokeBefore
        );
    }
    assert_eq!(
        Picked::<PlannedJoint>::new(s.number(0.), vec![]).unwrap_err(),
        SeamCountError::NoOptions
    );
    for count in [0, MAX_SEAMS + 1] {
        let seam = PlannedSeam {
            plane: PlannedPlane::xy(),
            joint: Picked::always(SeamJoint::Flat),
        };
        let seams = PlannedSeams::Listed(vec![seam; count]);
        assert_eq!(PlannedSplit::new(seams).unwrap_err(), SeamCountError::Seams);
    }

    let why = |own: fn(&Sizes) -> PlannedSolid| {
        let s = Sizes::default();
        let body = own(&s);
        match s.model_of(part("own", body)) {
            Ok(_) => "accepted".into(),
            Err(why) => why.to_string(),
        }
    };
    fn sweep(s: &Sizes, count: usize, path: Wiring<Planned>) -> PlannedSolid {
        let station = |i| Station {
            share: Number(s.number(i as f64)),
            run: Distance(s.mm(0.)),
            outline: Outline(sketch(s).into()),
        };
        SolidOp::SweepBetween {
            stations: (0..count).map(station).collect(),
            path,
            change: StationChange::Eased {},
            up: None,
            wall: StationWall::Solid {},
        }
    }
    fn loft(outlines: Vec<Wiring<Planned>>) -> PlannedSolid {
        filled(Surface::loft(
            outlines,
            [LoftBorder::Free {}, LoftBorder::Free {}],
        ))
    }
    fn rings(s: &Sizes, counts: &[usize], degree: usize) -> PlannedSolid {
        let corners = [[10., 0.], [0., 10.], [-10., 0.], [0., -10.]];
        let row = |z: usize, count: usize| {
            let own = corners[..count].iter();
            own.map(|&[x, y]| s.point([x, y, 5. * z as f64])).collect()
        };
        let rows = counts.iter().enumerate().map(|(z, &count)| row(z, count));
        filled(control_rings(rows.collect(), degree))
    }
    fn combined(s: &Sizes, count: usize) -> PlannedSolid {
        let tool = |_| s.block([1., 1.], 1., [0.; 3]).into();
        SolidOp::Boolean {
            base: s.block([1., 1.], 1., [0.; 3]).into(),
            op: Boolean::Cut,
            tools: (0..count).map(tool).collect(),
        }
    }
    for accepted in [
        why(|s| sweep(s, 2, bent(s))),
        why(|s| loft(vec![bent(s), bent(s)])),
        why(|s| rings(s, &[4, 4], 1)),
        why(|s| combined(s, 1)),
    ] {
        assert_eq!(accepted, "accepted");
    }
    for (found, wanted) in [
        (why(|s| sweep(s, 0, bent(s))), "two of them"),
        (why(|s| sweep(s, 1, bent(s))), "two of them"),
        (why(|s| loft(vec![bent(s)])), "two sections"),
        (why(|s| rings(s, &[4], 1)), "rectangular grid"),
        (why(|s| rings(s, &[4, 3], 1)), "rectangular grid"),
        (why(|s| rings(s, &[2, 2], 1)), "three points"),
        (why(|s| rings(s, &[4, 4], 0)), "degree"),
        (why(|s| combined(s, 0)), "at least one tool"),
        (why(|s| sweep(s, 2, vec![].into())), "two points"),
        (
            why(|s| {
                let points = vec![s.point([1.; 3])];
                sweep(s, 2, vec![Curve::Lines { points }].into())
            }),
            "two points",
        ),
        (
            why(|s| {
                loft(vec![
                    bent(s),
                    vec![Curve::Through { points: vec![] }].into(),
                ])
            }),
            "two points",
        ),
    ] {
        assert!(found.contains(wanted), "{found:?} lacks {wanted:?}");
    }
}

#[test]
fn seams_belong_to_the_whole_part() {
    let flat = || {
        PlannedSplit::new(PlannedSeams::Listed(vec![PlannedSeam {
            plane: PlannedPlane::xy(),
            joint: Picked::always(SeamJoint::Flat),
        }]))
        .unwrap()
    };
    let part = |names: &[&str]| {
        let s = Sizes::default();
        let bodies = names.iter().map(|name| {
            let block = s.block([50., 10.], 5., [0., 0., 0.]);
            (key(name), SolidRecipe::of(key("base"), block))
        });
        let part = PlannedPart::from_recipes(key("own"), bodies.collect()).unwrap();
        s.model_of(part.with_split(flat()))
    };
    let split = part(&["a"]).unwrap().rebuild().unwrap();
    let split = split.split(&key("own")).unwrap().unwrap();
    assert_eq!(split.seams.len(), 1);
    let why = part(&["a", "b"]).unwrap_err();
    assert!(why.to_string().contains("whole solid"), "{why}");
}
