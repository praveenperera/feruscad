//! Compare mechanical and print-setting edits in the shared IR with fresh SDK builds.

use feruscad::{
    Brim, CompressionSpring, Design, Gear, GearHand, GearOptions, Hand, Part, Point3, Printer,
    Relief, Solid, SpringRise, SpringWire, Supports, ThreadOptions, ThreadSize, ToothLean,
    ToothPlane, Undercut, degrees, mm,
};
use feruscad_files::parametric::{
    FirstWork, Formula, Key, Operand, ParametricModel, PlannedMechanical, PlannedSupports, Work,
};

fn design(part: Part) -> Design {
    Design::new(&Printer::unmeasured(), vec![part], vec![], vec![]).unwrap()
}

fn capture(part: Part) -> ParametricModel {
    design(part)
        .to_parametric()
        .unwrap()
        .into_complete()
        .unwrap()
}

fn parameter<'a>(model: &'a ParametricModel, label: &str) -> &'a Key {
    let mut found = model
        .parameters()
        .formulas()
        .iter()
        .filter(|(key, _)| key.as_str().split_once('_').unwrap().1 == label);
    let key = &found.next().expect("missing dimension").0;
    assert!(found.next().is_none(), "ambiguous {label}");
    key
}

#[track_caller]
fn same(model: &ParametricModel, fresh: &Solid) {
    let rebuilt = model.rebuild().unwrap();
    let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
    let expected = fresh.kernel();
    assert_eq!(actual.volume(), expected.volume());
    assert_eq!(actual.bounds().low, expected.bounds().low);
    assert_eq!(actual.bounds().high, expected.bounds().high);
    assert_eq!(actual.centroid(), expected.centroid());
}

fn exercise<const N: usize>(
    labels: [&str; N],
    nominal: [f64; N],
    edits: [f64; N],
    make: impl Fn([f64; N]) -> feruscad::Result<Solid>,
) -> ParametricModel {
    let stock = make(nominal).unwrap();
    let model = capture(Part::new("sample", &stock).unwrap());
    same(&model, &stock);
    for (i, label) in labels.iter().enumerate() {
        let key = parameter(&model, label);
        let mut amount = model.parameters().value(key).unwrap();
        assert_eq!(amount.value, nominal[i]);
        amount.value = edits[i];
        let edited = model.with_parameter(key, Formula::fixed(amount)).unwrap();
        let mut sizes = nominal;
        sizes[i] = edits[i];
        same(&edited, &make(sizes).unwrap());

        sizes[i] = 0.;
        assert!(make(sizes).is_err(), "{label}");
        amount.value = 0.;
        assert!(
            !model
                .with_parameter(key, Formula::fixed(amount))
                .is_ok_and(|edited| edited.rebuild().is_ok()),
            "{label}"
        );
    }
    model
}

#[test]
fn rod_cutter_and_tapped_block() {
    for (cutter, nut) in [(false, false), (true, false), (true, true)] {
        let model = exercise(
            ["diameter", "pitch", "length"],
            [12., 2., 10.],
            [10., 1.5, 8.],
            |[diameter, pitch, length]| {
                let size = ThreadSize {
                    diameter: mm(diameter),
                    pitch: mm(pitch),
                    length: mm(length),
                    clearance: mm(0.2),
                };
                let options = ThreadOptions {
                    hand: Hand::Left,
                    ..Default::default()
                };
                if !cutter {
                    return Solid::threaded_rod(size, &options);
                }
                let tool = Solid::thread_cutter(size, &options)?;
                if nut {
                    Solid::block(mm(20.), mm(20.), mm(10.), Point3::ORIGIN)?.cut(&tool)
                } else {
                    Ok(tool)
                }
            },
        );
        let body = model.parts()[0].single_body().unwrap();
        if nut {
            assert!(matches!(
                body.then[0].work,
                Work::Boolean {
                    tool: Operand::Mechanical(PlannedMechanical::ThreadCutter {
                        left_hand: true,
                        ..
                    }),
                    ..
                }
            ));
        } else {
            assert!(matches!(body.first.work, FirstWork::Mechanical(_)));
        }
    }
}

#[test]
fn custom_thread_profiles() {
    for cutter in [false, true] {
        exercise(
            ["pitch", "crest", "root", "depth"],
            [4.5, 0.18, 0.2, 1.2],
            [5., 0.25, 0.1, 0.9],
            |[pitch, crest, root, depth]| {
                let size = ThreadSize {
                    diameter: mm(14.),
                    pitch: mm(pitch),
                    length: mm(10.),
                    clearance: mm(0.2),
                };
                let options = ThreadOptions {
                    crest,
                    root,
                    depth: Some(mm(depth)),
                    lead_in: false,
                    ..Default::default()
                };
                if cutter {
                    Solid::thread_cutter(size, &options)
                } else {
                    Solid::threaded_rod(size, &options)
                }
            },
        );
    }
}

