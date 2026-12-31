//! Surface details against direct kernel calls, what they depend on, and what they refuse.
mod surface_detail;

use feruscad_files::parametric::surface_detail::*;
use feruscad_files::parametric::terms::{
    Heights, Named, Number, On, Outline, Planned, Point, Positive, Way,
};
use feruscad_files::parametric::*;
use feruscad_kernel::{self as k, Affine2, Direction, Plane, PlaneName, Solid, v2, v3};
use surface_detail::{
    FONT, NAMES, PICTURE, bar, circle, combined, from_above, front, grip, key, letters, mm, model,
    moved, n, post, rectangle, skin, texture, with_font,
};

const T: k::Tolerance = k::Tolerance::STANDARD;

fn rod(from: [f64; 3], to: [f64; 3], radius: f64) -> Solid {
    let at = |[x, y, z]: [f64; 3]| v3(x, y, z);
    k::rod(at(from), at(to), radius, T).unwrap()
}

/// Letters of 4 mm around the origin
fn engraving(words: &str) -> k::Drawing {
    let options = k::TextOptions {
        size: 4.,
        align: k::TextAlign::Center,
        ..Default::default()
    };
    let text = k::Font::parse(FONT).unwrap().draw(words, &options);
    text.unwrap().centered(v2(0., 0.)).unwrap()
}

/// The same solid from the kernel alone, for a driver of this many mm
fn direct(name: &str, x: f64) -> Solid {
    let up = Direction::new(v3(0., 0., 1.)).unwrap();
    let post = rod([0., 0., 0.], [0., 0., 20.], 10.);
    let log = rod([-15., 0., 0.], [15., 0., 0.], 10.);
    let place = v3(10., 0., 10.);
    let drawing = |own: k::Loop| k::Drawing::from(k::Profile::new(own).unwrap());
    let circle = |radius| drawing(k::Loop::circle(radius).unwrap());
    let rectangle = |width, height| {
        let middle = k::RectanglePosition::Center(v2(0., 0.));
        drawing(k::Loop::rectangle(width, height, middle).unwrap())
    };
    let above = Plane::named(PlaneName::Xy, 12.).unwrap();
    let textured = |relief| k::TextureOptions {
        span: k::TextureSpan::Width(8.),
        height: 10.,
        relief,
        cell: 1.,
        fade: 1.,
        low: k::TextureEnd::Inside,
        high: k::TextureEnd::Inside,
        most_triangles: 50_000,
    };
    match name {
        "letters" => {
            let text = engraving("AB").moved(Affine2::shift(x, -1.)).unwrap();
            let skin = post.skin_at(place, up).unwrap();
            post.raised(text.profiles(), &skin, 0.5 * x, T).unwrap()
        }
        "window" => {
            let tube = post.cut(&rod([0., 0., -5.], [0., 0., 25.], 7.)).unwrap();
            let spot = circle(0.4).moved(Affine2::shift(2., 0.)).unwrap();
            let ring = circle(3.).cut(&circle(1.)).unwrap().cut(&spot).unwrap();
            let back = post.skin_at(v3(-10., 0., 10.), up).unwrap();
            let engraved = tube.engraved(ring.profiles(), &back, 0.3, T).unwrap();
            let window = rectangle(4., 3. * x).join(&circle(1.8)).unwrap();
            let whole = tube.whole_skin_at(place, up).unwrap();
            engraved.pierced(window.profiles(), &whole.skin, T).unwrap()
        }
        "along" => {
            let raised = log
                .raised_along(rectangle(4., 9.).profiles(), above, x, 1.4, T)
                .unwrap()
                .solid;
            let spot = circle(2.).moved(Affine2::shift(9., 0.)).unwrap();
            raised
                .engraved_along(spot.profiles(), above, 0.5, 1.25, T)
                .unwrap()
                .solid
        }
        "grip" => {
            let whole = post.whole_skin_at(place, up).unwrap();
            let options = k::GripOptions {
                pattern: k::GripPattern::Diamond(30.),
                pitch: 3.,
                depth: 0.4 * x,
                length: whole.length - 4.,
                low: k::GripEnd::RunOut(1.),
                high: k::GripEnd::RunOut(1.5),
            };
            post.gripped(&whole.skin, options, T).unwrap().solid
        }
        "picture" => {
            let map = k::HeightMap::new(&PICTURE.map(|row| row.to_vec())).unwrap();
            let skin = post.skin_at(place, up).unwrap();
            post.raised_texture(&map, &skin, textured(0.6 * x), T)
                .unwrap()
                .solid
        }
        "waves" => {
            let rows = [vec![x / 2., 0.1, 0.9], vec![0.2, 0.6, 0.4]];
            let map = k::HeightMap::new(&rows).unwrap();
            let whole = post.whole_skin_at(place, up).unwrap();
            let options = k::TextureOptions {
                span: k::TextureSpan::Around(2),
                height: whole.length,
                low: k::TextureEnd::Open,
                high: k::TextureEnd::Open,
                ..textured(0.6)
            };
            post.engraved_texture(&map, &whole.skin, options, T)
                .unwrap()
                .solid
        }
        "lip" => {
            let skin = post.skin_at(place, up).unwrap();
            let lip = k::InlayLip {
                width: 0.4,
                below: 0.6,
            };
            post.inlaid(&rectangle(6., 5.), &skin, 1.5 * x, Some(lip), T)
                .unwrap()
                .body
        }
        "gap" => {
            let small = rectangle(6., 5.)
                .offset(-0.1 * x, k::CornerJoin::Round)
                .unwrap();
            log.inlaid_along(&small, above, 1.5 - 0.1 * x, None, 1.4, T)
                .unwrap()
                .inlay
        }
        _ => panic!("{name}"),
    }
}

