#[path = "freeform_topo.rs"]
pub mod freeform_topo;
#[path = "joinery.rs"]
pub mod joinery;
#[path = "surface_detail.rs"]
pub mod surface_detail;

use feruscad::{
    Direction, FaceName, Loop, Name, OperationKind, Plane, Point3, PunchOptions, Solid, Wire,
    degrees, mm,
};
use feruscad_files::parametric::{Formula, ParametricModel};

pub fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

pub fn plate() -> Solid {
    Solid::block(mm(30.), mm(20.), mm(10.), Point3::ORIGIN)
        .unwrap()
        .named("plate")
        .unwrap()
}

pub fn capture(solid: &Solid) -> ParametricModel {
    solid
        .to_parametric(&Name::new("test-part").unwrap())
        .unwrap()
        .into_complete()
        .unwrap()
}

#[track_caller]
pub fn equivalent(solid: &Solid, model: &ParametricModel) {
    let rebuilt = model.rebuild().unwrap();
    let [part] = rebuilt.parts() else {
        panic!("expected one part")
    };
    let actual = &part.single_body().unwrap().solid;
    let expected = solid.bounds();
    assert!(
        (actual.volume() - solid.volume().in_mm3()).abs() < 1e-2,
        "{} vs {}",
        actual.volume(),
        solid.volume()
    );
    assert!(actual.bounds().low.distance_to(expected.low().into()) < 1e-3);
    assert!(actual.bounds().high.distance_to(expected.high().into()) < 1e-3);
    assert!(actual.centroid().distance_to(solid.centroid().into()) < 1e-3);
    let names: Vec<_> = actual
        .face_names()
        .iter()
        .map(ToString::to_string)
        .collect();
    let mut expected_names = solid.face_names();
    // The IR also names each placement of the disjoint seed.
    if let Some(step) = model.parts()[0].single_body().unwrap().then.last()
        && matches!(step.work, feruscad_files::parametric::Work::Pattern(_))
    {
        expected_names.extend((0..solid.surface_count()).map(|i| format!("{}[{i}]", step.name)));
        expected_names.sort();
    }
    assert_eq!(names, expected_names);
}

