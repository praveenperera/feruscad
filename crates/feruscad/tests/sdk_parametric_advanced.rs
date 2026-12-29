//! Advanced SDK features survive project storage and edits without SDK recipes.
#![cfg(not(target_arch = "wasm32"))]

// The workspace project crate depends on the SDK for its tests. Exercise its
// actual disk and model codecs here without adding a package dependency.
#[path = "../../project/src"]
#[allow(
    dead_code,
    unused_imports,
    unfulfilled_lint_expectations,
    reason = "the project library is a private module here, so its public exports and documentation lints differ"
)]
mod feruscad_project {
    pub(crate) mod archive;
    pub(crate) mod artifact;
    pub(crate) mod digest;
    pub(crate) mod disk;
    pub(crate) mod file_name;
    pub(crate) mod json;
    pub(crate) mod ledger;
    pub(crate) mod limits;
    pub(crate) mod manifest;
    pub(crate) mod model;
    pub(crate) mod open;
    pub(crate) mod project;
    pub(crate) mod report;
    pub(crate) mod save;
    pub(crate) mod verification;
}
// The project modules refer to each other through crate::.
use feruscad_project::disk::{open_project, save_project};
use feruscad_project::project::{Project, ProjectParts, Sources};
use feruscad_project::*;

use feruscad::{
    Blend, Dim, Direction, DrawingAt, FaceName, Formula, Hand, Length, Loop, Name, OperationKind,
    ParamScope, ParametricModel, Plane, Point3, RidgeOptions, Solid, SweepChange, SweepOptions,
    SweepTwist, Wire, degrees, edges, faces, mm,
};
use feruscad_files::parametric::{
    PlannedAdvancedOp as Op, PlannedAdvancedShape as Shape, PlannedEdgeFilter as Filter,
    PlannedLoop, PlannedProfile2d,
};

fn reopen(model: &ParametricModel) -> ParametricModel {
    let entry = "main.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(entry, [("main.fcad".parse().unwrap(), b"// SDK".to_vec())]).unwrap(),
        model: model.clone(),
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.fcadproj");
    save_project(&project, &path).unwrap();
    let back = open_project(&path).unwrap().project;
    assert_eq!(model.parts(), back.model().parts());
    assert_eq!(model.parameters(), back.model().parameters());
    back.model().clone()
}

#[track_caller]
fn same(model: &ParametricModel, direct: &Solid) {
    let rebuilt = model.rebuild().unwrap();
    let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
    let expected = direct.kernel();
    assert!(
        (actual.volume() - expected.volume()).abs() < 1e-8,
        "{} vs {}",
        actual.volume(),
        expected.volume()
    );
    for (a, b) in [
        (actual.bounds().low, expected.bounds().low),
        (actual.bounds().high, expected.bounds().high),
        (actual.centroid(), expected.centroid()),
    ] {
        assert!(a.distance_to(b) < 1e-9, "{a:?} vs {b:?}");
    }
    assert_eq!(
        actual.topology().unwrap().faces().len(),
        expected.topology().unwrap().faces().len()
    );
}

fn capture(solid: &Solid, scope: &ParamScope) -> ParametricModel {
    solid
        .to_parametric_in(&Name::new("sample").unwrap(), scope)
        .unwrap()
        .into_complete()
        .unwrap()
}

#[track_caller]
fn check(model: &ParametricModel, before: &Solid, name: &str, value: Formula, after: &Solid) {
    assert!(
        (before.kernel().volume() - after.kernel().volume()).abs() > 1e-6
            || before
                .kernel()
                .centroid()
                .distance_to(after.kernel().centroid())
                > 1e-6
    );
    let back = reopen(model);
    same(&back, before);
    let edited = back.with_parameter(&name.parse().unwrap(), value).unwrap();
    same(&edited, after);
    same(&reopen(&edited), after);
}

fn stock() -> Solid {
    Solid::block(mm(20.), mm(16.), mm(8.), Point3::ORIGIN)
        .unwrap()
        .named("base-plate")
        .unwrap()
}

