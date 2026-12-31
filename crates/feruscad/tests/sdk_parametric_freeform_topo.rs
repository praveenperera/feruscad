//! Free-form solids, implicit shapes, trimmed frames, feature edits and repairs from the SDK through
//! the shared model and its project files.
#![cfg(not(target_arch = "wasm32"))]

#[path = "sdk_parametric_core/archive_helper.rs"]
mod archive_helper;
use archive_helper::*;

use feruscad::{
    Axis, Bar, ControlOptions, Design, Dim, DimPoint3, Direction, Drawing, DrawingAt, EdgeFinish,
    ExtrudeOptions, Feature, FileUnit, Formula, FrameBodies, FrameOptions, FreePatch, FreeSurface,
    Graded, GuidedLoft, Hand, Implicit, LatticeSurface, Length, LoftEnd, Loop, MeshFile, Move,
    Name, OperationKind, ParamScope, ParametricModel, Part, PatchOptions, Path, PathEnds, Plane,
    Point3, Printer, Ramp, Sampling, SizeAt, Solid, SurfaceOptions, SurfaceSweep, SweepFrame,
    SweepGuides, SweepSize, SweepTwist, ThinParts, TwistAt, WallSide, Wire, degrees, edges,
    features, mm, write_stl_text,
};
use feruscad_files::parametric::{Key, Origin, Rebuilt, SolidEdit, SolidOp};
use feruscad_files::{FixedReason, Step};
use feruscad_kernel as kernel;
use feruscad_units::Dimension;
use rayon::prelude::*;

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn axis(through: Point3, direction: Direction) -> Axis {
    Axis { through, direction }
}

fn level(z: f64) -> Plane {
    Plane::level(mm(z)).unwrap()
}

fn rectangle(width: f64, height: f64) -> Drawing {
    box_loop(width, height).drawing()
}

fn box_loop(width: f64, height: f64) -> Loop {
    Loop::rectangle(mm(width), mm(height)).unwrap()
}

fn ring(radius: f64, z: f64) -> Wire {
    Wire::circle(mm(radius), axis(at(0., 0., z), Direction::Z)).unwrap()
}

fn line(points: &[Point3]) -> Wire {
    Wire::lines(points).unwrap()
}

fn cells(size: f64) -> Sampling {
    Sampling::cell(mm(size)).unwrap()
}

/// A solid of one step with one size that an edit changes
struct Case {
    name: &'static str,
    kind: OperationKind,
    /// The end of the name of that size in the model
    size: &'static str,
    values: [f64; 2],
    make: fn(f64) -> Solid,
}

fn hill(top: f64) -> Vec<Vec<Point3>> {
    let z = |i, j| if (i, j) == (1, 1) { top } else { 5. };
    let row = |i| {
        (0..3)
            .map(|j| at(10. * j as f64, 10. * i as f64, z(i, j)))
            .collect()
    };
    (0..3).map(row).collect()
}

fn ripples() -> Vec<Vec<Point3>> {
    let z = |i: usize, j: usize| 8. + if (i + j).is_multiple_of(2) { 0.7 } else { -0.7 };
    let row = |i| {
        (0..7)
            .map(|j| at(5. * j as f64, 5. * i as f64, z(i, j)))
            .collect()
    };
    (0..5).map(row).collect()
}

fn plate() -> Solid {
    let hole = |solid: Solid, x| {
        solid
            .drill(feruscad::Drill::through(
                at(x, 0., 0.),
                Direction::Z,
                mm(1.5),
            ))
            .unwrap()
    };
    let block = Solid::block(mm(40.), mm(30.), mm(6.), at(0., 0., 3.)).unwrap();
    hole(hole(block, -10.), 10.)
}

fn hole_near(solid: &Solid, x: f64) -> Feature {
    let topology = solid.topology().unwrap();
    let holes = features().holes().along(Direction::Z).through();
    topology.nearest_feature(&holes, at(x, 0., 6.)).unwrap()
}

fn rounded() -> Solid {
    let block = Solid::block(mm(20.), mm(16.), mm(10.), at(0., 0., 5.)).unwrap();
    let edge = edges().at(at(10., 8., 5.));
    let edge = block.find_edges(&edge).unwrap();
    block.fillet(&edge, mm(2.)).unwrap()
}

fn scan() -> Solid {
    let stock = plate();
    let text = write_stl_text(&[stock], "plate").unwrap();
    let file = MeshFile::stl(text.as_bytes(), FileUnit::Millimeter).unwrap();
    file.solid().unwrap()
}