fn fixture(kind: OperationKind, size: f64) -> Solid {
    use OperationKind::*;
    let r = mm(size);
    let at = at(0., 0., -6.);
    let cylinder = |at, h| {
        Solid::cylinder(r, mm(h), at)
            .unwrap()
            .named("post")
            .unwrap()
    };
    let stock = plate();
    let face = FaceName::feature("plate");
    let top = stock.named_faces(&face.end()).unwrap();
    let front = stock.named_edges(&face.end(), &face.side(0, 4)).unwrap();
    let drawing = Loop::circle(r).unwrap().drawing();
    let made = match kind {
        Block => {
            return Solid::block(mm(10.), mm(8.), r, at)
                .unwrap()
                .named("stock")
                .unwrap();
        }
        Cylinder => return cylinder(at, 8.),
        ThreadedRod | ThreadCutter => {
            let size = feruscad::ThreadSize {
                diameter: mm(12.),
                pitch: r,
                length: mm(8.),
                clearance: mm(0.2),
            };
            let build = if kind == ThreadedRod {
                Solid::threaded_rod
            } else {
                Solid::thread_cutter
            };
            return build(size, &Default::default())
                .unwrap()
                .named("thread")
                .unwrap();
        }
        Gear => {
            return feruscad::Gear::external(
                &feruscad::GearOptions::new(24, mm(1.5), mm(0.)),
                r,
                None,
            )
            .unwrap()
            .solid()
            .named("gear")
            .unwrap();
        }
        Spring => {
            return feruscad::CompressionSpring::new(
                feruscad::SpringWire::Round(r),
                mm(14.),
                5.,
                feruscad::SpringRise::Pitch(mm(4.)),
            )
            .wind()
            .unwrap()
            .solid()
            .unwrap()
            .named("spring")
            .unwrap();
        }
        Extrude => return drawing.extrude(mm(6.)).unwrap().named("pad").unwrap(),
        Cone => {
            return Solid::cone(r, mm(0.), mm(7.), at)
                .unwrap()
                .named("cone")
                .unwrap();
        }
        Sphere => return Solid::sphere(r, at).unwrap().named("ball").unwrap(),
        Torus => return Solid::torus(mm(5.), r, at).unwrap().named("ring").unwrap(),
        Revolve => {
            return drawing
                .moved((mm(5.), mm(0.)))
                .unwrap()
                .revolve_on(Plane::ground(), Direction::Y, degrees(150.))
                .unwrap()
                .named("turned")
                .unwrap();
        }
        Loft => {
            let end = Loop::circle(mm(3.)).unwrap().drawing();
            let sections = [
                (drawing, Plane::ground()),
                (end, Plane::level(mm(6.)).unwrap()),
            ];
            return Solid::loft(&sections, &Default::default())
                .unwrap()
                .named("loft")
                .unwrap();
        }
        Sweep => {
            let path = Wire::lines(&[at, Point3::ORIGIN]).unwrap();
            return drawing
                .sweep(&path, &Default::default())
                .unwrap()
                .named("swept")
                .unwrap();
        }
        BeveledExtrude => {
            return Loop::rectangle(mm(12.), mm(8.))
                .unwrap()
                .drawing()
                .extrude_beveled(Plane::ground(), mm(6.), r)
                .unwrap()
                .named("bevel")
                .unwrap();
        }
        ThreadRidge => {
            return Solid::thread_ridge(
                mm(4.),
                r,
                mm(6.),
                &feruscad::RidgeOptions {
                    half_width: Some(mm(0.25)),
                    ..Default::default()
                },
            )
            .unwrap()
            .named("ridge")
            .unwrap();
        }
        Blend => {
            let rib = Solid::block(mm(8.), mm(4.), mm(10.), Point3::new(mm(0.), mm(0.), mm(7.)))
                .unwrap()
                .named("rib")
                .unwrap();
            let how = feruscad::Blend::of(r).on_cells(mm(0.25));
            return stock.blend(&rib, &how).unwrap().named("joined").unwrap();
        }
        ShellAround => return stock.shell_around(&top, r).unwrap().named("case").unwrap(),
        Thicken => return stock.thicken(&top, r).unwrap().named("skin").unwrap(),
        Draft => {
            let side = stock.named_faces(&face.side(0, 4)).unwrap();
            return stock
                .draft(side, Plane::level(mm(-5.)).unwrap(), degrees(size))
                .unwrap()
                .named("tilted")
                .unwrap();
        }
        Stretch => {
            return stock
                .stretched(Plane::ground(), r)
                .unwrap()
                .named("longer")
                .unwrap();
        }
        MoveFaces => return stock.move_faces(&top, r).unwrap().named("raised").unwrap(),
        PushFaces => return stock.push_faces(&top, r).unwrap().named("pushed").unwrap(),
        Pipe => {
            let path = Wire::lines(&[at, Point3::ORIGIN]).unwrap();
            return Solid::pipe_along(&path, r).unwrap().named("pipe").unwrap();
        }
        Hull => {
            let ball = Solid::sphere(r, at).unwrap();
            let block = Solid::block(mm(4.), mm(4.), mm(4.), Point3::ORIGIN).unwrap();
            return Solid::hull(&[block, ball]).unwrap().named("hull").unwrap();
        }
        Mirror => return stock.mirrored(Plane::level(r).unwrap()).unwrap(),
        Resize => return stock.scaled(size, 1.5, 0.5, Some(at)).unwrap(),
        Shell => return stock.shell(&top, r).unwrap().named("wall").unwrap(),
        Hollow => return stock.hollow(r).unwrap().named("wall").unwrap(),
        Offset => return stock.offset(r).unwrap().named("outside").unwrap(),
        Join => return stock.join(&cylinder(Point3::ORIGIN, 8.)).unwrap(),
        Cut => return stock.cut(&cylinder(at, 12.)).unwrap(),
        Common => return stock.common(&cylinder(at, 12.)).unwrap(),
        Drill => stock.drill(feruscad::Drill::through(Point3::ORIGIN, -Direction::Z, r)),
        Pocket => stock.pocket(&top, &drawing, mm(3.)),
        Boss => stock.boss(&top, &drawing, mm(3.)),
        Punch => stock.punch(
            &drawing,
            Plane::level(mm(5.)).unwrap(),
            &PunchOptions::default(),
        ),
        Fillet => stock.fillet(&front, r),
        Chamfer => stock.chamfer(&front, r),
        Row | Grid | Circle => {
            let seed = Solid::cylinder(mm(1.), mm(8.), Point3::new(mm(8.), mm(0.), mm(0.)))
                .unwrap()
                .named("post")
                .unwrap();
            let count = size as usize + 2;
            let row = feruscad::Row {
                along: Direction::X,
                count,
                spacing: mm(6.),
            };
            return match kind {
                Row => seed.in_row(row),
                Grid => seed.in_grid(
                    row,
                    feruscad::Row {
                        along: Direction::Y,
                        count: 2,
                        ..row
                    },
                ),
                _ => seed.in_circle(Direction::Z, count),
            }
            .unwrap();
        }
        Move => {
            let bore = feruscad::Drill::through(Point3::ORIGIN, -Direction::Z, mm(3.));
            let bored = stock.drill(bore).unwrap();
            let bored = bored.with_new_faces_named("detail", &stock).unwrap();
            return bored.moved(Point3::new(r, mm(0.), mm(0.))).unwrap();
        }
        _ => panic!("missing replay fixture for {kind:?}"),
    }
    .unwrap();
    made.with_new_faces_named("detail", &stock).unwrap()
}