fn path() -> Wire {
    Wire::lines(&[Point3::ORIGIN, (mm(0.), mm(0.), mm(12.)).into()]).unwrap()
}

fn build(kind: OperationKind, d: Dim<Length>) -> Solid {
    use OperationKind::*;
    let base = stock();
    let top = base
        .named_faces(&FaceName::feature("base-plate").end())
        .unwrap();
    match kind {
        Sweep => {
            let options = SweepOptions {
                up: Direction::X,
                ..Default::default()
            };
            Loop::rectangle_dim(&d * 2., mm(4.))
                .unwrap()
                .drawing()
                .sweep(&path(), &options)
        }
        BeveledExtrude => {
            let plane = Plane::facing((mm(2.), mm(-3.), mm(4.)), Direction::X).unwrap();
            Loop::rectangle(mm(12.), mm(8.))
                .unwrap()
                .drawing()
                .extrude_beveled_dim(plane, &d + mm(6.), &d / 2.)
        }
        ThreadRidge => Solid::thread_ridge_dim(
            mm(4.),
            &d,
            mm(5.),
            &RidgeOptions {
                crest: mm(0.08),
                ..Default::default()
            },
        ),
        Blend => {
            let rib = Solid::block_dim(&d + mm(4.), mm(4.), mm(10.), Point3::ORIGIN)
                .unwrap()
                .moved((mm(0.), mm(0.), mm(5.)))
                .unwrap();
            base.blend(&rib, &feruscad::Blend::of(&d).on_cells(&d / 5.))
        }
        ShellAround => base.shell_around_dim(&top, &d),
        Thicken => base.thicken_dim(&top, -&d),
        Stretch => base.stretch_dim(Direction::X, &d / 2., -&d),
        MoveFaces => base.move_all_faces_dim(&top, &d, -&d / 4.),
        PushFaces => base.push_faces_dim(&top, &d),
        _ => unreachable!(),
    }
    .unwrap()
}

#[test]
fn advanced_features_follow_length_edits() {
    use OperationKind::*;
    for kind in [
        Sweep,
        BeveledExtrude,
        ThreadRidge,
        Blend,
        ShellAround,
        Thicken,
        Stretch,
        MoveFaces,
        PushFaces,
    ] {
        let mut scope = ParamScope::new();
        let driver = scope.declare("size", mm(1.5), mm(1.)..=mm(3.)).unwrap();
        let before = build(kind, driver.dim());
        assert_eq!(before.construction().operation(), Some(kind));
        let model = capture(&before, &scope);
        let body = model.parts()[0].single_body().unwrap();
        assert!(
            body.first.work.advanced().is_some()
                || body.then.last().unwrap().work.advanced().is_some()
        );
        check(
            &model,
            &before,
            "size",
            Formula::mm(2.),
            &build(kind, mm(2.).into()),
        );
    }
}

#[test]
fn draft_angle_and_neutral_plane() {
    let mut scope = ParamScope::new();
    let angle = scope
        .declare("angle", degrees(2.), degrees(1.)..=degrees(8.))
        .unwrap();
    let base = stock();
    let side = base
        .named_faces(&FaceName::feature("base-plate").side(1, 4))
        .unwrap();
    let neutral = Plane::level(mm(-3.)).unwrap();
    let before = base.draft_dim(&side, neutral, &angle * 1.5).unwrap();
    let after = base.draft(&side, neutral, degrees(6.)).unwrap();
    check(
        &capture(&before, &scope),
        &before,
        "angle",
        Formula::degrees(4.),
        &after,
    );
}