fn verify(part: &RebuiltPart, x: f64) -> f64 {
    let own = &part.single_body().unwrap().solid;
    let expected = direct(part.name.as_str(), x);
    let (a, b) = (own.bounds(), expected.bounds());
    let volume = own.volume();
    assert!(expected.volume() > 1.);
    assert!(
        (volume - expected.volume()).abs() < 1e-7,
        "{}: {volume} and {}",
        part.name,
        expected.volume()
    );
    assert!(a.low.distance_to(b.low) < 1e-8 && a.high.distance_to(b.high) < 1e-8);
    volume
}

#[test]
fn each_edit_matches_the_kernel_and_only_rebuilds_its_part() {
    let model = model();
    let initial = model.rebuild().unwrap();
    for (i, name) in NAMES.iter().enumerate() {
        let before = verify(&initial.parts()[i], 1.);
        let edited = model.with_parameter(&key(name), mm(1.4)).unwrap();
        let (built, report) = edited.rebuild_from(&initial).unwrap();
        assert_eq!(report.rebuilt_parts, [key(name)]);
        assert_eq!(report.reused_parts.len(), NAMES.len() - 1);
        for (part, old) in built.parts().iter().zip(initial.parts()) {
            let [now, old] = [part, old].map(|own| &own.single_body().unwrap().solid);
            assert_eq!(std::sync::Arc::ptr_eq(now, old), part.name != key(name));
        }
        let after = verify(&built.parts()[i], 1.4);
        assert!((before - after).abs() > 1e-3, "{name} is unchanged");
        verify(&edited.rebuild().unwrap().parts()[i], 1.4);
    }
}

#[test]
fn engraved_letters_on_a_curved_face_follow_their_text() {
    let words = Words::Input(Reference::new(&key("words")));
    let engraved = SurfaceDetail::Drawn {
        drawing: Outline(PlannedDrawing::Centered(Box::new(letters(words, mm(4.))))),
        on: front(SkinReach::Face),
        side: DetailSide::Engraved,
        depth: Positive(mm(0.5)),
    };
    let text = ContentInput::Text(TextInput::new("AB", 1..=4).unwrap());
    let peg = PlannedPart::from_steps(key("peg"), key("stock"), post(), vec![]);
    let own = ModelParts {
        parameters: with_font(vec![]).with_content(key("words"), text).unwrap(),
        parts: vec![detailed(vec![engraved]), peg],
        ..Default::default()
    };
    let model = ParametricModel::new(key("design"), own).unwrap();
    let post = rod([0., 0., 0.], [0., 0., 20.], 10.);
    let up = Direction::new(v3(0., 0., 1.)).unwrap();
    let skin = post.skin_at(v3(10., 0., 10.), up).unwrap();
    let matches = |built: &Rebuilt, words: &str| {
        let own = &built.parts()[0].single_body().unwrap().solid;
        let wanted = post.engraved(engraving(words).profiles(), &skin, 0.5, T);
        let wanted = wanted.unwrap();
        assert!(own.volume() < post.volume() - 1.);
        assert!((own.volume() - wanted.volume()).abs() < 1e-7);
        assert_eq!(own.face_count(), wanted.face_count());
    };
    let initial = model.rebuild().unwrap();
    matches(&initial, "AB");
    let edited = model.with_text(&key("words"), "HOT").unwrap();
    let (built, report) = edited.rebuild_from(&initial).unwrap();
    assert_eq!(report.rebuilt_parts, [key("part")]);
    assert_eq!(report.reused_parts, [key("peg")]);
    matches(&built, "HOT");
}

