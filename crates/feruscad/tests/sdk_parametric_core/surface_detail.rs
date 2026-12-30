use super::{at, capture};
use feruscad::{
    Angle, Direction, Grip, GripPattern, HeightMap, Inlay, Length, Loop, OpenEnds, OperationKind,
    Plane, Projection, Solid, Texture, TextureSpan, WholeSkin, mm,
};
use feruscad_files::parametric::{Formula, Key, ParametricModel};

pub const KINDS: &[OperationKind] = {
    use OperationKind::*;
    &[RaisedAlong, EngravedAlong, Texture, Inlay, Grip]
};

pub fn post() -> Solid {
    Solid::cylinder(mm(10.), mm(20.), at(0., 0., 0.)).unwrap()
}

/// Lies along x, so that its top bends across a drawing from above
pub fn log() -> Solid {
    Solid::cylinder_along(mm(10.), at(-15., 0., 0.), at(15., 0., 0.)).unwrap()
}

pub fn above(stretch: f64) -> Projection {
    Projection::from(Plane::level(mm(12.)).unwrap())
        .with_stretch(stretch)
        .unwrap()
}

pub fn waves() -> HeightMap {
    HeightMap::from_formula(12, 8, |x, y| {
        0.5 + 0.25 * (Angle::degrees(x * 720.).sin() + Angle::degrees(y * 360.).cos())
    })
    .unwrap()
}

pub fn side(solid: &Solid) -> WholeSkin {
    solid.whole_skin_at(at(10., 0., 10.), Direction::Z).unwrap()
}

fn fixture(kind: OperationKind, edited: bool) -> (Solid, &'static str, f64) {
    let size = |a, b| if edited { b } else { a };
    let plate = Loop::rectangle(mm(8.), mm(6.)).unwrap().drawing();
    match kind {
        OperationKind::RaisedAlong => {
            let height = size(1., 1.5);
            let made = log().raised_along(&plate, above(1.4), mm(height)).unwrap();
            (made.solid, "depth", height)
        }
        OperationKind::EngravedAlong => {
            let depth = size(1., 1.5);
            let made = log().engraved_along(&plate, above(1.4), mm(depth)).unwrap();
            (made.solid, "depth", depth)
        }
        OperationKind::Texture => {
            let post = post();
            let whole = side(&post);
            let relief = size(0.6, 0.9);
            let texture = Texture {
                relief: mm(relief),
                cell: mm(1.),
                ..Texture::new(TextureSpan::Around(2), whole.length)
            };
            let made = post
                .engraved_texture(&waves(), &whole.skin, texture, OpenEnds::Both)
                .unwrap();
            (made.solid, "relief", relief)
        }
        OperationKind::Inlay => {
            let depth = size(1.2, 1.6);
            let post = post();
            let skin = post.skin_at(at(10., 0., 10.), Direction::Z).unwrap();
            let made = post
                .inlaid(&plate, &skin, Inlay::new(mm(depth)).with_gap(mm(0.2)))
                .unwrap();
            (made.body, "depth", depth)
        }
        OperationKind::Grip => {
            let depth = size(0.6, 0.8);
            let post = post();
            let skin = post.skin_at(at(10., 0., 10.), Direction::Z).unwrap();
            let grip = Grip {
                depth: mm(depth),
                pattern: GripPattern::Diagonal(Angle::degrees(25.)),
                ..Grip::new(mm(12.))
            };
            (post.gripped(&skin, grip).unwrap().solid, "depth", depth)
        }
        _ => panic!("{kind:?} is no surface detail"),
    }
}

#[track_caller]
pub fn same(model: &ParametricModel, expected: &Solid) {
    let rebuilt = model.rebuild().unwrap();
    let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
    assert!(
        (actual.volume() - expected.volume().in_mm3()).abs() < 1e-6,
        "{} vs {}",
        actual.volume(),
        expected.volume()
    );
    let bounds = expected.bounds();
    assert!(actual.bounds().low.distance_to(bounds.low().into()) < 1e-9);
    assert!(actual.bounds().high.distance_to(bounds.high().into()) < 1e-9);
    assert!(actual.centroid().distance_to(expected.centroid().into()) < 1e-7);
}

/// The only parameter with a label and a value
#[track_caller]
pub fn driver(model: &ParametricModel, label: &str, value: Length) -> Key {
    let ending = format!("_{label}");
    let formulas = model.parameters().formulas().iter();
    let found: Vec<_> = formulas
        .filter(|(key, f)| key.as_str().ends_with(&ending) && *f == Formula::mm(value.in_mm()))
        .map(|(key, _)| key.clone())
        .collect();
    let [key] = &found[..] else {
        panic!("{label} of {value}: {found:?}")
    };
    key.clone()
}

pub fn replay(kind: OperationKind, reopen: impl Fn(&ParametricModel) -> ParametricModel) {
    let (solid, label, size) = fixture(kind, false);
    assert_eq!(solid.construction().operation(), Some(kind));
    let model = reopen(&capture(&solid));
    same(&model, &solid);

    let key = driver(&model, label, mm(size));
    let (fresh, _, size) = fixture(kind, true);
    assert!((fresh.volume().in_mm3() - solid.volume().in_mm3()).abs() > 0.1);
    let edited = model.with_parameter(&key, Formula::mm(size)).unwrap();
    same(&edited, &fresh);
    same(&reopen(&edited), &fresh);
}