/// A box with a triangle missing
fn torn_box() -> Vec<[Point3; 3]> {
    let corner = |n: usize| {
        let side = |bit, size| if n & bit == 0 { 0. } else { size };
        at(side(1, 10.), side(2, 8.), side(4, 6.))
    };
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let halves = sides
        .iter()
        .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]]);
    halves.skip(1).map(|t| t.map(corner)).collect()
}

fn cases() -> Vec<Case> {
    use OperationKind::{
        ChangeEdge, Drill, FreeSurface as Free, Implicit as Field, MoveFeature, ResizeFeature,
        ShapedExtrude, TrimFrame, VoxelRepair,
    };
    let mut all = Vec::new();
    let mut add = |name, kind, size, values, make| {
        all.push(Case {
            name,
            kind,
            size,
            values,
            make,
        });
    };

    add("twisted", ShapedExtrude, "twist", [30., 50.], |x| {
        let options = ExtrudeOptions {
            twist: degrees(x),
            end_scale: 0.8,
            is_eased: true,
            back: mm(2.),
            ..Default::default()
        };
        rectangle(12., 8.)
            .extrude_shaped(level(3.), mm(20.), &options)
            .unwrap()
    });
    add("tapered", ShapedExtrude, "taper", [3., 6.], |x| {
        let options = ExtrudeOptions {
            taper: degrees(x),
            ..Default::default()
        };
        let plane = Plane::facing(at(1., 2., 3.), Direction::X).unwrap();
        let hole = Loop::circle(mm(1.)).unwrap();
        let drawing = box_loop(12., 8.).with_holes(&[hole]).unwrap();
        drawing.extrude_shaped(plane, mm(10.), &options).unwrap()
    });
    add("prism", ShapedExtrude, "back", [2.5, 4.], |x| {
        let options = ExtrudeOptions {
            back: mm(x),
            ..Default::default()
        };
        rectangle(12., 8.)
            .extrude_shaped(level(0.), mm(20.), &options)
            .unwrap()
    });

    add("sheet", Free, "thickness", [1.5, 2.25], |x| {
        let place = |along: f64, up: f64| at(30. * along, 20. * up, 4. * along * (1. - along));
        let surface = FreeSurface::along(3, 9, SurfaceOptions::default(), place).unwrap();
        surface.with_thickness(mm(x), WallSide::Middle).unwrap()
    });
    add("cushion", Free, "plane_z", [-2., -3.5], |x| {
        let surface = FreeSurface::through(&hill(8.), SurfaceOptions::default()).unwrap();
        surface.down_to(level(x)).unwrap()
    });
    add("smoothed", Free, "within", [0.1, 0.8], |x| {
        let surface = FreeSurface::near(&ripples(), mm(x), SurfaceOptions::default()).unwrap();
        surface.down_to(level(0.)).unwrap()
    });
    add("pulled", Free, "plane_z", [-1., -2.5], |x| {
        let mut weights = vec![vec![1.; 3]; 3];
        weights[1][1] = 4.;
        let options = ControlOptions {
            degree_along: 2,
            degree_up: 2,
            weights: Some(weights),
            ..Default::default()
        };
        let surface = FreeSurface::from_controls(&hill(12.), &options).unwrap();
        surface.down_to(level(x)).unwrap()
    });
    add("vase", Free, "radius", [8.25, 7.5], |x| {
        let base = Loop::circle(mm(10.)).unwrap().on(level(0.));
        let how = GuidedLoft {
            start: LoftEnd::Leaning(degrees(6.)),
            end: LoftEnd::Along(Direction::Z),
            bulge: mm(1.),
            ..Default::default()
        };
        let outlines = [base, ring(x, 12.), ring(5., 25.)];
        FreeSurface::loft(&outlines, &how)
            .unwrap()
            .filled()
            .unwrap()
    });
    add("hood", Free, "tip", [9., 11.], |x| {
        let how = GuidedLoft {
            end: LoftEnd::Round(at(0., 0., x)),
            bulge: mm(1.),
            ..Default::default()
        };
        let surface = FreeSurface::loft(&[ring(6., 0.)], &how).unwrap();
        surface.filled().unwrap()
    });
    add("elbow", Free, "radius", [12., 15.], |x| {
        let corners = [at(0., 0., 0.), at(0., 0., 30.), at(30., 0., 30.)];
        let path = Wire::bent(&corners, mm(x)).unwrap();
        let how = SurfaceSweep {
            frame: SweepFrame::Bending,
            up: Direction::Y,
            twist: SweepTwist::Eased(degrees(30.)),
            size: SweepSize::To(1.25),
            ..Default::default()
        };
        let surface = FreeSurface::sweep(&box_loop(5., 4.), &path, &how).unwrap();
        surface.filled().unwrap()
    });
    add("handle", Free, "end", [1.25, 1.5], |x| {
        // a quarter turn that leaves the line without a corner
        let middle = 17. * std::f64::consts::FRAC_1_SQRT_2;
        let drawn = Path::start((mm(0.), mm(0.)))
            .unwrap()
            .line((mm(0.), mm(15.)))
            .unwrap()
            .arc((mm(17. - middle), mm(15. + middle)), (mm(17.), mm(32.)))
            .unwrap();
        let path = drawn
            .on(Plane::facing(Point3::ORIGIN, -Direction::Y).unwrap())
            .unwrap();
        let how = SurfaceSweep {
            up: Direction::Y,
            size: SweepSize::EasedTo(x),
            ..Default::default()
        };
        let made = FreeSurface::sweep(&Loop::circle(mm(3.)).unwrap(), &path, &how);
        made.unwrap().filled().unwrap()
    });
    add("morph", Free, "x", [1.2, 1.5], |x| {
        let stop = |part, radius| DrawingAt {
            part,
            drawing: Loop::circle(mm(radius)).unwrap().drawing(),
        };
        let size = |part, x| SizeAt { part, x, y: 1. };
        let turn = |part, by| TwistAt {
            part,
            angle: degrees(by),
        };
        let how = SurfaceSweep {
            up: Direction::X,
            twist: SweepTwist::Stops(vec![turn(0., 0.), turn(1., 20.)]),
            size: SweepSize::Stops(vec![size(0., 1.), size(0.5, x), size(1., 1.)]),
            ..Default::default()
        };
        let path = line(&[at(0., 0., 0.), at(0., 0., 20.)]);
        let stops = [stop(0., 4.), stop(1., 5.)];
        let made = FreeSurface::sweep_between(&stops, &path, &how);
        made.unwrap().filled().unwrap()
    });
    add("railed", Free, "points", [6., 7.], |x| {
        let how = SurfaceSweep {
            up: Direction::Y,
            size: SweepSize::Guides(SweepGuides {
                right: Some(line(&[at(x, 0., 0.), at(4., 0., 20.)])),
                ..Default::default()
            }),
            ..Default::default()
        };
        let path = line(&[at(0., 0., 0.), at(0., 0., 20.)]);
        let made = FreeSurface::sweep(&Loop::circle(mm(3.)).unwrap(), &path, &how);
        made.unwrap().filled().unwrap()
    });
    add("dome", Free, "points", [7., 9.], |x| {
        let options = PatchOptions {
            points: vec![at(0., 0., x)],
            facing: Some(Direction::Z),
            ..Default::default()
        };
        let patch = FreePatch::across(&ring(12., 4.), &options).unwrap();
        patch.down_to(level(0.)).unwrap()
    });
    add("sail", Free, "thickness", [0.8, 1.4], |x| {
        let corner = [at(0., 0., 0.), at(30., 0., 4.), at(0., 25., 6.)];
        let rim = Wire::joined(&[
            line(&corner[..2]),
            Wire::arc(corner[1], at(17., 16., 7.), corner[2]).unwrap(),
            Wire::bezier(&[corner[2], at(2., 15., 3.), at(2., 8., 2.), corner[0]]).unwrap(),
        ])
        .unwrap();
        let patch = FreePatch::across(&rim, &PatchOptions::default()).unwrap();
        patch.with_thickness(mm(x), WallSide::Back).unwrap()
    });

    add("blend", Field, "length", [2., 4.], |x| {
        let ball = Implicit::sphere(mm(5.)).unwrap();
        let rod = Implicit::cylinder(mm(2.), mm(20.)).unwrap();
        // both halves have the same ball in them
        let body = ball.smooth_join(&rod, mm(x)).unwrap();
        let bored = body
            .smooth_cut(&Implicit::torus(mm(5.), mm(1.)).unwrap(), mm(0.5))
            .unwrap();
        let shifted = ball.moved((mm(6.), mm(0.), mm(0.))).unwrap();
        bored.join(&shifted).to_solid(cells(0.6)).unwrap()
    });
    add("pushed", Field, "by", [6., 8.], |x| {
        let bar = Implicit::rounded_block(mm(20.), mm(6.), mm(6.), mm(1.)).unwrap();
        let ball = Implicit::sphere(mm(4.)).unwrap();
        let ball = ball.moved((mm(x), mm(1.), mm(2.))).unwrap();
        bar.cut(&ball).to_solid(cells(0.6)).unwrap()
    });
    add("turned", Field, "height", [12., 15.], |x| {
        let cone = Implicit::cone(mm(4.), mm(x)).unwrap();
        let turn = Move::turn(degrees(35.), axis(at(1., 0., 0.), Direction::X));
        let mirrored = Move::mirror(Plane::facing(at(0., 0., -1.), Direction::Z).unwrap());
        let both = cone.moved(turn).unwrap();
        both.join(&both.moved(mirrored).unwrap())
            .to_solid(cells(0.6))
            .unwrap()
    });
    add("graded", Field, "first", [0.9, 1.3], |x| {
        let ramp = Ramp {
            from: mm(0.),
            to: mm(6.),
            first: mm(x),
            last: mm(1.6),
        };
        let core = Implicit::capsule(at(-3., 0., 0.), at(3., 0., 0.), mm(1.)).unwrap();
        let wall = Graded::away_from(&core, ramp);
        let lattice = Implicit::lattice(LatticeSurface::Gyroid, mm(8.), wall).unwrap();
        let room = Implicit::block(mm(14.), mm(14.), mm(14.)).unwrap();
        lattice.common(&room).to_solid(cells(0.45)).unwrap()
    });
    add("strutted", Field, "period", [7., 6.], |x| {
        let struts = Implicit::struts(mm(x), mm(1.)).unwrap();
        let room = Implicit::sphere(mm(9.)).unwrap();
        let low = Implicit::half_space(level(4.));
        let shape = struts.smooth_common(&room, mm(0.5)).unwrap().common(&low);
        shape.to_solid(cells(0.5)).unwrap()
    });
    add("shell", Field, "length", [0.8, 1.1], |x| {
        let rail = [at(0., 0., 0.), at(0., 0., 12.), at(8., 0., 18.)];
        let bead = Implicit::sphere(mm(4.)).unwrap();
        let tube = Implicit::sweep(&rail, &bead, PathEnds::Open).unwrap();
        let grown = tube.offset(mm(0.5)).unwrap();
        grown.wall(mm(x)).unwrap().to_solid(cells(0.5)).unwrap()
    });

    add("truss", TrimFrame, "radius", [1.2, 1.6], |x| {
        let [a, b, c] = [at(0., 0., 0.), at(20., 0., 0.), at(10., 0., 15.)];
        let bars = [
            Bar::new(a, b, mm(1.)),
            Bar::new(b, c, mm(x)),
            Bar::new(c, a, mm(1.)),
        ];
        let how = FrameOptions {
            ball: Some(mm(2.2)),
            trim: Some(Solid::block(mm(60.), mm(20.), mm(40.), at(0., 0., 20.)).unwrap()),
            ..Default::default()
        };
        Solid::frame(&bars, &how).unwrap()
    });
    add("fence", TrimFrame, "height", [18., 14.], |x| {
        let post = |n| Bar::new(at(n, 0., -5.), at(n, 0., 20.), mm(1.5));
        let how = FrameOptions {
            trim: Some(Solid::cylinder(mm(12.), mm(x), Point3::ORIGIN).unwrap()),
            bodies: FrameBodies::Several,
            ..Default::default()
        };
        Solid::frame(&[post(-6.), post(6.)], &how).unwrap()
    });

    add("shift", MoveFeature, "by", [3., 5.], |x| {
        let plate = plate();
        let hole = hole_near(&plate, 9.);
        plate.move_feature(&hole, at(x, 2., 0.)).unwrap()
    });
    // the construction tells that this is a hole of another size
    add("bore", Drill, "radius", [2.25, 3.], |x| {
        let plate = plate();
        let holes = features().holes().with_radius(mm(1.5));
        let hole = plate.find_features(&holes).unwrap().remove(1);
        plate.resize_feature(&hole, mm(x)).unwrap()
    });
    add("post", ResizeFeature, "radius", [3.5, 4.5], |x| {
        let block = Solid::block(mm(30.), mm(20.), mm(5.), Point3::ORIGIN).unwrap();
        let pin = Solid::cylinder(mm(3.), mm(12.), at(0., 0., 0.)).unwrap();
        let body = block.join(&pin).unwrap();
        let boss = features().bosses().within(at(-1., -1., 0.), at(1., 1., 9.));
        let boss = body.find_feature(&boss).unwrap();
        body.resize_feature(&boss, mm(x)).unwrap()
    });
    add("round", ChangeEdge, "radius", [3., 4.], |x| {
        let body = rounded();
        let edge = body.features().unwrap().remove(0);
        body.change_edge(&edge, EdgeFinish::Round(mm(x))).unwrap()
    });
    add("bevel", ChangeEdge, "size", [1.25, 2.75], |x| {
        let body = rounded();
        let rounds = features().chamfers().or(features().rounds());
        let edge = body.find_feature(&rounds.not(features().holes())).unwrap();
        body.change_edge(&edge, EdgeFinish::Chamfer(mm(x))).unwrap()
    });
    add("sharp", ChangeEdge, "height", [10., 13.], |x| {
        let block = Solid::block(mm(20.), mm(16.), mm(x), at(0., 0., 5.)).unwrap();
        let edge = block.find_edges(&edges().at(at(10., 8., 5.))).unwrap();
        let body = block.fillet(&edge, mm(2.)).unwrap();
        let round = features().any_of([features().rounds(), features().balls()]);
        let edge = body.find_feature(&round).unwrap();
        body.change_edge(&edge, EdgeFinish::Sharp).unwrap()
    });

    add("mended", VoxelRepair, "cell", [0.8, 0.6], |x| {
        Solid::voxel_repair(torn_box(), cells(x), ThinParts::LeaveOut).unwrap()
    });
    add("remade", VoxelRepair, "cell", [0.9, 0.7], |x| {
        let repaired = plate().voxel_repaired(cells(x), ThinParts::Refuse);
        repaired.unwrap()
    });
    add("rescanned", VoxelRepair, "cells", [40., 52.], |x| {
        let grid = Sampling::across(x as usize).unwrap();
        scan().voxel_repaired(grid, ThinParts::Refuse).unwrap()
    });
    add("widened", MoveFeature, "width", [40., 46.], |x| {
        let block = Solid::block(mm(x), mm(30.), mm(6.), at(0., 0., 3.)).unwrap();
        let drilled = block
            .drill(feruscad::Drill::through(
                Point3::ORIGIN,
                Direction::Z,
                mm(1.5),
            ))
            .unwrap();
        let hole = drilled.find_feature(&features().holes()).unwrap();
        drilled.move_feature(&hole, at(0., 4., 0.)).unwrap()
    });
    all
}