#[test]
fn spur_and_ring_gear() {
    for internal in [false, true] {
        let model = exercise(
            ["module", "teeth", "thickness"],
            [1., 24., 3.],
            [1.5, 30., 5.],
            |[module, teeth, width]| {
                let options = GearOptions {
                    pressure_angle: degrees(22.),
                    root_clearance: 0.3,
                    ..GearOptions::new(teeth as usize, mm(module), mm(0.))
                };
                let gear = if internal {
                    Gear::ring(&options, mm(width), mm(3.))
                } else {
                    Gear::external(&options, mm(width), None)
                }?;
                Ok(gear.solid().clone())
            },
        );
        assert!(
            model
                .with_parameter(parameter(&model, "teeth"), Formula::number(24.5))
                .is_err()
        );
    }
}

#[test]
fn a_gear_keeps_every_option() {
    for internal in [false, true] {
        exercise(
            ["module", "teeth", "thickness"],
            [1., 14., 6.],
            [1.5, 16., 8.],
            |[module, teeth, width]| {
                let options = GearOptions {
                    pressure_angle: degrees(22.),
                    root_clearance: 0.3,
                    shift: 0.05,
                    tip_cut: 0.1,
                    lean: ToothLean::Helical {
                        by: degrees(10.),
                        hand: GearHand::Left,
                    },
                    measured: ToothPlane::Transverse,
                    undercut: Undercut::Allowed,
                    ..GearOptions::new(teeth as usize, mm(module), mm(0.12))
                };
                let gear = if internal {
                    Gear::ring(&options, mm(width), mm(3.))
                } else {
                    Gear::external(&options, mm(width), None)
                }?;
                Ok(gear.solid().clone())
            },
        );
    }
}

#[test]
fn compression_spring() {
    let make = |[wire, coil, turns, pitch]: [f64; 4]| {
        CompressionSpring::new(
            SpringWire::Round(mm(wire)),
            mm(coil),
            turns,
            SpringRise::Pitch(mm(pitch)),
        )
        .wind()?
        .solid()
    };
    let model = exercise(
        ["wire_diameter", "coil_diameter", "turns", "pitch"],
        [2., 20., 3., 5.],
        [1.5, 18., 3.5, 6.],
        make,
    );
    assert!(make([2., 20., 3., 1.]).is_err());
    assert!(
        model
            .with_parameter(parameter(&model, "pitch"), Formula::mm(1.))
            .unwrap()
            .rebuild()
            .is_err()
    );
}

fn block() -> Solid {
    Solid::block(mm(20.), mm(20.), mm(10.), Point3::ORIGIN).unwrap()
}

#[test]
fn print_settings_survive_edits() {
    for (supports, planned) in [
        (Supports::FromBed, PlannedSupports::FromBed),
        (Supports::Off, PlannedSupports::Off),
        (Supports::Everywhere, PlannedSupports::Everywhere),
    ] {
        let make = |pieces, brim, relief| {
            Part::new("sample", &block())?
                .with_supports(supports)?
                .with_pieces(pieces)?
                .with_brim(Brim::Width(mm(brim)))?
                .with_relief(Relief::By(mm(relief)))
        };
        let mut model = capture(make(2, 2., 0.1).unwrap());
        for (pieces, brim, relief, change) in [
            (2, 2., 0.1, None),
            (3, 2., 0.1, Some(("pieces", Formula::number(3.)))),
            (3, 4., 0.1, Some(("brim", Formula::mm(4.)))),
            (3, 4., 0.3, Some(("first_layer_relief", Formula::mm(0.3)))),
        ] {
            if let Some((label, value)) = change {
                model = model
                    .with_parameter(parameter(&model, label), value)
                    .unwrap();
            }
            let fresh = make(pieces, brim, relief).unwrap();
            same(&model, fresh.bodies()[0].solid());
            let rebuilt = model.rebuild().unwrap();
            let settings = rebuilt.model().parts()[0].print_settings.as_ref().unwrap();
            assert_eq!(settings.supports, Some(planned));
            assert_eq!(
                Some(settings),
                capture(fresh).parts()[0].print_settings.as_ref()
            );
            let value = |f: &Option<Formula>| {
                model
                    .parameters()
                    .value_of(f.as_ref().unwrap())
                    .unwrap()
                    .value
            };
            assert_eq!(value(&settings.pieces), pieces as f64);
            assert_eq!(value(&settings.brim), brim);
            assert_eq!(value(&settings.first_layer_relief), relief);
        }
        for (label, invalid, part) in [
            ("pieces", Formula::number(0.), make(0, 2., 0.1)),
            ("brim", Formula::mm(-1.), make(2, -1., 0.1)),
            ("first_layer_relief", Formula::mm(-1.), make(2, 2., -1.)),
        ] {
            assert!(part.is_err());
            assert!(
                model
                    .with_parameter(parameter(&model, label), invalid)
                    .is_err()
            );
        }
    }
}