/// Hands out a parameter of its own for each size
struct Drivers(std::cell::Cell<usize>);

impl Drivers {
    fn next(&self) -> Formula {
        let i = self.0.get();
        self.0.set(i + 1);
        Formula::of(&key(&format!("v{i}")))
    }

    fn three(&self) -> [Formula; 3] {
        [self.next(), self.next(), self.next()]
    }

    fn skin(&self) -> PlannedSkin {
        PlannedSkin {
            of: SkinSource::Solid {
                solid: PlannedSolid::Bar {
                    from: Point(self.three()),
                    to: Point(self.three()),
                    radius: Positive(self.next()),
                }
                .into(),
            },
            at: Point(self.three()),
            up: Way(PlannedDirection::Vector(self.three())),
            reach: SkinReach::Whole,
        }
    }

    fn drawing(&self) -> Outline<Planned> {
        let letters = letters(Words::Fixed("A".into()), self.next());
        Outline(combined(
            rectangle(self.next(), self.next()),
            Boolean::Common,
            vec![moved(
                PlannedDrawing::Centered(Box::new(letters)),
                [self.next(), self.next()],
            )],
        ))
    }

    fn by(&self) -> Projection<Planned> {
        Projection {
            from: On(PlannedPlane::xy_offset(self.next())),
            stretch: Number(self.next()),
        }
    }

    fn along(&self) -> AlongSkin<Formula> {
        AlongSkin::OfSkin {
            share: self.next(),
            plus: self.next(),
        }
    }

    fn every_detail(&self) -> Vec<SurfaceDetail<Planned>> {
        let grip = |lean, stop: fn(Formula) -> GripStop<Formula>| SurfaceDetail::Grip {
            on: self.skin(),
            grip: GripSpec {
                lean,
                pitch: self.next(),
                depth: self.next(),
                length: self.along(),
                low: stop(self.next()),
                high: stop(self.next()),
            }
            .into(),
        };
        let texture = |span| {
            let rows = vec![
                vec![self.next(), self.next()],
                vec![self.next(), self.next()],
            ];
            SurfaceDetail::Texture {
                map: Heights(PlannedHeightMap::driven(rows, HeightScale::Stretched).unwrap()),
                on: self.skin(),
                side: TextureSide::Raised,
                texture: TextureSpec {
                    span,
                    height: self.along(),
                    relief: self.next(),
                    cell: self.next(),
                    fade: self.next(),
                    most_triangles: self.next(),
                }
                .into(),
            }
        };
        let inlay = |place, hold: InlayHold<Formula>| SurfaceDetail::Inlay {
            drawing: self.drawing(),
            place,
            depth: Positive(self.next()),
            hold: hold.into(),
            piece: InlayPiece::Inlay,
        };
        vec![
            SurfaceDetail::Drawn {
                drawing: self.drawing(),
                on: self.skin(),
                side: DetailSide::Raised,
                depth: Positive(self.next()),
            },
            SurfaceDetail::Pierced {
                drawing: self.drawing(),
                on: self.skin(),
            },
            SurfaceDetail::Along {
                drawing: self.drawing(),
                by: self.by(),
                side: DetailSide::Engraved,
                depth: Positive(self.next()),
            },
            grip(GripLean::Diagonal(self.next()), GripStop::RunOut),
            grip(GripLean::Diamond(self.next()), GripStop::RunOut),
            texture(TextureReach::Width(self.next())),
            texture(TextureReach::Around(self.next())),
            inlay(
                InlayPlace::On { on: self.skin() },
                InlayHold::Lip {
                    width: self.next(),
                    below: self.next(),
                },
            ),
            inlay(
                InlayPlace::Along { by: self.by() },
                InlayHold::Gap(self.next()),
            ),
        ]
    }
}

