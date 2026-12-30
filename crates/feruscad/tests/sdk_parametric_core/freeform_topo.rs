use super::{at, capture};
use feruscad::{
    Bar, Direction, EdgeFinish, ExtrudeOptions, FrameOptions, FreeSurface, Implicit, Loop,
    OperationKind, Plane, Point3, Sampling, Solid, SurfaceOptions, ThinParts, WallSide, degrees,
    edges, features, mm,
};
use feruscad_files::parametric::{Formula, Key, ParametricModel};
use feruscad_units::Dimension;

pub const KINDS: &[OperationKind] = {
    use OperationKind::*;
    &[
        ShapedExtrude,
        FreeSurface,
        Implicit,
        TrimFrame,
        MoveFeature,
        ResizeFeature,
        ChangeEdge,
        VoxelRepair,
    ]
};

fn level(z: f64) -> Plane {
    Plane::level(mm(z)).unwrap()
}

fn fixture(kind: OperationKind, edited: bool) -> (Solid, &'static str, f64) {
    let pick = |a, b| if edited { b } else { a };
    match kind {
        OperationKind::ShapedExtrude => {
            let twist = pick(30., 50.);
            let options = ExtrudeOptions {
                twist: degrees(twist),
                end_scale: 0.8,
                is_eased: true,
                back: mm(2.),
                ..Default::default()
            };
            let drawing = Loop::rectangle(mm(12.), mm(8.)).unwrap().drawing();
            let solid = drawing
                .extrude_shaped(level(3.), mm(20.), &options)
                .unwrap();
            (solid, "twist", twist)
        }
        OperationKind::FreeSurface => {
            let thickness = pick(1.5, 2.25);
            let place = |along: f64, up: f64| at(30. * along, 20. * up, 4. * along * (1. - along));
            let surface = FreeSurface::along(3, 9, SurfaceOptions::default(), place).unwrap();
            let solid = surface
                .with_thickness(mm(thickness), WallSide::Middle)
                .unwrap();
            (solid, "thickness", thickness)
        }
        OperationKind::Implicit => {
            let period = pick(7., 6.);
            let struts = Implicit::struts(mm(period), mm(1.)).unwrap();
            let room = Implicit::sphere(mm(9.)).unwrap();
            let low = Implicit::half_space(level(4.));
            let solid = struts
                .smooth_common(&room, mm(0.5))
                .unwrap()
                .common(&low)
                .to_solid(Sampling::cell(mm(0.5)).unwrap())
                .unwrap();
            (solid, "period", period)
        }
        OperationKind::TrimFrame => {
            let radius = pick(1.2, 1.6);
            let [a, b, c] = [at(0., 0., 0.), at(20., 0., 0.), at(10., 0., 15.)];
            let bars = [
                Bar::new(a, b, mm(1.)),
                Bar::new(b, c, mm(radius)),
                Bar::new(c, a, mm(1.)),
            ];
            let how = FrameOptions {
                ball: Some(mm(2.2)),
                trim: Some(Solid::block(mm(60.), mm(20.), mm(40.), at(0., 0., 20.)).unwrap()),
                ..Default::default()
            };
            (Solid::frame(&bars, &how).unwrap(), "radius", radius)
        }
        OperationKind::MoveFeature => {
            let shift = pick(3., 5.);
            let block = Solid::block(mm(40.), mm(30.), mm(6.), at(0., 0., 3.)).unwrap();
            let plate = block
                .drill(feruscad::Drill::through(
                    at(10., 0., 0.),
                    Direction::Z,
                    mm(1.5),
                ))
                .unwrap();
            let hole = plate
                .topology()
                .unwrap()
                .nearest_feature(
                    &features().holes().along(Direction::Z).through(),
                    at(9., 0., 6.),
                )
                .unwrap();
            (
                plate.move_feature(&hole, at(shift, 2., 0.)).unwrap(),
                "by",
                shift,
            )
        }
        OperationKind::ResizeFeature => {
            let radius = pick(3.5, 4.5);
            let block = Solid::block(mm(30.), mm(20.), mm(5.), Point3::ORIGIN).unwrap();
            let pin = Solid::cylinder(mm(3.), mm(12.), Point3::ORIGIN).unwrap();
            let body = block.join(&pin).unwrap();
            let boss = features().bosses().within(at(-1., -1., 0.), at(1., 1., 9.));
            let boss = body.find_feature(&boss).unwrap();
            (
                body.resize_feature(&boss, mm(radius)).unwrap(),
                "radius",
                radius,
            )
        }
        OperationKind::ChangeEdge => {
            let radius = pick(3., 4.);
            let block = Solid::block(mm(20.), mm(16.), mm(10.), at(0., 0., 5.)).unwrap();
            let edge = block.find_edges(&edges().at(at(10., 8., 5.))).unwrap();
            let rounded = block.fillet(&edge, mm(2.)).unwrap();
            let feature = rounded.features().unwrap().remove(0);
            let solid = rounded
                .change_edge(&feature, EdgeFinish::Round(mm(radius)))
                .unwrap();
            (solid, "radius", radius)
        }
        OperationKind::VoxelRepair => {
            let cell = pick(0.9, 0.7);
            let block = Solid::block(mm(20.), mm(14.), mm(6.), at(0., 0., 3.)).unwrap();
            let solid = block
                .voxel_repaired(Sampling::cell(mm(cell)).unwrap(), ThinParts::Refuse)
                .unwrap();
            (solid, "cell", cell)
        }
        _ => panic!("{kind:?} is no free-form operation"),
    }
}

#[track_caller]
fn same(model: &ParametricModel, expected: &Solid) {
    let rebuilt = model.rebuild().unwrap();
    let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
    let volume = expected.volume().in_mm3();
    let off = (actual.volume() - volume).abs();
    assert!(off < 1e-6 * volume, "{off} mm³ off {volume}");
    let bounds = expected.bounds();
    assert!(actual.bounds().low.distance_to(bounds.low().into()) < 1e-6);
    assert!(actual.bounds().high.distance_to(bounds.high().into()) < 1e-6);
    assert!(actual.centroid().distance_to(expected.centroid().into()) < 1e-6);
}

#[track_caller]
fn driver(model: &ParametricModel, label: &str, value: f64, next: f64) -> (Key, Formula) {
    let found: Vec<_> = model.parts()[0]
        .parameters()
        .into_iter()
        .filter_map(|key| {
            let now = model.parameters().value(&key).unwrap();
            let (_, suffix) = key.as_str().split_once('_')?;
            (suffix == label && (now.value - value).abs() < 1e-12).then_some((key, now.dimension))
        })
        .collect();
    let [(key, dimension)] = found.as_slice() else {
        panic!("{label} of {value}: {found:?}")
    };
    let formula = match *dimension {
        Dimension::LENGTH => Formula::mm(next),
        Dimension::ANGLE => Formula::degrees(next),
        _ => Formula::number(next),
    };
    (key.clone(), formula)
}

pub fn replay(kind: OperationKind, reopen: impl Fn(&ParametricModel) -> ParametricModel) {
    let (solid, label, initial) = fixture(kind, false);
    assert_eq!(solid.construction().operation(), Some(kind));
    let model = reopen(&capture(&solid));
    same(&model, &solid);

    let (fresh, _, next) = fixture(kind, true);
    let (key, formula) = driver(&model, label, initial, next);
    let edited = model.with_parameter(&key, formula).unwrap();
    same(&edited, &fresh);
    same(&reopen(&edited), &fresh);
}
