use feruscad_files::parametric::surface_detail::*;
use feruscad_files::parametric::terms::{
    Heights, Named, Number, On, Outline, Planned, Point, Positive, Way,
};
use feruscad_files::parametric::*;
use feruscad_kernel::{TextAlign, v2};

pub const FONT: &[u8] = include_bytes!("../../../../fonts/inter/Inter-Bold-subset.ttf");
pub const NAMES: [&str; 8] = [
    "letters", "window", "along", "grip", "picture", "waves", "lip", "gap",
];

pub fn key(name: &str) -> Key {
    name.parse().unwrap()
}
pub fn mm(x: f64) -> Formula {
    Formula::mm(x)
}
pub fn n(x: f64) -> Formula {
    Formula::number(x)
}
pub fn bar(from: [f64; 3], to: [f64; 3], radius: f64) -> PlannedSolid {
    SolidOp::Bar {
        from: Point(from.map(mm)),
        to: Point(to.map(mm)),
        radius: Positive(mm(radius)),
    }
}
pub fn post() -> PlannedSolid {
    bar([0., 0., 0.], [0., 0., 20.], 10.)
}
fn tube() -> PlannedSolid {
    post().with(Boolean::Cut, bar([0., 0., -5.], [0., 0., 25.], 7.))
}
pub fn circle(radius: Formula) -> PlannedDrawing {
    outline(|center| PlannedLoop::Circle { center, radius })
}
pub fn rectangle(width: Formula, height: Formula) -> PlannedDrawing {
    outline(|center| PlannedLoop::RoundedRectangle {
        center,
        width,
        height,
        radius: mm(0.),
    })
}
fn outline(own: impl FnOnce(Key) -> PlannedLoop) -> PlannedDrawing {
    let center = key("center");
    let point = PlannedPoint {
        name: center.clone(),
        near: v2(0., 0.),
    };
    let rule = PlannedRule::Coordinates {
        point: center.clone(),
        x: mm(0.),
        y: mm(0.),
    };
    PlannedSketch::new(vec![point], vec![rule], own(center), vec![])
        .unwrap()
        .into()
}
/// Letters in the font input of `with_font`
pub fn letters(words: Words, size: Formula) -> PlannedDrawing {
    PlannedDrawing::Text {
        font: Reference::new(&key("font")),
        words,
        size,
        align: TextAlign::Center,
    }
}
pub fn with_font(sizes: Vec<(Key, Formula)>) -> Parameters {
    let font = ContentInput::Font(FontInput::new(FONT).unwrap());
    let sizes = Parameters::new(sizes).unwrap();
    sizes.with_content(key("font"), font).unwrap()
}
pub fn moved(base: PlannedDrawing, by: [Formula; 2]) -> PlannedDrawing {
    PlannedDrawing::Moved {
        base: Box::new(base),
        by: Box::new(by),
    }
}
pub fn combined(base: PlannedDrawing, op: Boolean, tools: Vec<PlannedDrawing>) -> PlannedDrawing {
    PlannedDrawing::Combined {
        base: Box::new(base),
        op,
        tools,
    }
}
pub fn skin(of: SkinSource<Planned>, at: [f64; 3], reach: SkinReach) -> PlannedSkin {
    PlannedSkin {
        of,
        at: Point(at.map(mm)),
        up: Way(PlannedDirection::Cardinal(CardinalAxis::PosZ)),
        reach,
    }
}
pub fn front(reach: SkinReach) -> PlannedSkin {
    skin(SkinSource::Current {}, [10., 0., 10.], reach)
}
pub fn from_above(stretch: f64) -> Projection<Planned> {
    Projection {
        from: On(PlannedPlane::xy_offset(mm(12.))),
        stretch: Number(n(stretch)),
    }
}
pub fn grip() -> GripSpec<Formula> {
    GripSpec {
        lean: GripLean::Diamond(Formula::degrees(30.)),
        pitch: mm(3.),
        depth: mm(0.4),
        length: AlongSkin::OfSkin {
            share: n(1.),
            plus: mm(-4.),
        },
        low: GripStop::RunOut(mm(1.)),
        high: GripStop::RunOut(mm(1.5)),
    }
}
pub fn texture() -> TextureSpec<Formula> {
    TextureSpec {
        span: TextureReach::Width(mm(8.)),
        height: AlongSkin::Length(mm(10.)),
        relief: mm(0.6),
        cell: mm(1.),
        fade: mm(1.),
        most_triangles: n(50_000.),
    }
}
/// Two rows of a picture
pub const PICTURE: [[f64; 3]; 2] = [[0.1, 0.7, 0.3], [0.8, 0.2, 0.9]];

