use feruscad_files::parametric::surface_detail::PlannedDrawing;
use feruscad_files::parametric::surface_detail::*;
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
pub fn bar(from: [f64; 3], to: [f64; 3], radius: f64) -> SurfaceSolid {
    SurfaceSolid::Bar {
        from: from.map(mm),
        to: to.map(mm),
        radius: mm(radius),
    }
}
pub fn post() -> SurfaceSolid {
    bar([0., 0., 0.], [0., 0., 20.], 10.)
}
fn tube() -> SurfaceSolid {
    SurfaceSolid::Boolean {
        base: Box::new(post()),
        op: Boolean::Cut,
        tool: Box::new(bar([0., 0., -5.], [0., 0., 25.], 7.)),
    }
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
    let sketch = PlannedSketch::new(vec![point], vec![rule], own(center), vec![]).unwrap();
    PlannedDrawing::Sketch(Box::new(sketch))
}
pub fn letters(text: &str, size: Formula) -> PlannedDrawing {
    PlannedDrawing::Text(PlannedText {
        text: text.into(),
        font: FONT.into(),
        size,
        align: TextAlign::Center,
    })
}
pub fn skin(of: SkinSource, at: [f64; 3], reach: SkinReach) -> PlannedSkin {
    PlannedSkin {
        of,
        at: at.map(mm),
        up: PlannedDirection::Cardinal(CardinalAxis::PosZ),
        reach,
    }
}
pub fn front(reach: SkinReach) -> PlannedSkin {
    skin(SkinSource::Current, [10., 0., 10.], reach)
}
pub fn from_above(stretch: f64) -> PlannedProjection {
    PlannedProjection {
        from: PlannedPlane::xy_offset(mm(12.)),
        stretch: n(stretch),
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
    let part = |name: &str, base, details: Vec<SurfaceDetail>| {
        let steps = details.into_iter().enumerate();
        PlannedPart::wave2e(
            key(name),
            key("stock"),
            PlannedPart::surface_solid(Box::new(base)),
            steps
                .map(|(i, own)| {
                    (
                        key(&format!("edit_{i}")),
                        PlannedPart::detail(Box::new(own)),
                    )
                })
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
                drawing: PlannedDrawing::Moved {
                    drawing: Box::new(PlannedDrawing::Centered(Box::new(letters("AB", mm(4.))))),
                    by: [of("letters"), mm(-1.)],
                },
                on: front(SkinReach::Face),
                side: DetailSide::Raised,
                depth: of("letters") * 0.5,
            }],
        ),
        part(
            "window",
            tube(),
            vec![
                SurfaceDetail::Drawn {
                    drawing: PlannedDrawing::Combined {
                        op: Boolean::Cut,
                        drawings: vec![circle(mm(3.)), circle(mm(1.))],
                    },
                    on: skin(
                        SkinSource::Solid(Box::new(post())),
                        [-10., 0., 10.],
                        SkinReach::Face,
                    ),
                    side: DetailSide::Engraved,
                    depth: mm(0.3),
                },
                SurfaceDetail::Pierced {
                    drawing: PlannedDrawing::Combined {
                        op: Boolean::Join,
                        drawings: vec![rectangle(mm(4.), of("window") * 3.), circle(mm(1.8))],
                    },
                    on: skin(
                        SkinSource::Feature(key("stock")),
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
                    drawing: rectangle(mm(4.), mm(9.)),
                    by: from_above(1.4),
                    side: DetailSide::Raised,
                    depth: of("along"),
                },
                SurfaceDetail::Along {
                    drawing: PlannedDrawing::Moved {
                        drawing: Box::new(circle(mm(2.))),
                        by: [mm(9.), mm(0.)],
                    },
                    by: from_above(1.25),
                    side: DetailSide::Engraved,
                    depth: mm(0.5),
                },
            ],
        ),
        part(
            "grip",
            post(),
            vec![SurfaceDetail::Grip {
                on: front(SkinReach::Whole),
                grip: Box::new(GripSpec {
                    depth: of("grip") * 0.4,
                    ..grip()
                }),
            }],
        ),
        part(
            "picture",
            post(),
            vec![SurfaceDetail::Texture {
                map: PlannedHeightMap::fixed(&picture, HeightScale::Unit).unwrap(),
                on: front(SkinReach::Face),
                side: TextureSide::Raised,
                texture: Box::new(TextureSpec {
                    relief: of("picture") * 0.6,
                    ..texture()
                }),
            }],
        ),
        part(
            "waves",
            post(),
            vec![SurfaceDetail::Texture {
                map: PlannedHeightMap::driven(
                    vec![
                        vec![of("waves") / mm(2.), n(0.1), n(0.9)],
                        vec![n(0.2), n(0.6), n(0.4)],
                    ],
                    HeightScale::Unit,
                )
                .unwrap(),
                on: front(SkinReach::Whole),
                side: TextureSide::Engraved(TextureOpen::Both),
                texture: Box::new(TextureSpec {
                    span: TextureReach::Around(n(2.)),
                    height: AlongSkin::OfSkin {
                        share: n(1.),
                        plus: mm(0.),
                    },
                    ..texture()
                }),
            }],
        ),
        part(
            "lip",
            post(),
            vec![SurfaceDetail::Inlay {
                drawing: rectangle(mm(6.), mm(5.)),
                place: InlayPlace::On(Box::new(front(SkinReach::Face))),
                depth: of("lip") * 1.5,
                hold: InlayHold::Lip {
                    width: mm(0.4),
                    below: mm(0.6),
                },
                piece: InlayPiece::Body,
            }],
        ),
        part(
            "gap",
            log(),
            vec![SurfaceDetail::Inlay {
                drawing: rectangle(mm(6.), mm(5.)),
                place: InlayPlace::Along(from_above(1.4)),
                depth: mm(1.5),
                hold: InlayHold::Gap(of("gap") * 0.1),
                piece: InlayPiece::Inlay,
            }],
        ),
    ];
    let sizes = NAMES.map(|name| (key(name), mm(1.)));
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(sizes.to_vec()).unwrap(),
            parts,
            ..Default::default()
        },
    )
    .unwrap()
}