#[test]
fn ellipse_axes_and_center_are_live() {
    let mut scope = ParamScope::new();
    let a = scope.declare("major", mm(4.), mm(3.)..=mm(8.)).unwrap();
    let b = scope.declare("minor", mm(2.), mm(1.)..=mm(3.)).unwrap();
    let before = Loop::ellipse_dim(&a * 1.5, &b)
        .unwrap()
        .moved_dim((&b, -&a))
        .unwrap()
        .drawing()
        .extrude(mm(6.))
        .unwrap();
    let model = capture(&before, &scope);
    let feruscad_files::parametric::FirstWork::Pad { sketch, .. } =
        &model.parts()[0].single_body().unwrap().first.work
    else {
        panic!()
    };
    assert!(
        matches!(sketch.outline(),PlannedLoop::Profile2d(p) if matches!(p.as_ref(),PlannedProfile2d::Ellipse{..}))
    );
    for (name, value, x, y) in [("major", 6., 6., 2.), ("minor", 2.5, 4., 2.5)] {
        let after = Loop::ellipse(mm(1.5 * x), mm(y))
            .unwrap()
            .moved((mm(y), mm(-x)))
            .unwrap()
            .drawing()
            .extrude(mm(6.))
            .unwrap();
        check(&model, &before, name, Formula::mm(value), &after);
    }
}

#[test]
fn sweep_between_keeps_stop_shares_and_drawings() {
    let mut scope = ParamScope::new();
    let share = scope.declare("share", 0.4, 0.2..=0.8).unwrap();
    let section = |r| Loop::circle(mm(r)).unwrap().drawing();
    let stops = [
        (0.0.into(), section(1.)),
        (share.dim(), section(2.)),
        (1.0.into(), section(3.)),
    ];
    let options = SweepOptions::default();
    let before =
        Solid::sweep_between_dim(&stops, &path(), SweepChange::Straight, &options).unwrap();
    let model = capture(&before, &scope);
    assert!(matches!(
        model.parts()[0]
            .single_body()
            .unwrap()
            .first
            .work
            .advanced(),
        Some(Shape::SweepBetween { straight: true, .. })
    ));
    let fresh = [(0., 1.), (0.7, 2.), (1., 3.)].map(|(part, r)| DrawingAt {
        part,
        drawing: section(r),
    });
    let after = Solid::sweep_between(&fresh, &path(), SweepChange::Straight, &options).unwrap();
    check(&model, &before, "share", Formula::number(0.7), &after);

    let smooth = Solid::sweep_between(&fresh, &path(), SweepChange::default(), &options).unwrap();
    let model = capture(&smooth, &ParamScope::new());
    assert!(matches!(
        model.parts()[0]
            .single_body()
            .unwrap()
            .first
            .work
            .advanced(),
        Some(Shape::SweepBetween {
            straight: false,
            ..
        })
    ));
    same(&reopen(&model), &smooth);
}

#[test]
fn planar_and_spatial_paths_keep_their_coordinates() {
    let mut scope = ParamScope::new();
    let radius = scope.declare("bend", mm(8.), mm(6.)..=mm(12.)).unwrap();
    let profile = Loop::circle(mm(0.8)).unwrap().drawing();
    let make = |path: Wire| profile.sweep(&path, &SweepOptions::default()).unwrap();
    let arc = |r: Dim<Length>| {
        feruscad::Path::start((mm(0.), mm(0.)))
            .unwrap()
            .arc_dim((&r, &r), (2. * &r, mm(0.)))
            .unwrap()
            .on(Plane::level(mm(3.)).unwrap())
            .unwrap()
    };
    let line = |r: Dim<Length>| {
        Wire::lines_dim(&[Point3::ORIGIN.into(), (mm(0.), mm(0.), r).into()]).unwrap()
    };
    for path in [arc as fn(Dim<Length>) -> Wire, line] {
        let before = make(path(radius.dim()).reversed());
        let after = make(path(mm(10.).into()).reversed());
        check(
            &capture(&before, &scope),
            &before,
            "bend",
            Formula::mm(10.),
            &after,
        );
    }
}

#[test]
fn flat_shell_openings_follow_the_cylinder() {
    let mut scope = ParamScope::new();
    let wall = scope.declare("wall", mm(1.), mm(0.5)..=mm(2.)).unwrap();
    let tube = Solid::cylinder(mm(6.), mm(8.), Point3::ORIGIN).unwrap();
    let caps = tube.find_faces(&faces().flat()).unwrap();
    let before = tube.shell_around_dim(&caps, &wall).unwrap();
    let after = tube.shell_around(&caps, mm(1.5)).unwrap();
    check(
        &capture(&before, &scope),
        &before,
        "wall",
        Formula::mm(1.5),
        &after,
    );
}