#[test]
fn walls_and_infill_survive_edits() {
    let make = |walls, infill| {
        Part::new("sample", &block())?
            .with_walls(walls)?
            .with_infill(infill)
    };
    let mut model = capture(make(4, 20).unwrap());
    for (walls, infill, change) in [
        (4, 20, None),
        (6, 20, Some(("walls", 6.))),
        (6, 0, Some(("infill", 0.))),
    ] {
        if let Some((label, value)) = change {
            let name = parameter(&model, label).clone();
            model = model.with_parameter(&name, Formula::number(value)).unwrap();
        }
        let settings = model.parts()[0].print_settings.as_ref().unwrap();
        assert_eq!(
            Some(settings),
            capture(make(walls, infill).unwrap()).parts()[0]
                .print_settings
                .as_ref()
        );
        let value = |f: &Option<Formula>| {
            let found = model.parameters().value_of(f.as_ref().unwrap());
            found.unwrap().value
        };
        assert_eq!(value(&settings.walls), walls as f64);
        assert_eq!(value(&settings.infill), infill as f64);
    }
    for (label, invalid) in [
        ("walls", 0.),
        ("walls", 2.5),
        ("walls", 101.),
        ("infill", -1.),
        ("infill", 101.),
    ] {
        let name = parameter(&model, label);
        assert!(
            model
                .with_parameter(name, Formula::number(invalid))
                .is_err(),
            "{label} {invalid}"
        );
    }
}

#[test]
fn off_and_automatic_brim_are_explicit() {
    let base = Part::new("sample", &block()).unwrap();
    let model = capture(base.with_brim(Brim::Off).unwrap());
    assert_eq!(model.parts()[0].manufacturing.brim, Some(false));
    let auto = base
        .with_brim(Brim::Auto)
        .unwrap()
        .with_relief(Relief::ByPrinter)
        .unwrap()
        .with_supports(Supports::Off)
        .unwrap();
    let partial = design(auto)
        .to_parametric()
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert_eq!(partial.omissions().len(), 1);
    assert_eq!(
        partial.into_partial_model().parts()[0]
            .print_settings
            .as_ref()
            .unwrap()
            .supports,
        Some(PlannedSupports::Off)
    );
}

#[test]
fn unsupported_shapes_are_never_replayed_as_default_primitives() {
    let gear = Gear::external(&GearOptions::new(24, mm(1.), mm(0.)), mm(3.), Some(mm(4.))).unwrap();
    let mut spring = CompressionSpring::new(
        SpringWire::Round(mm(2.)),
        mm(20.),
        3.,
        SpringRise::Pitch(mm(5.)),
    );
    spring.hand = Hand::Left;
    for solid in [
        gear.solid().clone(),
        spring.wind().unwrap().solid().unwrap(),
    ] {
        assert!(
            solid
                .to_parametric(&feruscad::Name::new("sample").unwrap())
                .is_err()
        );
    }
}

#[test]
fn free_length_drives_closed_ground_pitch() {
    exercise(
        ["wire_diameter", "length", "turns"],
        [2., 24., 3.],
        [1.5, 20., 3.5],
        |[wire, length, turns]| {
            CompressionSpring::new(
                SpringWire::Round(mm(wire)),
                mm(20.),
                turns,
                SpringRise::Length(mm(length)),
            )
            .wind()?
            .solid()
        },
    );
}

#[test]
fn shifted_mechanical_tools_keep_their_own_plane() {
    let stock = Solid::block(mm(60.), mm(60.), mm(60.), Point3::ORIGIN).unwrap();
    let gear = GearOptions::new(24, mm(1.), mm(0.));
    let thread = ThreadSize {
        diameter: mm(12.),
        pitch: mm(2.),
        length: mm(10.),
        clearance: mm(0.2),
    };
    let spring = CompressionSpring::new(
        SpringWire::Round(mm(2.)),
        mm(20.),
        3.,
        SpringRise::Pitch(mm(5.)),
    );
    for tool in [
        Solid::threaded_rod(thread, &ThreadOptions::default()).unwrap(),
        Gear::external(&gear, mm(3.), None).unwrap().solid().clone(),
        Gear::ring(&gear, mm(3.), mm(3.)).unwrap().solid().clone(),
        spring.wind().unwrap().solid().unwrap(),
    ] {
        let tool = tool.moved(Point3::new(mm(2.), mm(3.), mm(-1.))).unwrap();
        let solid = stock.common(&tool).unwrap();
        let model = capture(Part::new("sample", &solid).unwrap());
        let body = model.parts()[0].single_body().unwrap();
        assert!(matches!(
            body.then[0].work,
            Work::Boolean {
                tool: Operand::Mechanical(_),
                ..
            }
        ));
        same(&model, &solid);
    }
}