fn detailed(details: Vec<SurfaceDetail<Planned>>) -> PlannedPart {
    let steps = details.into_iter().enumerate();
    PlannedPart::from_steps(
        key("part"),
        key("stock"),
        post(),
        steps
            .map(|(i, detail)| (key(&format!("edit_{i}")), SolidEdit::Detail { detail }))
            .collect(),
    )
}

#[test]
fn every_formula_of_a_detail_is_a_dependency() {
    let count = Drivers(Default::default()).every_detail().len();
    for i in 0..count {
        let drivers = Drivers(Default::default());
        let own = drivers.every_detail().swap_remove(i);
        let text = format!("{own:?}");
        let wanted: std::collections::BTreeSet<_> = (0..drivers.0.get())
            .map(|v| format!("v{v}"))
            .chain(["font".into()])
            .filter(|name| text.contains(&format!("\"{name}\"")))
            .map(|name| key(&name))
            .collect();
        assert!(wanted.len() > 5);
        assert_eq!(detailed(vec![own]).parameters(), wanted, "{text}");
    }
}

#[test]
fn a_renamed_driver_stays_in_a_map_and_a_drawing() {
    let model = model();
    for name in ["waves", "window", "letters"] {
        let renamed = model
            .with_parameter_renamed(&key(name), &key("other"))
            .unwrap();
        let part = renamed.parts().iter().find(|p| p.name == key(name));
        assert!(part.unwrap().parameters().contains(&key("other")));
        let built = renamed.rebuild().unwrap();
        verify(built.part(&key(name)).unwrap(), 1.);
    }
}

fn refusal(own: SurfaceDetail<Planned>) -> String {
    let parts = ModelParts {
        parameters: with_font(vec![]),
        parts: vec![detailed(vec![own])],
        ..Default::default()
    };
    match ParametricModel::new(key("design"), parts) {
        Ok(_) => "accepted".into(),
        Err(why) => why.to_string(),
    }
}

fn gripped(change: impl FnOnce(&mut GripSpec<Formula>)) -> SurfaceDetail<Planned> {
    let mut own = grip();
    change(&mut own);
    SurfaceDetail::Grip {
        on: front(SkinReach::Whole),
        grip: own.into(),
    }
}

fn textured(
    rows: [[f64; 2]; 2],
    change: impl FnOnce(&mut TextureSpec<Formula>),
) -> SurfaceDetail<Planned> {
    let mut own = texture();
    change(&mut own);
    let rows = rows.map(|row| row.map(n).to_vec()).to_vec();
    SurfaceDetail::Texture {
        map: Heights(PlannedHeightMap::driven(rows, HeightScale::Unit).unwrap()),
        on: front(SkinReach::Face),
        side: TextureSide::Raised,
        texture: own.into(),
    }
}

fn drawn(drawing: PlannedDrawing, on: PlannedSkin, depth: Formula) -> SurfaceDetail<Planned> {
    SurfaceDetail::Drawn {
        drawing: Outline(drawing),
        on,
        side: DetailSide::Raised,
        depth: Positive(depth),
    }
}

fn inlaid(place: InlayPlace<Planned>, hold: InlayHold<Formula>) -> SurfaceDetail<Planned> {
    SurfaceDetail::Inlay {
        drawing: Outline(circle(mm(3.))),
        place,
        depth: Positive(mm(1.)),
        hold: hold.into(),
        piece: InlayPiece::Body,
    }
}