fn design(cases: &[Case]) -> Design {
    let bystander = Solid::block(mm(5.), mm(5.), mm(5.), Point3::ORIGIN).unwrap();
    let mut parts = vec![Part::new("bystander", &bystander).unwrap()];
    let made = cases.iter().map(|case| {
        let solid = (case.make)(case.values[0]);
        let made = solid.construction().operation();
        assert_eq!(made, Some(case.kind), "{}", case.name);
        Part::new(case.name, &solid).unwrap()
    });
    parts.extend(made);
    Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap()
}

/// The parameter of a part that has this value and name, apart from its number
fn driver(model: &ParametricModel, case: &Case) -> (Key, Formula) {
    let part = model
        .parts()
        .iter()
        .find(|part| part.name.as_str() == case.name);
    let found: Vec<_> = part
        .unwrap()
        .parameters()
        .into_iter()
        .filter_map(|key| {
            let now = model.parameters().value(&key).unwrap();
            let (_, label) = key.as_str().split_once('_')?;
            let is_it = label == case.size && (now.value - case.values[0]).abs() < 1e-12;
            is_it.then_some((key, now.dimension))
        })
        .collect();
    let [(key, dimension)] = found.as_slice() else {
        panic!("{}: {found:?} are the sizes that fit", case.name)
    };
    let value = case.values[1];
    let formula = match *dimension {
        Dimension::LENGTH => Formula::mm(value),
        Dimension::ANGLE => Formula::degrees(value),
        _ => Formula::number(value),
    };
    (key.clone(), formula)
}