// Build the edited feature independently of the SDK capture path.
fn advanced_kernel(kind: OperationKind, size: f64) -> Option<feruscad_kernel::Solid> {
    use OperationKind::*;
    use feruscad_kernel as k;

    let plate = plate();
    let stock = plate.kernel();
    let face = FaceName::feature("plate");
    let top = || stock.choose_named(&face.end()).unwrap();
    let ground = || k::Plane::named(k::PlaneName::Xy, 0.).unwrap();
    let tolerance = k::Tolerance::STANDARD;
    Some(match kind {
        Sweep => {
            let path = k::Wire::lines(&[k::v3(0., 0., -6.), k::ORIGIN]).unwrap();
            let section = k::Profile::new(k::Loop::circle(size).unwrap()).unwrap();
            k::sweep(&section, &path, &Default::default()).unwrap()
        }
        BeveledExtrude => {
            let rectangle = k::Loop::rectangle(12., 8., Default::default()).unwrap();
            let drawing: k::Drawing = k::Profile::new(rectangle).unwrap().into();
            drawing
                .on(ground())
                .extrude_beveled(6., size, tolerance)
                .unwrap()
        }
        ThreadRidge => k::thread_ridge(
            4.,
            size,
            6.,
            &k::RidgeOptions {
                half_width: Some(0.25),
                ..Default::default()
            },
        )
        .unwrap(),
        Blend => {
            let rib = k::block(
                k::v3(8., 4., 10.),
                k::BoxPosition::Center(k::v3(0., 0., 7.)),
            )
            .unwrap();
            stock
                .blend(
                    &rib,
                    k::Blend {
                        cell: Some(0.25),
                        ..k::Blend::of(size)
                    },
                )
                .unwrap()
        }
        ShellAround => stock.shell_around(&top(), size, tolerance).unwrap(),
        Thicken => stock.thicken(&top(), size, tolerance).unwrap(),
        Draft => stock
            .draft(
                &stock.choose_named(&face.side(0, 4)).unwrap(),
                k::Plane::named(k::PlaneName::Xy, -5.).unwrap(),
                size,
            )
            .unwrap(),
        Stretch => stock.stretched(ground(), size).unwrap(),
        MoveFaces => stock.move_faces(&top(), size, 0.).unwrap(),
        PushFaces => stock.push_faces(&top(), size).unwrap(),
        _ => return None,
    })
}