#[test]
fn bad_details_are_no_models() {
    let face = || front(SkinReach::Face);
    let flat = [[0.1, 0.4], [0.7, 0.2]];
    assert_eq!(refusal(gripped(|_| ())), "accepted");
    assert_eq!(refusal(textured(flat, |_| ())), "accepted");
    assert_eq!(refusal(drawn(circle(mm(2.)), face(), mm(1.))), "accepted");

    let whole = || AlongSkin::OfSkin {
        share: n(1.),
        plus: mm(0.),
    };
    for (own, why) in [
        (gripped(|g| g.pitch = mm(0.)), "pitch"),
        (gripped(|g| g.depth = n(1.)), "length"),
        (
            gripped(|g| g.lean = GripLean::Diagonal(Formula::degrees(89.))),
            "5 to 85 degrees",
        ),
        (
            gripped(|g| g.low = GripStop::RunOut(mm(-1.))),
            "less than nothing",
        ),
        (
            gripped(|g| g.length = AlongSkin::Length(mm(2.))),
            "longer band",
        ),
        (
            gripped(|g| {
                g.length = AlongSkin::OfSkin {
                    share: mm(1.),
                    plus: mm(0.),
                }
            }),
            "number",
        ),
        (textured(flat, |t| t.height = whole()), "whole side"),
        (
            textured(flat, |t| t.span = TextureReach::Around(n(1.5))),
            "an integer",
        ),
        (
            textured(flat, |t| t.span = TextureReach::Around(n(0.))),
            "1",
        ),
        (textured(flat, |t| t.cell = mm(0.)), "cell"),
        (textured(flat, |t| t.fade = mm(-1.)), "less than nothing"),
        (textured(flat, |t| t.most_triangles = n(0.5)), "an integer"),
        (textured([[0.1, 0.4], [0.7, 1.2]], |_| ()), "from 0 to 1"),
        (drawn(circle(mm(2.)), face(), mm(0.)), "depth"),
        (drawn(circle(n(2.)), face(), mm(1.)), "radius"),
        (
            drawn(letters(Words::Fixed(" ".into()), mm(4.)), face(), mm(1.)),
            "only blanks",
        ),
        (
            drawn(
                combined(circle(mm(1.)), Boolean::Join, vec![]),
                face(),
                mm(1.),
            ),
            "at least one tool",
        ),
        (
            drawn(
                circle(mm(2.)),
                skin(
                    SkinSource::Feature {
                        name: Named(key("later")),
                    },
                    [10., 0., 10.],
                    SkinReach::Face,
                ),
                mm(1.),
            ),
            "later",
        ),
        (
            drawn(
                circle(mm(2.)),
                skin(
                    SkinSource::Solid {
                        solid: bar([0.; 3], [0., 0., 9.], 0.).into(),
                    },
                    [10., 0., 10.],
                    SkinReach::Face,
                ),
                mm(1.),
            ),
            "radius",
        ),
        (
            inlaid(
                InlayPlace::Along {
                    by: from_above(0.9),
                },
                InlayHold::Bonded,
            ),
            "starts at 1",
        ),
        (
            inlaid(InlayPlace::On { on: face() }, InlayHold::Gap(mm(1.))),
            "above its floor",
        ),
        (
            inlaid(
                InlayPlace::On { on: face() },
                InlayHold::Lip {
                    width: mm(0.),
                    below: mm(0.5),
                },
            ),
            "lip width",
        ),
    ] {
        let text = format!("{own:?}");
        let found = refusal(own);
        assert!(
            found.to_lowercase().contains(why),
            "{found:?} lacks {why:?}: {text}"
        );
    }
}

#[test]
fn maps_have_even_rows() {
    let uneven = [vec![0.1, 0.2], vec![0.3]];
    let fixed = PlannedHeightMap::fixed(&uneven, HeightScale::Unit);
    assert_eq!(fixed, Err(HeightMapError::Uneven { row: 1 }));
    let driven = uneven
        .iter()
        .map(|row| row.iter().copied().map(n).collect());
    let driven = PlannedHeightMap::driven(driven.collect(), HeightScale::Unit);
    assert_eq!(driven, Err(HeightMapError::Uneven { row: 1 }));
    let single = PlannedHeightMap::driven(vec![vec![n(0.), n(1.)]], HeightScale::Unit);
    assert_eq!(single, Err(HeightMapError::TooSmall));
    let even = [vec![3., 3.], vec![3., 3.]];
    let even = PlannedHeightMap::fixed(&even, HeightScale::Stretched);
    assert_eq!(even, Err(HeightMapError::Even));
}

#[test]
fn edits_out_of_range_keep_the_old_model() {
    let model = model();
    assert!(model.with_parameter(&key("grip"), mm(0.)).is_err());
    assert!(model.with_parameter(&key("lip"), mm(0.3)).is_err());
    let why = model.with_parameter(&key("waves"), mm(2.5)).unwrap_err();
    assert!(why.to_string().contains("from 0 to 1"), "{why}");
    let built = model.rebuild().unwrap();
    verify(built.part(&key("waves")).unwrap(), 1.);
}