#[track_caller]
fn verify(name: &str, actual: &kernel::Solid, expected: &Solid) {
    let volume = expected.volume().in_mm3();
    let off = (actual.volume() - volume).abs();
    assert!(off < 1e-6 * volume, "{name}: {off} mm³ off {volume}");
    let (a, b) = (actual.bounds(), expected.bounds());
    let gaps = [
        a.low.distance_to(b.low().into()),
        a.high.distance_to(b.high().into()),
        actual.centroid().distance_to(expected.centroid().into()),
    ];
    assert!(
        gaps.iter().all(|&gap| gap < 1e-6),
        "{name}: {gaps:?} mm off"
    );
}

fn check(kinds: &[OperationKind]) {
    let mut cases = cases();
    cases.retain(|case| kinds.contains(&case.kind));
    let design = design(&cases);
    let model = design.to_parametric().unwrap().into_complete().unwrap();
    let built = model.rebuild().unwrap();
    let reopened = reopen(&model);
    let everything: Vec<_> = model.parts().iter().map(|part| part.name.clone()).collect();
    cases.par_iter().for_each(|case| {
        let name = case.name;
        let row = everything
            .iter()
            .position(|own| own.as_str() == name)
            .unwrap();
        let solid = |of: &Rebuilt| of.parts()[row].single_body().unwrap().solid.clone();
        verify(name, &solid(&built), &(case.make)(case.values[0]));

        let (key, formula) = driver(&reopened, case);
        let edited = reopened.with_parameter(&key, formula).unwrap();
        let (after, report) = edited.rebuild_from(&built).unwrap();
        let expected = (case.make)(case.values[1]);
        verify(name, &solid(&after), &expected);
        let is_changed = (solid(&built).volume() - solid(&after).volume()).abs() > 1e-3;
        let is_moved = solid(&built)
            .centroid()
            .distance_to(solid(&after).centroid())
            > 1e-3;
        assert!(is_changed || is_moved, "{name}: the edit did nothing");

        assert_eq!(report.rebuilt_parts, [everything[row].clone()], "{name}");
        assert_eq!(report.reused_parts.len(), everything.len() - 1, "{name}");
    });
}