pub fn edit_and_replay(kind: OperationKind) {
    if joinery::KINDS.contains(&kind) {
        joinery::replay(kind, Clone::clone);
        return;
    }
    if surface_detail::KINDS.contains(&kind) {
        surface_detail::replay(kind, Clone::clone);
        return;
    }
    if freeform_topo::KINDS.contains(&kind) {
        freeform_topo::replay(kind, Clone::clone);
        return;
    }
    if SAMPLED_KINDS.contains(&kind) {
        sampled_replay(kind, Clone::clone);
        return;
    }
    if RECIPE_KINDS.contains(&kind) {
        recipe_replay(kind, |m| m);
        return;
    }
    let solid = fixture(kind, 1.);
    assert_eq!(solid.construction().operation(), Some(kind));
    let model = capture(&solid);
    equivalent(&solid, &model);
    let part = &model.parts()[0];
    let pattern = matches!(
        kind,
        OperationKind::Row | OperationKind::Grid | OperationKind::Circle
    );
    let value = |size: f64| {
        if pattern {
            Formula::number(size + 2.)
        } else if kind == OperationKind::Draft {
            Formula::degrees(size)
        } else if kind == OperationKind::Resize {
            Formula::number(size)
        } else {
            Formula::mm(size)
        }
    };
    let [(parameter, _)] = &model
        .parameters()
        .formulas()
        .iter()
        .filter(|(_, f)| *f == value(1.))
        .collect::<Vec<_>>()[..]
    else {
        panic!("expected a single driver for {kind:?}");
    };
    let edited = model.with_parameter(parameter, value(2.)).unwrap();
    let expected = fixture(kind, 2.);
    let grown = (expected.volume().in_mm3() - solid.volume().in_mm3()).abs();
    let moved = expected.centroid().distance_to(solid.centroid());
    match kind {
        OperationKind::Mirror => assert!(grown < 1e-6 && (moved.in_mm() - 2.).abs() < 1e-6),
        OperationKind::Move => assert!(grown < 1e-6 && (moved.in_mm() - 1.).abs() < 1e-6),
        _ => assert!(grown > 0.1, "{kind:?}"),
    }
    equivalent(&expected, &edited);
    let body = part.single_body().unwrap();
    if let Some(direct) = advanced_kernel(kind, 2.) {
        assert!(
            body.first.work.advanced().is_some()
                || body
                    .then
                    .last()
                    .is_some_and(|step| step.work.advanced().is_some())
        );
        let rebuilt = edited.rebuild().unwrap();
        let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
        assert_eq!(actual.volume(), direct.volume(), "{kind:?}");
        assert_eq!(actual.bounds(), direct.bounds(), "{kind:?}");
        assert_eq!(actual.centroid(), direct.centroid(), "{kind:?}");
        assert_eq!(
            actual.topology().unwrap().faces().len(),
            direct.topology().unwrap().faces().len(),
            "{kind:?}"
        );
    }
    let id = model.body_id(&part.name, &body.name).unwrap();
    assert_eq!(edited.body_id(&part.name, &body.name), Some(id));
    for step in body.members() {
        let id = model.feature_id(&part.name, &body.name, step.name).unwrap();
        assert_eq!(
            edited.feature_id(&part.name, &body.name, step.name),
            Some(id)
        );
    }
    if pattern {
        assert!(matches!(
            body.then.last().unwrap().work,
            feruscad_files::parametric::Work::Pattern(_)
        ));
    }
    let last = body.members().last().unwrap().name;
    assert_eq!(
        model.affected_by(parameter).unwrap().features,
        [(part.name.clone(), body.name.clone(), last.clone())].into()
    );
}

pub const RECIPE_KINDS: &[OperationKind] = {
    use OperationKind::*;
    &[
        RoundedPipe,
        ExtrudeTo,
        Minkowski,
        Bar,
        Frame,
        Roof,
        GearDrive,
        StepDrive,
        PlanetaryGears,
        Split,
        FilletEach,
        VaryingFillet,
        UnevenChamfer,
        RemoveFaces,
        Raised,
        Engraved,
        Pierced,
    ]
};

