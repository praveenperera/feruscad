//! Choice-driven solids, print intent and assembly checks, also run through project storage.
use feruscad_files::parametric::*;
use feruscad_kernel::{v2, v3};

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn mm(x: f64) -> Formula {
    Formula::mm(x)
}
fn of(s: &str) -> Formula {
    Formula::of(&key(s))
}
fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn rectangle(width: Formula, height: Formula) -> PlannedSketch {
    let center = key("center");
    PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::RoundedRectangle {
            center,
            width,
            height,
            radius: mm(0.),
        },
        vec![],
    )
    .unwrap()
}

fn slab(name: &str, width: Formula, height: Formula, z: Formula) -> PlannedPart {
    let sketch = rectangle(width, mm(10.));
    PlannedPart::single(
        key(name),
        FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                sketch,
                on: PlannedPlane::xy_offset(z),
                height,
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}

pub(crate) fn tray() -> ParametricModel {
    let variants = ["AAA", "AA", "C", "Li18650"];
    let table = |values: [f64; 4]| {
        variants
            .iter()
            .zip(values)
            .map(|(v, x)| (v.to_string(), mm(x)))
            .collect()
    };
    let parameters = Parameters::new(vec![
        (key("margin"), mm(2.)),
        (key("count"), Formula::number(2.)),
    ])
    .unwrap()
    .with_choice(key("battery"), labels(&variants), "AA")
    .unwrap()
    .with_lookup(
        key("cell_dia"),
        key("battery"),
        table([11.1, 15.1, 26.9, 19.2]),
    )
    .unwrap()
    .with_lookup(
        key("pocket_depth"),
        key("battery"),
        table([6., 8., 14., 10.]),
    )
    .unwrap()
    .with_equations(vec![(key("width"), of("cell_dia") + mm(4.))])
    .unwrap();
    let top = of("pocket_depth") + mm(2.);
    let mut part = slab("tray", of("width"), top.clone(), mm(0.));
    part.bodies_mut().next().unwrap().then.push(PlannedFeature {
        name: key("pocket"),
        origin: StepOrigin::Authored,
        work: Work::Pocket {
            on: Support::Plane(PlannedPlane::xy_offset(top)),
            sketch: rectangle(of("cell_dia"), mm(6.)),
            depth: Depth::Blind(of("pocket_depth")),
        },
    });
    part.print_settings = Some(PlannedPrintSettings {
        supports: Some(PlannedSupports::Everywhere),
        pieces: Some(of("count")),
        ..Default::default()
    });
    let s = &mut part.manufacturing;
    s.brim = Some(true);
    s.plate = Some(2);
    s.spot = Some([-of("margin"), of("width")]);
    s.most_overhang = Some(of("margin").squared());
    s.least_contact = Some(of("margin") * mm(10.));
    s.most_reach = Some(of("margin"));
    s.body_gap = Some(of("margin") / Formula::number(10.));
    let req = PlannedRequirement {
        name: key("wide"),
        purpose: Purpose::Functional,
        reason: "fits the cell".into(),
        check: Check::Measured {
            part: key("tray"),
            measurement: Measurement::SizeX,
            limit: Limit::AtLeast,
            size: of("cell_dia"),
        },
    };
    ParametricModel::new(
        key("battery_tray"),
        ModelParts {
            parameters,
            parts: vec![part],
            requirements: vec![req],
            ..Default::default()
        },
    )
    .unwrap()
}

fn checked(m: &ParametricModel, d: f64, h: f64) -> ParametricModel {
    assert_eq!(m.parameters().value(&key("cell_dia")).unwrap().value, d);
    let b = m.rebuild().unwrap();
    let part = &b.parts()[0];
    let half = (d + 4.) / 2.;
    assert!(part.bounds().low.distance_to(v3(-half, -5., 0.)) < 1e-9);
    assert!(part.bounds().high.distance_to(v3(half, 5., h + 2.)) < 1e-9);
    let volume = (d + 4.) * 10. * (h + 2.) - d * 6. * h;
    assert!((part.volume() - volume).abs() < 1e-8);
    assert_eq!(b.model().status(&key("wide")).unwrap(), &Status::Measured);
    b.model().clone()
}

fn stale(m: &ParametricModel, name: &str) {
    assert!(matches!(
        m.status(&key(name)).unwrap(),
        Status::Invalidated { .. }
    ));
}

pub(crate) fn battery(reopen: impl Fn(ParametricModel) -> ParametricModel) {
    let aa = checked(&tray(), 15.1, 8.);
    assert!(
        aa.affected_by(&key("battery"))
            .unwrap()
            .requirements
            .contains(&key("wide"))
    );
    let li = aa.with_choice(&key("battery"), "Li18650").unwrap();
    stale(&li, "wide");
    let li = reopen(checked(&li, 19.2, 10.));
    let li = checked(&li, 19.2, 10.);
    let aaa = li.with_choice(&key("battery"), "AAA").unwrap();
    stale(&aaa, "wide");
    checked(&aaa, 11.1, 6.);
    assert!(aaa.parts()[0].affected_by(aaa.parameters(), &key("margin")));
    let changed = aaa
        .with_parameter_renamed(&key("margin"), &key("edge"))
        .unwrap();
    assert!(!changed.parts()[0].parameters().contains(&key("margin")));
    assert!(changed.with_parameter(&key("edge"), mm(-1.)).is_err());
    assert!(
        changed
            .with_parameter(&key("count"), Formula::number(1.5))
            .is_err()
    );
    let renamed = changed
        .with_parameter_renamed(&key("battery"), &key("cell"))
        .unwrap();
    checked(&renamed.with_choice(&key("cell"), "C").unwrap(), 26.9, 14.);
}

pub(crate) fn starter(reopen: impl Fn(ParametricModel) -> ParametricModel) {
    let printer = Parameters::calibration(0.4, 0.2, 0.1, [-0.1, 0.1, 0.25, 0.4]).unwrap();
    let mut parameters = Parameters::for_printer(
        vec![(key("travel"), mm(3.))],
        printer,
        vec![(key("fixed_gap"), Parameters::gap("loose").unwrap())],
    )
    .unwrap()
    .with_choice(
        key("fit"),
        labels(&["Press", "Snug", "Sliding", "Loose"]),
        "Snug",
    )
    .unwrap()
    .with_fit_gap(key("gap"), key("fit"))
    .unwrap();
    let pair = [key("base"), key("lid")];
    let fit = parameters
        .fit_of(
            key("joint"),
            pair.clone(),
            key("gap"),
            Some([mm(0.), mm(0.), mm(-1.)]),
        )
        .unwrap();
    let fixed = parameters
        .fit_of(
            key("fixed"),
            pair.clone(),
            key("fixed_gap"),
            Some([mm(0.), mm(0.), mm(-1.)]),
        )
        .unwrap();
    let motion = parameters
        .keeps_clear(key("slide"), pair, [mm(0.), mm(0.), of("travel")], mm(1.2))
        .unwrap();
    let mut parts = vec![
        slab("base", mm(10.), mm(2.), mm(0.)),
        slab("lid", mm(10.), mm(2.), mm(3.) + of("gap")),
    ];
    parts[0].manufacturing.auto_brim = true;
    parts[0].manufacturing.auto_supports = true;
    parts[1].manufacturing.brim = Some(false);
    parts[1].print_settings = Some(PlannedPrintSettings {
        supports: Some(PlannedSupports::Off),
        ..Default::default()
    });
    let m = ParametricModel::new(
        key("starter"),
        ModelParts {
            parameters,
            parts,
            requirements: vec![fit, fixed, motion],
            ..Default::default()
        },
    )
    .unwrap();
    let check = |m: ParametricModel, gap: f64, clear: bool| {
        assert_eq!(m.parameters().value(&key("gap")).unwrap().value, gap);
        let b = m.rebuild().unwrap();
        assert!((b.parts()[1].bounds().low.z - 3. - gap).abs() < 1e-9);
        let m = b.model();
        assert_eq!(m.status(&key("joint")).unwrap(), &Status::Measured);
        assert_eq!(m.status(&key("slide")).unwrap() == &Status::Measured, clear);
        m.clone()
    };
    let snug = check(m, 0.1, false);
    assert!(matches!(
        snug.status(&key("fixed")).unwrap(),
        Status::Failed { .. }
    ));
    let sliding = snug.with_choice(&key("fit"), "Sliding").unwrap();
    stale(&sliding, "joint");
    let sliding = check(reopen(sliding), 0.25, true);
    let new = Parameters::calibration(0.4, 0.2, 0.1, [-0.1, 0.08, 0.15, 0.35]).unwrap();
    let edited = sliding.with_printer(new).unwrap();
    stale(&edited, "slide");
    let edited = check(edited, 0.15, false);
    check(
        edited.with_choice(&key("fit"), "Press").unwrap(),
        -0.1,
        false,
    );
    let loose = check(
        edited.with_choice(&key("fit"), "Loose").unwrap(),
        0.35,
        true,
    );
    assert_eq!(loose.status(&key("fixed")).unwrap(), &Status::Measured);
    let through = loose.with_parameter(&key("travel"), mm(-9.)).unwrap();
    stale(&through, "slide");
    check(through, 0.35, false);
}

#[test]
fn selected_geometry() {
    battery(|m| m);
}
#[test]
fn calibrated_clearance() {
    starter(|m| m);
}
#[test]
fn invalid_inputs() {
    assert!(tray().with_choice(&key("battery"), "D").is_err());
    for variants in [vec![], labels(&["a", "a"]), labels(&["b"])] {
        assert!(
            Parameters::default()
                .with_choice(key("x"), variants, "a")
                .is_err()
        );
    }
    let p = Parameters::default()
        .with_choice(key("x"), labels(&["a", "b"]), "a")
        .unwrap();
    assert!(
        p.with_lookup(key("y"), key("x"), vec![("a".into(), mm(1.))])
            .is_err()
    );
    for plate in [0, 37] {
        let mut part = slab("sample", mm(1.), mm(1.), mm(0.));
        part.manufacturing.plate = Some(plate);
        assert!(
            ParametricModel::new(
                key("bad"),
                ModelParts {
                    parts: vec![part],
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
}

#[test]
fn inactive_formulas_follow_renames() {
    let p = Parameters::new(vec![(key("stock"), mm(5.))])
        .unwrap()
        .with_choice(key("shape"), labels(&["small", "big"]), "small")
        .unwrap()
        .with_lookup(
            key("side"),
            key("shape"),
            vec![
                ("small".into(), mm(2.)),
                ("big".into(), of("stock") + mm(1.)),
            ],
        )
        .unwrap();
    let m = ParametricModel::new(
        key("block"),
        ModelParts {
            parameters: p,
            parts: vec![slab("part", of("side"), mm(1.), mm(0.))],
            ..Default::default()
        },
    )
    .unwrap();
    let edited = m
        .with_parameter_renamed(&key("stock"), &key("stock_size"))
        .unwrap()
        .with_parameter(&key("stock_size"), mm(8.))
        .unwrap()
        .with_choice(&key("shape"), "big")
        .unwrap();
    assert_eq!(edited.parameters().value(&key("side")).unwrap().value, 9.);
    assert!(edited.with_parameter(&key("side"), mm(1.)).is_err());
}

#[test]
fn invalid_manufacturing() {
    for edit in 0..6 {
        let mut part = slab("sample", mm(1.), mm(1.), mm(0.));
        let settings = part.print_settings.get_or_insert_default();
        match edit {
            0 => settings.brim = Some(mm(101.)),
            1 => part.manufacturing.body_gap = Some(mm(0.)),
            2 => part.manufacturing.least_contact = Some(mm(1.)),
            3 => part.manufacturing.most_reach = Some(mm(-1.)),
            4 => part.manufacturing.spot = Some([mm(0.), Formula::number(1.)]),
            _ => {
                settings.brim = Some(mm(2.));
                part.manufacturing.auto_brim = true;
            }
        }
        assert!(
            ParametricModel::new(
                key("bad"),
                ModelParts {
                    parts: vec![part],
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
}