#[test]
fn shaped_extrudes_replay() {
    check(&[OperationKind::ShapedExtrude]);
}

#[test]
fn free_surfaces_replay() {
    check(&[OperationKind::FreeSurface]);
}

#[test]
fn implicit_solids_replay() {
    check(&[OperationKind::Implicit]);
}

#[test]
fn trimmed_frames_replay() {
    check(&[OperationKind::TrimFrame]);
}

#[test]
fn feature_edits_replay() {
    use OperationKind::{ChangeEdge, Drill, MoveFeature, ResizeFeature};
    check(&[Drill, MoveFeature, ResizeFeature, ChangeEdge]);
}

#[test]
fn voxel_repairs_replay() {
    check(&[OperationKind::VoxelRepair]);
}

/// How each operation of this file is held, as in the table of `ir_completeness`
#[derive(Debug, PartialEq, Eq)]
enum Held {
    ReplayableInSharedIr,
    GenuineFixedInput,
}

fn held(kind: OperationKind) -> Option<Held> {
    use OperationKind::*;
    match kind {
        ShapedExtrude | FreeSurface | Implicit | TrimFrame | MoveFeature | ResizeFeature
        | ChangeEdge | VoxelRepair => Some(Held::ReplayableInSharedIr),
        Kernel => Some(Held::GenuineFixedInput),
        _ => None,
    }
}