fn recipe_fixture(kind: OperationKind, size: f64) -> Solid {
    use OperationKind::*;
    use feruscad::{Across, Font, RadiusAt, edges};
    let r = mm(size);
    let stock = || {
        Solid::block(
            mm(if kind == RemoveFaces { size } else { 30. }),
            mm(20.),
            mm(10.),
            Point3::ORIGIN,
        )
        .unwrap()
        .named("plate")
        .unwrap()
    };
    let edge = |s: &Solid| s.find_edges(&edges().at(at(0., -10., 5.))).unwrap();
    let a = Point3::ORIGIN;
    let b = at(10., 0., 0.);
    let c = at(10., 12., 0.);
    match kind {
        RoundedPipe => Solid::rounded_pipe_along(
            &[a.into(), b.into(), c.into()],
            r,
            &Loop::circle(mm(0.6)).unwrap().drawing(),
        ),
        ExtrudeTo => Loop::rectangle(mm(4.), mm(4.))
            .unwrap()
            .drawing()
            .extrude_to(Plane::level(mm(-12.)).unwrap(), &stock(), r),
        Minkowski => stock().grown_by(&Solid::block(mm(4.), mm(3.), r, a).unwrap()),
        Bar => feruscad::Bar::new(a, b, r).solid(),
        Frame => Solid::frame(
            &[feruscad::Bar::new(a, b, r), feruscad::Bar::new(b, c, r)],
            &Default::default(),
        ),
        Roof => Loop::rectangle(mm(12.), mm(10.))
            .unwrap()
            .drawing()
            .roof(degrees(size)),
        GearDrive => Solid::gear_drive(20, 12, mm(2.), r, mm(0.2)),
        StepDrive => Solid::step_drive(6, r, mm(6.)),
        PlanetaryGears => Solid::planetary_gears(15, 12, 3, mm(3.), r, mm(0.2)),
        Split => {
            return stock()
                .halved(Plane::level(r).unwrap())
                .unwrap()
                .front
                .unwrap();
        }
        FilletEach => {
            let s = stock();
            s.fillet_each(&[
                (edge(&s), r),
                (s.find_edges(&edges().at(at(0., 10., 5.))).unwrap(), mm(0.8)),
            ])
        }
        VaryingFillet => {
            let s = stock();
            s.fillet_varying(
                &edge(&s),
                &[
                    RadiusAt {
                        part: 0.,
                        radius: r,
                    },
                    RadiusAt {
                        part: 1.,
                        radius: mm(2.),
                    },
                ],
            )
        }
        UnevenChamfer => {
            let s = stock();
            s.chamfer_from(
                &edge(&s),
                &s.named_faces(&FaceName::feature("plate").end()).unwrap(),
                r,
                Across::Far(mm(2.)),
            )
        }
        RemoveFaces => {
            let s = stock();
            let rounded = s
                .fillet_each(&[(edge(&s), mm(1.))])
                .unwrap()
                .with_new_faces_named("round", &s)
                .unwrap();
            rounded.without_faces(&rounded.named_faces(&FaceName::feature("round")).unwrap())
        }
        Raised | Engraved | Pierced => {
            let s = stock();
            let skin = s.skin_at(at(-4., -4., 5.), Direction::Y).unwrap();
            let font = Font::parse(include_bytes!(
                "../../../../fonts/inter/Inter-Bold-subset.ttf"
            ))
            .unwrap();
            let text = font.draw("H", r).unwrap();
            match kind {
                Raised => s.raised(&text, &skin, mm(1.)),
                Engraved => s.engraved(&text, &skin, mm(1.)),
                _ => s.pierced(&text, &skin),
            }
        }
        _ => unreachable!(),
    }
    .unwrap()
}

