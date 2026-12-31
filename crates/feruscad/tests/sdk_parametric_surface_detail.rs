//! Skins, projected drawings, grips, textures and inlays through capture and the project codec.
#![cfg(not(target_arch = "wasm32"))]

#[path = "sdk_parametric_core/archive_helper.rs"]
mod archive_helper;
use archive_helper::*;

#[path = "sdk_parametric_core/surface_detail.rs"]
mod surface_detail;

use feruscad::{
    Angle, Direction, Drawing, Font, Grip, GripEnd, GripPattern, HeightMap, Inlay, InlayLip, Loop,
    Name, OpenEnds, ParamScope, Plane, Point2, Point3, Solid, Texture, TextureSpan, mm,
};
use feruscad_files::parametric::surface_detail::{
    AlongSkin, HeightRows, InlayHold, SkinReach, SkinSource, SurfaceDetail, TextureOpen,
    TextureSide,
};
use feruscad_files::parametric::{
    Formula, ParametricModel, SolidEdit, SolidOp,
    terms::{Named, Planned},
};
use surface_detail::{KINDS, above, driver, log, post, replay, same, side, waves};

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn capture(solid: &Solid) -> ParametricModel {
    let made = solid.to_parametric(&Name::new("test-part").unwrap());
    made.unwrap().into_complete().unwrap()
}

fn plate(width: f64, height: f64) -> Drawing {
    Loop::rectangle(mm(width), mm(height)).unwrap().drawing()
}