fn captured(solid: &Solid) -> ParametricModel {
    let capture = solid.to_parametric(&Name::new("thing").unwrap()).unwrap();
    capture.into_complete().unwrap()
}

fn rebuilt(model: &ParametricModel) -> kernel::Solid {
    let built = model.rebuild().unwrap();
    let solid = &built.parts()[0].single_body().unwrap().solid;
    kernel::Solid::clone(solid)
}

fn refusal(solid: &Solid) -> String {
    let capture = solid.to_parametric(&Name::new("thing").unwrap());
    capture.unwrap_err().to_string()
}

#[test]
fn all_nine_operations_have_a_disposition() {
    let nine: Vec<_> = OperationKind::ALL
        .iter()
        .filter(|&&kind| held(kind).is_some())
        .collect();
    assert_eq!(nine.len(), 9);
    let cases = cases();
    for &&kind in &nine {
        let is_replayed = held(kind) == Some(Held::ReplayableInSharedIr);
        let cases: Vec<_> = cases.iter().filter(|case| case.kind == kind).collect();
        assert_eq!(!cases.is_empty(), is_replayed, "{kind:?}");
        for case in cases {
            let model = captured(&(case.make)(case.values[0]));
            let recipe = model.parts()[0].first_recipe().unwrap();
            let is_typed = matches!(
                recipe.first,
                SolidOp::Extrude {
                    shaping: Some(_),
                    ..
                } | SolidOp::Surface { .. }
                    | SolidOp::Implicit { .. }
                    | SolidOp::Frame { trim: Some(_), .. }
                    | SolidOp::RepairedTriangles { .. }
            ) || recipe.then.iter().any(|(_, edit)| {
                matches!(
                    edit,
                    SolidEdit::Feature { .. } | SolidEdit::VoxelRepair { .. }
                )
            });
            assert!(is_typed, "{} has no typed recipe", case.name);
        }
    }
}