pub fn recipe_replay(kind: OperationKind, reopen: impl FnOnce(ParametricModel) -> ParametricModel) {
    use OperationKind::*;
    use feruscad::{Design, Part, Printer, Requirement, Status};
    let size = match kind {
        RemoveFaces => 30.,
        Roof => 40.,
        StepDrive => 50.,
        GearDrive => 3.,
        PlanetaryGears => 5.,
        Raised | Engraved | Pierced => 6.,
        RoundedPipe => 3.,
        _ => 1.25,
    };
    let value = |x| {
        if kind == Roof {
            Formula::degrees(x)
        } else {
            Formula::mm(x)
        }
    };
    let solid = recipe_fixture(kind, size);
    assert_eq!(solid.construction().operation(), Some(kind));
    let part = Part::new("sample", &solid).unwrap();
    let room = Requirement::fits_in(&part, (mm(500.), mm(500.), mm(500.))).unwrap();
    let design = Design::new(&Printer::unmeasured(), vec![part], vec![], vec![room]).unwrap();
    let model = reopen(design.to_parametric().unwrap().into_complete().unwrap());
    assert!(model.parts()[0].first_recipe().is_some());
    let check = |model: &ParametricModel, expected: &Solid| {
        let rebuilt = model.rebuild().unwrap();
        let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
        assert!(
            (actual.volume() - expected.volume().in_mm3()).abs() < 1e-5,
            "{kind:?}"
        );
        assert!(
            actual
                .bounds()
                .low
                .distance_to(expected.bounds().low().into())
                < 1e-6
        );
        assert!(
            actual
                .bounds()
                .high
                .distance_to(expected.bounds().high().into())
                < 1e-6
        );
        assert_eq!(rebuilt.model().requirements().len(), 3);
        assert!(
            rebuilt
                .model()
                .requirements()
                .all(|(_, s)| *s == Status::Measured)
        );
        rebuilt
    };
    let built = check(&model, &solid);
    let keys = model
        .parameters()
        .formulas()
        .iter()
        .filter(|(_, f)| *f == value(size))
        .map(|(k, _)| k)
        .collect::<Vec<_>>();
    assert_eq!(keys.len(), 1, "{kind:?}");
    let changed = size * 1.2;
    let edited = built
        .model()
        .with_parameter(keys[0], value(changed))
        .unwrap();
    assert!(
        edited
            .requirements()
            .all(|(_, s)| matches!(s, Status::Invalidated { .. }))
    );
    let expected = recipe_fixture(kind, changed);
    assert!(
        (expected.volume().in_mm3() - solid.volume().in_mm3()).abs() > 1e-4,
        "{kind:?}"
    );
    check(&edited, &expected);
}

pub const SAMPLED_KINDS: &[OperationKind] = {
    use OperationKind::*;
    &[
        Polyhedron,
        PointHull,
        Relief,
        ReliefCut,
        VoxelJoin,
        VoxelCut,
        VoxelCommon,
        VoxelOffset,
        VoxelShell,
        Lattice,
        Infill,
        AnyShell,
        AnyHollow,
        AnyShellAround,
        AnyOffset,
        Simplify,
        FewerTriangles,
    ]
};