fn font() -> Font {
    Font::parse(include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf")).unwrap()
}

fn details(model: &ParametricModel) -> Vec<&SurfaceDetail<Planned>> {
    let recipe = model.parts()[0].first_recipe().unwrap();
    let found = recipe.then.iter().filter_map(|(_, edit)| match edit {
        SolidEdit::Detail { detail } => Some(detail),
        _ => None,
    });
    found.collect()
}

/// Edits one size of a capture and compares it with the same thing built anew
#[track_caller]
fn edits(make: impl Fn(f64) -> Solid, label: &str, [before, after]: [f64; 2]) -> ParametricModel {
    let model = reopen(&capture(&make(before)));
    same(&model, &make(before));
    let key = driver(&model, label, mm(before));
    let edited = model.with_parameter(&key, Formula::mm(after)).unwrap();
    same(&reopen(&edited), &make(after));
    model
}

#[test]
fn all_details_survive_project_round_trips() {
    for &kind in KINDS {
        replay(kind, reopen);
    }
}

#[test]
fn every_way_and_end_of_a_grip_replays() {
    let lean = Angle::degrees(30.);
    let run = GripEnd::RunOut(mm(1.5));
    for (pattern, low, high) in [
        (GripPattern::Straight, run, run),
        (GripPattern::Diagonal(-lean), run, GripEnd::Open),
        (GripPattern::Diamond(lean), GripEnd::Open, GripEnd::Open),
    ] {
        let make = |depth| {
            let post = post();
            let skin = post.skin_at(at(10., 0., 10.), Direction::Z).unwrap();
            let length = match (low, high) {
                (GripEnd::Open, GripEnd::Open) => 22.,
                (_, GripEnd::Open) => 22.,
                _ => 14.,
            };
            let skin = if low == run && high == GripEnd::Open {
                post.skin_at(at(10., 0., 13.), Direction::Z).unwrap()
            } else {
                skin
            };
            let grip = Grip {
                pattern,
                depth: mm(depth),
                ..Grip::new(mm(length)).ending(low, high)
            };
            post.gripped(&skin, grip).unwrap().solid
        };
        edits(make, "depth", [0.6, 0.75]);
    }
}

#[test]
fn a_whole_skin_grows_with_its_part() {
    let mut scope = ParamScope::new();
    let height = scope.declare("height", mm(20.), mm(18.)..=mm(26.)).unwrap();
    let make = |height: feruscad::Dim<feruscad::Length>| {
        let post = Solid::cylinder_dim(mm(10.), height, at(0., 0., 0.)).unwrap();
        let whole = side(&post);
        let texture = Texture {
            cell: mm(1.),
            ..Texture::new(TextureSpan::Around(1), whole.length)
        };
        post.engraved_texture(&waves(), &whole.skin, texture, OpenEnds::Both)
            .unwrap()
            .solid
    };
    let solid = make((&height).into());
    let model = solid
        .to_parametric_in(&Name::new("vase").unwrap(), &scope)
        .unwrap()
        .into_complete()
        .unwrap();
    let model = reopen(&model);
    same(&model, &solid);
    let [
        SurfaceDetail::Texture {
            on, texture, side, ..
        },
    ] = details(&model)[..]
    else {
        panic!("expected a texture")
    };
    assert_eq!(on.reach, SkinReach::Whole);
    assert_eq!(*side, TextureSide::Engraved(TextureOpen::Both));
    assert!(matches!(texture.0.height, AlongSkin::OfSkin { .. }));

    let key = "height".parse().unwrap();
    let taller = model.with_parameter(&key, Formula::mm(24.)).unwrap();
    same(&taller, &make(mm(24.).into()));
}

#[test]
fn raised_textures_keep_each_choice() {
    let make = |fade| {
        let post = post();
        let skin = post.skin_at(at(10., 0., 10.), Direction::Z).unwrap();
        let texture = Texture {
            relief: mm(0.7),
            cell: mm(0.8),
            fade: mm(fade),
            most_triangles: 50_000,
            ..Texture::new(TextureSpan::Width(mm(14.)), mm(12.))
        };
        post.raised_texture(&waves(), &skin, texture).unwrap().solid
    };
    let model = edits(make, "fade", [2., 3.]);
    let [
        SurfaceDetail::Texture {
            map, side, texture, ..
        },
    ] = details(&model)[..]
    else {
        panic!("expected a texture")
    };
    assert_eq!(*side, TextureSide::Raised);
    assert_eq!(texture.0.most_triangles, Formula::number(50_000.));
    let HeightRows::Fixed(map) = map.0.rows() else {
        panic!("a map of numbers has no formulas")
    };
    assert_eq!((map.columns(), map.rows()), (12, 8));
}

#[test]
fn both_pieces_of_every_fit_replay() {
    let lip = InlayLip {
        width: mm(0.6),
        below: mm(0.5),
    };
    let fits = [
        Inlay::new(mm(1.4)),
        Inlay::new(mm(1.4)).with_lip(lip),
        Inlay::new(mm(1.4)).with_gap(mm(0.15)),
    ];
    for fit in fits {
        for is_body in [true, false] {
            for falls in [true, false] {
                let make = |depth| {
                    let sizes = Inlay {
                        depth: mm(depth),
                        ..fit
                    };
                    let stock = log();
                    let made = if falls {
                        stock.inlaid_along(&plate(8., 5.), above(1.3), sizes)
                    } else {
                        let on = stock.skin_at(at(0., 0., 10.), Direction::X).unwrap();
                        stock.inlaid(&plate(8., 5.), &on, sizes)
                    }
                    .unwrap();
                    if is_body { made.body } else { made.inlay }
                };
                edits(make, "depth", [1.4, 1.7]);
            }
        }
    }
}

#[test]
fn the_pieces_of_an_inlay_share_their_sizes() {
    use feruscad::{Body, Design, Part, Printer};
    let make = |depth| {
        let made = log()
            .inlaid_along(&plate(8., 5.), above(1.3), Inlay::new(mm(depth)))
            .unwrap();
        [made.body, made.inlay]
    };
    let model = |[body, inlay]: &[Solid; 2]| {
        let bodies = vec![
            Body::new("body", body, None).unwrap(),
            Body::new("inlay", inlay, None).unwrap(),
        ];
        let part = Part::of_bodies("ring", bodies).unwrap();
        let design = Design::new(&Printer::unmeasured(), vec![part], vec![], vec![]).unwrap();
        design.to_parametric().unwrap().into_complete().unwrap()
    };
    let before = reopen(&model(&make(1.)));
    let key = driver(&before, "depth", mm(1.));
    let edited = before.with_parameter(&key, Formula::mm(1.5)).unwrap();
    let rebuilt = edited.rebuild().unwrap();
    let bodies: Vec<_> = rebuilt.parts()[0].bodies().collect();
    assert_eq!(bodies.len(), 2);
    for (actual, expected) in bodies.iter().zip(make(1.5)) {
        assert!((actual.solid.volume() - expected.volume().in_mm3()).abs() < 1e-6);
        let bounds = actual.solid.bounds();
        assert!(bounds.low.distance_to(expected.bounds().low().into()) < 1e-9);
        assert!(bounds.high.distance_to(expected.bounds().high().into()) < 1e-9);
    }
}

#[test]
fn a_skin_from_before_the_grip_finds_its_solid() {
    let make = |depth| {
        let post = post();
        let skin = post.skin_at(at(10., 0., 10.), Direction::Z).unwrap();
        let grip = Grip::new(mm(6.));
        let above = post.skin_at(at(10., 0., 16.), Direction::Z).unwrap();
        post.gripped(&skin, grip)
            .unwrap()
            .solid
            .raised(&plate(5., 3.), &above, mm(depth))
            .unwrap()
    };
    let model = edits(make, "depth", [1., 1.4]);
    let [_, SurfaceDetail::Drawn { on, .. }] = details(&model)[..] else {
        panic!("expected a grip and a drawing")
    };
    let stock = &model.parts()[0].first_recipe().unwrap().name;
    assert_eq!(
        on.of,
        SkinSource::Feature {
            name: Named(stock.clone())
        }
    );
}

#[test]
fn a_skin_of_the_blank_stays_apart_from_the_drilled_part() {
    let make = |depth| {
        let blank = post();
        let skin = blank.skin_at(at(10., 0., 10.), Direction::Z).unwrap();
        let bore = Solid::cylinder(mm(3.), mm(24.), at(0., 0., -2.)).unwrap();
        let grip = Grip {
            depth: mm(depth),
            ..Grip::new(mm(12.))
        };
        blank
            .cut(&bore)
            .unwrap()
            .gripped(&skin, grip)
            .unwrap()
            .solid
    };
    let model = edits(make, "depth", [0.6, 0.8]);
    let [SurfaceDetail::Grip { on, .. }] = details(&model)[..] else {
        panic!("expected a grip")
    };
    assert!(
        matches!(&on.of, SkinSource::Solid { solid } if matches!(*solid.0, SolidOp::Stock { .. }))
    );
}

#[test]
fn a_skin_of_another_detailed_solid_replays() {
    let make = |depth| {
        let blank = post();
        let low = blank.skin_at(at(10., 0., 6.), Direction::Z).unwrap();
        let gripped = blank.gripped(&low, Grip::new(mm(6.))).unwrap().solid;
        let skin = gripped.skin_at(at(10., 0., 15.), Direction::Z).unwrap();
        blank.engraved(&plate(5., 3.), &skin, mm(depth)).unwrap()
    };
    let model = edits(make, "depth", [1., 1.4]);
    let [SurfaceDetail::Drawn { on, .. }] = details(&model)[..] else {
        panic!("expected a drawing")
    };
    assert!(
        matches!(&on.of, SkinSource::Solid { solid } if matches!(*solid.0, SolidOp::Steps { .. }))
    );
}

#[test]
fn joined_drawings_keep_their_sizes() {
    let make = |width| {
        let shape = plate(width, 2.).join(&plate(2., 6.)).unwrap();
        log()
            .raised_along(&shape, above(1.3), mm(1.))
            .unwrap()
            .solid
    };
    edits(make, "width", [8., 9.]);
}

#[test]
fn moved_text_and_named_details_replay() {
    let make = |depth| {
        let by = Point2::new(mm(-3.), mm(-2.));
        let text = font().draw("ab", mm(5.)).unwrap().moved(by).unwrap();
        log()
            .engraved_along(&text, above(1.3), mm(depth))
            .unwrap()
            .solid
    };
    edits(make, "depth", [0.8, 1.1]);
    let bore = Solid::cylinder(mm(8.), mm(24.), at(0., 0., -2.)).unwrap();
    let pierced = post().cut(&bore).unwrap();
    let skin = pierced.skin_at(at(10., 0., 10.), Direction::Z).unwrap();
    let pierced = pierced.pierced(&plate(4., 4.), &skin).unwrap();
    same(&reopen(&capture(&pierced)), &pierced);
}

#[test]
fn a_lip_and_a_gap_stay_in_the_model() {
    let lip = InlayLip {
        width: mm(0.6),
        below: mm(0.5),
    };
    let made = log()
        .inlaid_along(
            &plate(8., 5.),
            above(1.3),
            Inlay::new(mm(1.4)).with_lip(lip),
        )
        .unwrap();
    let model = capture(&made.body);
    let [SurfaceDetail::Inlay { hold, .. }] = details(&model)[..] else {
        panic!("expected an inlay")
    };
    let InlayHold::Lip { below, .. } = &*hold.0 else {
        panic!("expected a lip")
    };
    let below = model.parameters().value_of(below).unwrap();
    assert_eq!(below.value, 0.5);
    let key = driver(&model, "lip_below", mm(0.5));
    let why = model.with_parameter(&key, Formula::mm(2.)).unwrap_err();
    assert!(why.to_string().contains("nothing is left"), "{why}");
}

#[test]
fn what_has_no_editable_form_is_refused_with_a_reason() {
    let refused = |solid: &Solid| match solid.to_parametric(&Name::new("part").unwrap()) {
        Ok(capture) => panic!("captured with {:?}", capture.into_complete()),
        Err(why) => why.to_string(),
    };
    let bar = Loop::rectangle(mm(8.), mm(2.)).unwrap();
    let shape = bar.turned(Angle::degrees(20.)).unwrap().drawing();
    let joined = log().raised_along(&shape, above(1.3), mm(1.)).unwrap();
    assert!(
        refused(&joined.solid).contains("outline"),
        "{}",
        refused(&joined.solid)
    );

    let post = post();
    let whole = side(&post);
    let texture = Texture {
        cell: mm(1.),
        most_triangles: usize::MAX,
        ..Texture::new(TextureSpan::Around(1), whole.length)
    };
    let made = post
        .engraved_texture(&waves(), &whole.skin, texture, OpenEnds::Both)
        .unwrap();
    assert!(refused(&made.solid).contains("count of a texture"));

    let grip = post.gripped(&whole.skin, Grip::new(mm(12.))).unwrap().solid;
    let cut = grip.cut(&Solid::block(mm(4.), mm(4.), mm(4.), at(0., 0., 20.)).unwrap());
    refused(&cut.unwrap());
}

#[test]
fn a_photo_is_captured_as_the_heights_it_became() {
    let rows = [[10., 60., 200.], [40., 90., 30.]];
    let photo = HeightMap::stretched(&rows).unwrap();
    let post = post();
    let skin = post.skin_at(at(10., 0., 10.), Direction::Z).unwrap();
    let texture = Texture::new(TextureSpan::Width(mm(9.)), mm(6.));
    let made = post.raised_texture(&photo, &skin, texture).unwrap().solid;
    let model = reopen(&capture(&made));
    same(&model, &made);
    let [SurfaceDetail::Texture { map, .. }] = details(&model)[..] else {
        panic!("expected a texture")
    };
    assert!(matches!(map.0.rows(), HeightRows::Fixed(map) if map.row(0) == [0., 50. / 190., 1.]));
}

#[test]
fn a_plane_that_moves_with_its_parameter_keeps_the_drawing_on_the_part() {
    let make = |z: f64| {
        let by = Plane::level(mm(z)).unwrap();
        log()
            .raised_along(&plate(4., 4.), by, mm(1.))
            .unwrap()
            .solid
    };
    edits(make, "plane_z", [12., 14.]);
}