/// Nothing tells how such a solid was made. So the model has it as a fixed start and says so, and
/// only the steps after it can be edited
#[test]
fn a_kernel_solid_is_a_fixed_input_like_an_import() {
    let raw = Solid::from(scan().kernel().clone());
    assert_eq!(raw.construction().operation(), Some(OperationKind::Kernel));
    for solid in [&raw, &scan()] {
        let model = captured(solid);
        assert!(model.parts()[0].parameters().is_empty());
        let told = model.transfers();
        assert!(!told.is_empty());
        assert!(told.iter().all(|t| t.origin == Origin::Imported));
        let history = model.rebuild().unwrap();
        let body = history.parts()[0].single_body().unwrap();
        assert!(matches!(
            body.history.step(),
            Step::Fixed {
                why: FixedReason::Imported,
                ..
            }
        ));
        verify("fixed", &rebuilt(&reopen(&model)), solid);
    }

    let drilled = |radius: f64| {
        let hole = feruscad::Drill::through(at(3., 2., 3.), Direction::Z, mm(radius));
        raw.drill(hole).unwrap()
    };
    let model = reopen(&captured(&drilled(2.)));
    verify("drilled", &rebuilt(&model), &drilled(2.));
    let wide = model.with_parameter(&"d1_radius".parse().unwrap(), Formula::mm(3.));
    verify("drilled", &rebuilt(&wide.unwrap()), &drilled(3.));
}

/// A project only keeps triangles and STEP files, from which these faces do not come back
#[test]
fn a_kernel_solid_with_exact_faces_stays_out_of_projects() {
    let block = Solid::block(mm(20.), mm(14.), mm(6.), Point3::ORIGIN).unwrap();
    let raw = Solid::from(block.kernel().clone());
    let model = captured(&raw);
    verify("raw", &rebuilt(&model), &block);
    let sources = project::Sources::new(
        "main.fcad".parse().unwrap(),
        [("main.fcad".parse().unwrap(), Vec::new())],
    );
    let refused = project::Project::new(project::ProjectParts {
        sources: sources.unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    });
    assert!(refused.unwrap_err().to_string().contains("thing"));
}

#[test]
fn edits_of_an_imported_solid_start_from_its_fixed_seed() {
    let made = |radius: f64, by: f64| {
        let part = scan().named("shell").unwrap();
        let hole = hole_near(&part, 9.);
        let wide = part.resize_feature(&hole, mm(radius)).unwrap();
        let hole = hole_near(&wide, -9.);
        wide.move_feature(&hole, at(0., by, 0.)).unwrap()
    };
    let model = reopen(&captured(&made(2.5, 4.)));
    verify("edited scan", &rebuilt(&model), &made(2.5, 4.));
    let told = model.transfers();
    assert!(told.iter().any(|t| t.origin == Origin::Imported));
    let mut edited = model.clone();
    for (label, now, next) in [("_radius", 2.5, 3.25), ("_by", 4., 6.)] {
        let is_it = |key: &Key| {
            let value = model.parameters().value(key).unwrap().value;
            key.as_str().ends_with(label) && value == now
        };
        let key = model.parts()[0].parameters().into_iter().find(is_it);
        edited = edited
            .with_parameter(&key.unwrap(), Formula::mm(next))
            .unwrap();
    }
    verify("edited scan", &rebuilt(&edited), &made(3.25, 6.));
    let names = rebuilt(&edited);
    let names = names.face_names();
    let is_kept = |name: &String| names.iter().any(|own| own.to_string() == *name);
    assert!(made(3.25, 6.).face_names().iter().all(is_kept), "{names:?}");
}