/// One part for each kind of detail, with a length of its own name that is 1 mm
pub fn model() -> ParametricModel {
    let of = |name: &str| Formula::of(&key(name));
    let part = |name: &str, base, details: Vec<SurfaceDetail<Planned>>| {
        let steps = details.into_iter().enumerate();
        PlannedPart::from_steps(
            key(name),
            key("stock"),
            base,
            steps
                .map(|(i, detail)| (key(&format!("edit_{i}")), SolidEdit::Detail { detail }))
                .collect(),
        )
    };
    let log = || bar([-15., 0., 0.], [15., 0., 0.], 10.);
    let picture = PICTURE.map(|row| row.to_vec());
    let parts = vec![
        part(
            "letters",
            post(),
            vec![SurfaceDetail::Drawn {
                drawing: Outline(moved(
                    PlannedDrawing::Centered(Box::new(letters(
                        Words::Input(Reference::new(&key("words"))),
                        mm(4.),
                    ))),
                    [of("letters"), mm(-1.)],
                )),
                on: front(SkinReach::Face),
                side: DetailSide::Raised,
                depth: Positive(of("letters") * 0.5),
            }],
        ),
        part(
            "window",
            tube(),
            vec![
                SurfaceDetail::Drawn {
                    drawing: Outline(combined(
                        circle(mm(3.)),
                        Boolean::Cut,
                        vec![circle(mm(1.)), moved(circle(mm(0.4)), [mm(2.), mm(0.)])],
                    )),
                    on: skin(
                        SkinSource::Solid {
                            solid: post().into(),
                        },
                        [-10., 0., 10.],
                        SkinReach::Face,
                    ),
                    side: DetailSide::Engraved,
                    depth: Positive(mm(0.3)),
                },
                SurfaceDetail::Pierced {
                    drawing: Outline(combined(
                        rectangle(mm(4.), of("window") * 3.),
                        Boolean::Join,
                        vec![circle(mm(1.8))],
                    )),
                    on: skin(
                        SkinSource::Feature {
                            name: Named(key("stock")),
                        },
                        [10., 0., 10.],
                        SkinReach::Whole,
                    ),
                },
            ],
        ),
        part(
            "along",
            log(),
            vec![
                SurfaceDetail::Along {
                    drawing: Outline(rectangle(mm(4.), mm(9.))),
                    by: from_above(1.4),
                    side: DetailSide::Raised,
                    depth: Positive(of("along")),
                },
                SurfaceDetail::Along {
                    drawing: Outline(moved(circle(mm(2.)), [mm(9.), mm(0.)])),
                    by: from_above(1.25),
                    side: DetailSide::Engraved,
                    depth: Positive(mm(0.5)),
                },
            ],
        ),
        part(
            "grip",
            post(),
            vec![SurfaceDetail::Grip {
                on: front(SkinReach::Whole),
                grip: GripSpec {
                    depth: of("grip") * 0.4,
                    ..grip()
                }
                .into(),
            }],
        ),
        part(
            "picture",
            post(),
            vec![SurfaceDetail::Texture {
                map: Heights(PlannedHeightMap::fixed(&picture, HeightScale::Unit).unwrap()),
                on: front(SkinReach::Face),
                side: TextureSide::Raised,
                texture: TextureSpec {
                    relief: of("picture") * 0.6,
                    ..texture()
                }
                .into(),
            }],
        ),
        part(
            "waves",
            post(),
            vec![SurfaceDetail::Texture {
                map: Heights(
                    PlannedHeightMap::driven(
                        vec![
                            vec![of("waves") / mm(2.), n(0.1), n(0.9)],
                            vec![n(0.2), n(0.6), n(0.4)],
                        ],
                        HeightScale::Unit,
                    )
                    .unwrap(),
                ),
                on: front(SkinReach::Whole),
                side: TextureSide::Engraved(TextureOpen::Both),
                texture: TextureSpec {
                    span: TextureReach::Around(n(2.)),
                    height: AlongSkin::OfSkin {
                        share: n(1.),
                        plus: mm(0.),
                    },
                    ..texture()
                }
                .into(),
            }],
        ),
        part(
            "lip",
            post(),
            vec![SurfaceDetail::Inlay {
                drawing: Outline(rectangle(mm(6.), mm(5.))),
                place: InlayPlace::On {
                    on: front(SkinReach::Face),
                },
                depth: Positive(of("lip") * 1.5),
                hold: InlayHold::Lip {
                    width: mm(0.4),
                    below: mm(0.6),
                }
                .into(),
                piece: InlayPiece::Body,
            }],
        ),
        part(
            "gap",
            log(),
            vec![SurfaceDetail::Inlay {
                drawing: Outline(rectangle(mm(6.), mm(5.))),
                place: InlayPlace::Along {
                    by: from_above(1.4),
                },
                depth: Positive(mm(1.5)),
                hold: InlayHold::Gap(of("gap") * 0.1).into(),
                piece: InlayPiece::Inlay,
            }],
        ),
    ];
    let sizes = NAMES.map(|name| (key(name), mm(1.)));
    let words = ContentInput::Text(TextInput::new("AB", 1..=4).unwrap());
    let parameters = with_font(sizes.to_vec()).with_content(key("words"), words);
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: parameters.unwrap(),
            parts,
            ..Default::default()
        },
    )
    .unwrap()
}