fn sampled_fixture(kind: OperationKind, width: feruscad::Dim<feruscad::Length>) -> Solid {
    use OperationKind::*;
    use feruscad::{Fewer, Implicit as Field, LatticeSurface, Sampling};
    let points = [
        Point3::ORIGIN,
        at(6., 0., 0.),
        at(0., 6., 0.),
        at(0., 0., 5.),
    ];
    let heights = [vec![mm(0.), mm(1.)], vec![mm(0.5), mm(0.)]];
    let stock = || {
        Solid::block_dim(&width, mm(6.), mm(6.), Point3::ORIGIN)
            .unwrap()
            .named("stock")
            .unwrap()
    };
    let tool = || Solid::block_dim(mm(5.), mm(4.), &width / 2., at(2., 0., 0.)).unwrap();
    let grid = Sampling::across(12).unwrap().padded(3).unwrap();
    let cells = Sampling::cell(mm(0.5)).unwrap().padded(2).unwrap();
    let lattice = || Field::lattice(LatticeSurface::Gyroid, mm(8.), mm(1.2)).unwrap();
    let top = |s: &Solid| s.named_faces(&FaceName::feature("stock").end()).unwrap();
    match kind {
        Polyhedron => Solid::polyhedron(
            &points,
            &[vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![2, 0, 3]],
        ),
        PointHull => Solid::hull_of_points(&points),
        Relief => Solid::relief(&heights, mm(3.), mm(4.), mm(1.)),
        ReliefCut => stock().relief_cut(
            Plane::level_dim(&width / 2. - mm(0.5)).unwrap(),
            &heights,
            mm(2.),
            mm(2.),
            mm(1.),
        ),
        VoxelJoin => stock().voxel_join(&tool(), grid),
        VoxelCut => stock().voxel_cut(&tool(), cells),
        VoxelCommon => stock().voxel_common(&tool(), grid),
        VoxelOffset => stock().voxel_offset(mm(0.75), grid),
        VoxelShell => stock().voxel_shell(mm(1.3), cells),
        Lattice => stock().latticed(&lattice(), cells),
        Infill => stock().infilled(&lattice(), mm(1.25), cells),
        AnyShell | AnyShellAround => {
            let s = stock();
            let open = top(&s);
            return if kind == AnyShell {
                s.any_shell(open, mm(1.), Some(mm(0.25)))
            } else {
                s.any_shell_around(open, mm(1.), None)
            }
            .unwrap()
            .solid;
        }
        AnyHollow => return stock().any_hollow(mm(1.), None).unwrap().solid,
        AnyOffset => return stock().any_offset(mm(-0.5), Some(mm(0.2))).unwrap().solid,
        Simplify => stock().simplified(),
        FewerTriangles => {
            return Solid::sphere_dim(&width / 3., Point3::ORIGIN)
                .unwrap()
                .with_fewer_triangles(Fewer::within(mm(0.1)).keep_edges(degrees(45.)))
                .unwrap()
                .solid;
        }
        _ => unreachable!(),
    }
    .unwrap()
}

pub fn sampled_parity(model: &ParametricModel, expected: &Solid) {
    let built = model.rebuild().unwrap();
    let actual = &built.parts()[0].single_body().unwrap().solid;
    assert!((actual.volume() - expected.volume().in_mm3()).abs() < 1e-5);
    assert!(
        actual
            .bounds()
            .low
            .distance_to(expected.bounds().low().into())
            < 1e-6
    );
    assert!(
        actual
            .bounds()
            .high
            .distance_to(expected.bounds().high().into())
            < 1e-6
    );
    assert!(actual.centroid().distance_to(expected.centroid().into()) < 1e-6);
}

pub fn sampled_replay(kind: OperationKind, reopen: impl Fn(&ParametricModel) -> ParametricModel) {
    use OperationKind::*;
    let mut scope = feruscad::ParamScope::new();
    let width = scope.declare("width", mm(6.), mm(5.)..=mm(8.)).unwrap();
    let solid = sampled_fixture(kind, (&width).into());
    assert_eq!(solid.construction().operation(), Some(kind));
    // Fixed point and height arrays stay literal. Drive the section through them.
    let section = |solid: Solid, width: feruscad::Dim<feruscad::Length>| {
        if matches!(kind, Polyhedron | PointHull | Relief) {
            solid
                .halved_dim(Plane::level_dim(width / 10.).unwrap())
                .unwrap()
                .front
                .unwrap()
        } else {
            solid
        }
    };
    if matches!(kind, Polyhedron | PointHull | Relief) {
        sampled_parity(&reopen(&capture(&solid)), &solid);
    }
    let solid = section(solid, (&width).into());
    let model = solid
        .to_parametric_in(&Name::new("sample").unwrap(), &scope)
        .unwrap()
        .into_complete()
        .unwrap();
    let model = reopen(&model);
    sampled_parity(&model, &solid);
    let edited = model.with_parameter(width.key(), Formula::mm(7.)).unwrap();
    let fresh = section(sampled_fixture(kind, mm(7.).into()), mm(7.).into());
    assert_ne!(solid.volume(), fresh.volume(), "{kind:?}");
    sampled_parity(&reopen(&edited), &fresh);
}