#[test]
fn a_frame_can_be_trimmed_by_an_import() {
    let made = |radius: f64| {
        let bars = [Bar::new(at(-30., 0., 3.), at(30., 0., 3.), mm(radius))];
        let how = FrameOptions {
            trim: Some(scan()),
            bodies: FrameBodies::Several,
            ..Default::default()
        };
        Solid::frame(&bars, &how).unwrap()
    };
    let model = reopen(&captured(&made(2.)));
    verify("trimmed", &rebuilt(&model), &made(2.));
    let wide = model.with_parameter(&"d7_radius".parse().unwrap(), Formula::mm(2.5));
    verify("trimmed", &rebuilt(&wide.unwrap()), &made(2.5));
}

/// The scope of a program drives wires and outlines, and through them the surface
#[test]
fn formulas_reach_the_curves_of_a_surface() {
    let made = |reach: f64| {
        let mut scope = ParamScope::new();
        let reach = scope
            .declare("reach", mm(reach), mm(20.)..=mm(60.))
            .unwrap();
        let half = &reach.dim() / 2.;
        let spot = |x: &Dim<Length>, y: f64, z: f64| DimPoint3::new(x, mm(y), mm(z));
        let none = Dim::fixed(mm(0.));
        let ends = [
            Wire::lines_dim(&[spot(&none, 0., 0.), spot(&reach.dim(), 0., 0.)]).unwrap(),
            Wire::arc_dim(
                spot(&reach.dim(), 0., 0.),
                spot(&half, 12., 6.),
                spot(&none, 0., 0.),
            )
            .unwrap(),
        ];
        let rim = Wire::joined(&ends).unwrap();
        let patch = FreePatch::across(&rim, &PatchOptions::default()).unwrap();
        (
            scope,
            patch.with_thickness(mm(1.), WallSide::Middle).unwrap(),
        )
    };
    let (scope, solid) = made(30.);
    let name = Name::new("fan").unwrap();
    assert!(solid.to_parametric(&name).is_err());
    let model = solid.to_parametric_in(&name, &scope).unwrap();
    let model = reopen(&model.into_complete().unwrap());
    verify("fan", &rebuilt(&model), &solid);
    let wide = model.with_parameter(&"reach".parse().unwrap(), Formula::mm(41.));
    verify("fan", &rebuilt(&wide.unwrap()), &made(41.).1);
}

#[test]
fn what_no_recipe_can_hold_is_refused_with_its_reason() {
    let rim = ring(8., 0.);
    let up = |_| Direction::Z;
    let patch = FreePatch::meeting(&rim, &PatchOptions::default(), up).unwrap();
    let wall = patch.with_thickness(mm(1.), WallSide::Front).unwrap();
    assert!(refusal(&wall).contains("a function gives the directions"));

    let screw = Wire::helix(
        mm(20.),
        mm(30.),
        mm(30.),
        Hand::Right,
        axis(Point3::ORIGIN, Direction::Z),
    );
    let shifted = screw.unwrap().moved((mm(1.), mm(0.), mm(0.))).unwrap();
    let how = SurfaceSweep {
        frame: SweepFrame::Upright(Direction::Z),
        ..Default::default()
    };
    let coil = FreeSurface::sweep(&Loop::circle(mm(2.)).unwrap(), &shifted, &how).unwrap();
    assert!(refusal(&coil.filled().unwrap()).contains("a helix was moved"));

    let turned = box_loop(12., 8.).turned(degrees(20.)).unwrap().drawing();
    let options = ExtrudeOptions {
        twist: degrees(20.),
        ..Default::default()
    };
    let turned = turned.extrude_shaped(level(0.), mm(9.), &options).unwrap();
    assert!(!refusal(&turned).is_empty());
}

/// A list of features has a number for each. When an edit changes how many there are, the numbers
/// mean others, so the model stops there
#[test]
fn a_numbered_feature_needs_the_same_list() {
    let plate = plate();
    let holes = features().holes().with_radius(mm(1.5));
    let first = plate.find_features(&holes).unwrap().remove(0);
    let model = captured(&plate.resize_feature(&first, mm(2.)).unwrap());
    let is_drill = |key: &Key| {
        key.as_str().ends_with("_radius") && model.parameters().value(key).unwrap().value == 1.5
    };
    let drill = model.parts()[0].parameters().into_iter().find(is_drill);
    let edited = model
        .with_parameter(&drill.unwrap(), Formula::mm(1.8))
        .unwrap();
    let why = edited.rebuild().unwrap_err().to_string();
    assert!(why.contains("1 features fit"), "{why}");
}