#[test]
fn filters_find_the_edited_edge_again() {
    let mut scope = ParamScope::new();
    let d = scope.declare("width", mm(10.), mm(8.)..=mm(16.)).unwrap();
    for round in [true, false] {
        let make = |width: Dim<Length>| {
            let stock = Solid::block_dim(&width, mm(8.), mm(6.), Point3::ORIGIN).unwrap();
            let filter = edges().convex().straight().along(Direction::Z).at_dim((
                &width / 2.,
                mm(4.),
                mm(0.),
            ));
            let selected = stock.find_edges(&filter).unwrap();
            if round {
                stock.fillet_dim(&selected, &width / 10.)
            } else {
                stock.chamfer_dim(&selected, &width / 10.)
            }
            .unwrap()
        };
        let before = make(d.dim());
        let model = capture(&before, &scope);
        let op = model.parts()[0].single_body().unwrap().then[0]
            .work
            .advanced()
            .unwrap();
        let filter = match op {
            Op::RoundFiltered { filter, .. } if round => filter,
            Op::ChamferFiltered { filter, .. } if !round => filter,
            _ => panic!("{op:?}"),
        };
        assert!(matches!(
            &filter[..],
            [
                Filter::Convex,
                Filter::Straight,
                Filter::Along(_),
                Filter::At(_)
            ]
        ));
        check(
            &model,
            &before,
            "width",
            Formula::mm(14.),
            &make(mm(14.).into()),
        );
    }
}

#[test]
fn a_concave_edge_at_a_point_survives_a_join() {
    let mut scope = ParamScope::new();
    let r = scope.declare("radius", mm(1.), mm(0.5)..=mm(2.)).unwrap();
    let rib = Solid::block(mm(20.), mm(4.), mm(10.), (mm(0.), mm(6.), mm(6.))).unwrap();
    let base = stock().join(&rib).unwrap();
    let joint = base
        .find_edges(&edges().concave().at((mm(0.), mm(4.), mm(4.))))
        .unwrap();
    let before = base.fillet_dim(&joint, &r).unwrap();
    let after = base.fillet(&joint, mm(1.5)).unwrap();
    check(
        &capture(&before, &scope),
        &before,
        "radius",
        Formula::mm(1.5),
        &after,
    );
}

#[test]
fn unsupported_options_and_predicates_stay_opaque() {
    let name = Name::new("sample").unwrap();
    let opaque = |s: Solid| assert!(s.to_parametric(&name).is_err());
    let base = stock();
    let tilted = SweepOptions {
        twist: SweepTwist::Total(degrees(30.)),
        ..Default::default()
    };
    opaque(
        Loop::rectangle(mm(2.), mm(3.))
            .unwrap()
            .drawing()
            .sweep(&path(), &tilted)
            .unwrap(),
    );
    opaque(
        Solid::thread_ridge(
            mm(4.),
            mm(2.),
            mm(6.),
            &RidgeOptions {
                hand: Hand::Left,
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let selected = base
        .find_edges(&edges().convex().with_length(mm(8.)).straight())
        .unwrap();
    opaque(base.chamfer(&selected, mm(0.5)).unwrap());
    let top = base
        .find_faces(&faces().flat().facing(Direction::Z))
        .unwrap();
    opaque(base.thicken(top, mm(1.)).unwrap());
    let post = Solid::cylinder(mm(3.), mm(10.), Point3::ORIGIN).unwrap();
    let opaque_post = Solid::from(post.kernel().clone());
    opaque(base.blend(&opaque_post, &Blend::of(mm(2.))).unwrap());
    let cap = post.find_face(&faces().facing(Direction::Z)).unwrap();
    opaque(base.blend(&post, &Blend::of(mm(2.)).beside(&cap)).unwrap());
}
